use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use ponticello_sync::exec::download_all;
use ponticello_sync::model::{Download, Event, Plan, Sink, SyncError, TrackInfo};
use ponticello_sync::state::State;
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const A: &str = "Music/A/X/01 one ~aaaaaaaa.mp3";
const B: &str = "Music/B/Y/02 two ~bbbbbbbb.mp3";
const C: &str = "Music/C/Z/03 three ~cccccccc.mp3";
const SIZE: usize = 600;

struct Quiet;

impl Sink for Quiet {
    fn event(&self, _event: Event) {}
}

struct Card {
    _dir: TempDir,
    root: PathBuf,
    state: State,
}

impl Card {
    fn new() -> Card {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fs::create_dir(&root).unwrap();
        let state = State::open(&dir.path().join("state.db"), "0123abcd").unwrap();
        Card {
            _dir: dir,
            root,
            state,
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        fs::read(self.path(rel)).unwrap()
    }

    fn recorded(&self) -> Vec<String> {
        self.state.tracks().unwrap().into_keys().collect()
    }

    fn run(&mut self, downloads: &[Download]) -> (Result<Vec<String>, SyncError>, Vec<String>) {
        let files: BTreeMap<String, Vec<u8>> = downloads
            .iter()
            .map(|d| (d.track.id.clone(), bytes(&d.track.id, &d.track.rev)))
            .collect();
        let fake = FakeProvider::new(Vec::new(), files);
        let plan = Plan {
            downloads: downloads.to_vec(),
            removals: Vec::new(),
            forget: Vec::new(),
            kept_changed: Vec::new(),
            playlists: Vec::new(),
            playlist_removals: Vec::new(),
        };
        let go = AtomicBool::new(false);
        let result = download_all(&self.root, &mut self.state, &fake, &plan, &go, &Quiet);
        (result, fake.log())
    }
}

fn bytes(id: &str, rev: &str) -> Vec<u8> {
    format!("{id}{rev};")
        .into_bytes()
        .into_iter()
        .cycle()
        .take(SIZE)
        .collect()
}

fn song(id: &str, rev: &str, path: &str) -> Download {
    let track = TrackInfo {
        id: id.to_owned(),
        rev: rev.to_owned(),
        title: "T".to_owned(),
        artist: "R".to_owned(),
        album: "L".to_owned(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 61,
        size: SIZE as u64,
        suffix: "mp3".to_owned(),
    };
    Download {
        track,
        rel_path: path.to_owned(),
        replaces: None,
    }
}

fn three() -> [Download; 3] {
    [song("a", "1", A), song("b", "1", B), song("c", "1", C)]
}

#[test]
fn a_stranger_is_skipped_and_named() {
    let mut card = Card::new();
    card.put(B, b"not ours");
    let (result, _) = card.run(&three());
    assert_eq!(result, Ok(vec![B.to_owned()]));
    assert_eq!(card.recorded(), ["a", "c"]);
    assert_eq!(card.read(B), b"not ours");
    assert_eq!(card.read(C), bytes("c", "1"));
    assert_eq!(card.state.intents().unwrap(), Vec::new());
}

#[test]
fn another_size_is_not_downloaded() {
    let mut card = Card::new();
    card.put(B, b"not ours");
    let (result, log) = card.run(&three());
    assert_eq!(result, Ok(vec![B.to_owned()]));
    assert_eq!(log, ["download a", "download c"]);
}

#[test]
fn the_same_size_is_compared() {
    let mut card = Card::new();
    let other = vec![b'z'; SIZE];
    card.put(B, &other);
    let (result, log) = card.run(&three());
    assert_eq!(result, Ok(vec![B.to_owned()]));
    assert_eq!(log, ["download a", "download b", "download c"]);
    assert_eq!(card.read(B), other);
    assert_eq!(card.recorded(), ["a", "c"]);
    assert_eq!(
        fs::read_dir(card.path(".ponticello/part")).unwrap().count(),
        0
    );
}

#[test]
fn an_edited_file_is_skipped_too() {
    let mut card = Card::new();
    assert_eq!(card.run(&[song("a", "1", A)]).0, Ok(Vec::new()));
    card.put(A, b"mine now");
    let (result, _) = card.run(&[song("a", "2", A), song("b", "1", B)]);
    assert_eq!(result, Ok(vec![A.to_owned()]));
    assert_eq!(card.read(A), b"mine now");
    assert_eq!(card.read(B), bytes("b", "1"));
    assert_eq!(card.state.tracks().unwrap()["a"].rev, "1");
}

#[test]
fn an_emptied_album_folder_goes() {
    let mut card = Card::new();
    let first = [song("a", "1", A), song("b", "1", B)];
    assert_eq!(card.run(&first).0, Ok(Vec::new()));
    card.put("Music/B/Y/cover.jpg", b"mine");
    let mut moved = [
        song("a", "2", "Music/D/W/01 one ~aaaaaaaa.mp3"),
        song("b", "2", "Music/E/V/02 two ~bbbbbbbb.mp3"),
    ];
    moved[0].replaces = Some(A.to_owned());
    moved[1].replaces = Some(B.to_owned());
    assert_eq!(card.run(&moved).0, Ok(Vec::new()));
    assert!(!card.path("Music/A").exists());
    assert!(!card.path(B).exists());
    assert!(card.path("Music/B/Y/cover.jpg").exists());
}
