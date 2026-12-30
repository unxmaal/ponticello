use std::fs;
use std::path::PathBuf;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::files::fingerprint;
use ponticello_sync::model::{HaveTrack, SyncError, TrackInfo};
use ponticello_sync::recover::recover;
use ponticello_sync::state::{Intent, State};
use tempfile::TempDir;

const A: &str = "Music/A/X/01 one ~aaaaaaaa.mp3";
const B: &str = "Music/B/Y/02 two ~bbbbbbbb.mp3";

struct Card {
    dir: TempDir,
    root: PathBuf,
    state: State,
}

impl Card {
    fn new() -> Card {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fs::create_dir(&root).unwrap();
        let state = State::open(&dir.path().join("state.db"), "0123abcd").unwrap();
        Card { dir, root, state }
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

    fn print(&self, bytes: &[u8]) -> (u64, String) {
        let file = self.dir.path().join("print");
        fs::write(&file, bytes).unwrap();
        fingerprint(&file).unwrap()
    }

    /// The intent to put `bytes` at `rel`, as a download begins it.
    fn commit(&self, id: &str, rev: &str, rel: &str, bytes: &[u8]) -> Intent {
        let (size, hash) = self.print(bytes);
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
            size,
            suffix: "mp3".to_owned(),
        };
        Intent::Commit {
            track,
            rel_path: rel.to_owned(),
            fingerprint: hash,
            replaces: None,
        }
    }

    fn begin(&mut self, intent: &Intent) {
        self.state.begin(intent).unwrap();
    }

    /// A record of `bytes` at `rel`, whatever is on the card.
    fn record(&mut self, id: &str, rel: &str, bytes: &[u8]) {
        let intent = self.commit(id, "1", rel, bytes);
        let n = self.state.begin(&intent).unwrap();
        self.state.finish(n).unwrap();
    }

    fn remove(&mut self, id: &str, rel: &str) {
        self.begin(&Intent::Remove {
            id: id.to_owned(),
            rel_path: rel.to_owned(),
        });
    }

    fn recover(&mut self) {
        recover(&self.root, &mut self.state).unwrap();
        assert_eq!(self.state.intents().unwrap(), Vec::new());
    }

    fn row(&self, id: &str) -> Option<HaveTrack> {
        self.state.tracks().unwrap().remove(id)
    }
}

fn part(id: &str) -> String {
    format!(".ponticello/part/{}.part", &sha256_hex(id.as_bytes())[..8])
}

fn replacing(mut intent: Intent, old: &str) -> Intent {
    if let Intent::Commit { replaces, .. } = &mut intent {
        *replaces = Some(old.to_owned());
    }
    intent
}

#[test]
fn renamed_but_not_recorded_is_finished() {
    let mut card = Card::new();
    card.put(A, b"new song");
    let intent = card.commit("a", "1", A, b"new song");
    card.begin(&intent);
    card.recover();
    let row = card.row("a").unwrap();
    assert_eq!((row.rel_path.as_str(), row.rev.as_str()), (A, "1"));
    assert_eq!(row.fingerprint, card.print(b"new song").1);
    assert_eq!(card.read(A), b"new song");
}

#[test]
fn not_renamed_is_abandoned() {
    let mut card = Card::new();
    card.put(&part("a"), b"new song");
    let intent = card.commit("a", "1", A, b"new song");
    card.begin(&intent);
    card.recover();
    assert_eq!(card.row("a"), None);
    assert_eq!(card.read(&part("a")), b"new song");
    assert!(!card.path(A).exists());

    // A new version that differs only in the middle has the old one's fingerprint.
    let old = vec![1u8; 200_000];
    let mut new = old.clone();
    new[100_000] = 2;
    assert_eq!(card.print(&old), card.print(&new));
    card.put(B, &old);
    card.record("b", B, &old);
    card.put(&part("b"), &new);
    let intent = card.commit("b", "2", B, &new);
    card.begin(&intent);
    card.recover();
    assert_eq!(card.row("b").unwrap().rev, "1");
    assert_eq!(card.read(B), old);
    assert_eq!(card.read(&part("b")), new);
}

#[test]
fn another_file_at_the_path_is_abandoned() {
    let mut card = Card::new();
    card.put(A, b"not ours");
    let intent = card.commit("a", "1", A, b"new song");
    card.begin(&intent);
    card.recover();
    assert_eq!(card.row("a"), None);
    assert_eq!(card.read(A), b"not ours");
}

#[test]
fn the_replaced_file_is_cleaned() {
    let mut card = Card::new();
    card.put(A, b"old song");
    card.record("a", A, b"old song");
    card.put(B, b"new song");
    let intent = replacing(card.commit("a", "2", B, b"new song"), A);
    card.begin(&intent);
    card.recover();
    assert!(!card.path(A).exists());
    assert_eq!(card.row("a").unwrap().rel_path, B);

    // One that was edited stays.
    card.record("a", A, b"old song");
    card.put(A, b"mine now");
    card.begin(&intent);
    card.recover();
    assert_eq!(card.read(A), b"mine now");
    assert_eq!(card.row("a").unwrap().rel_path, B);
}

#[test]
fn a_replaced_path_that_differs_only_in_case_stays() {
    let mut card = Card::new();
    let upper = A.to_uppercase();
    card.put(A, b"new song");
    card.record("a", &upper, b"new song");
    let intent = replacing(card.commit("a", "2", A, b"new song"), &upper);
    card.begin(&intent);
    card.recover();
    assert_eq!(card.read(A), b"new song");
    assert_eq!(card.row("a").unwrap().rel_path, A);
}

#[test]
fn deleted_but_not_recorded_is_finished() {
    let mut card = Card::new();
    card.record("a", A, b"old song");
    card.put(B, b"other");
    card.record("b", B, b"other");
    card.remove("a", A);
    card.recover();
    assert_eq!(card.row("a"), None);
    assert!(card.row("b").is_some());
}

#[test]
fn not_deleted_is_abandoned() {
    let mut card = Card::new();
    card.put(A, b"old song");
    card.record("a", A, b"old song");
    card.remove("a", A);
    card.recover();
    assert_eq!(card.row("a").unwrap().rel_path, A);
    assert_eq!(card.read(A), b"old song");
}

#[test]
fn twice_is_the_same_as_once() {
    let mut card = Card::new();
    card.put(A, b"old song");
    card.record("a", A, b"old song");
    card.record("gone", "Music/G/G/gone.mp3", b"gone");
    card.put(B, b"new song");
    let moved = replacing(card.commit("a", "2", B, b"new song"), A);
    card.begin(&moved);
    card.remove("gone", "Music/G/G/gone.mp3");
    card.put(&part("c"), b"half");
    let waiting = card.commit("c", "1", "Music/C/C/c.mp3", b"whole");
    card.begin(&waiting);
    card.recover();
    let once = card.state.tracks().unwrap();
    assert_eq!(once.keys().collect::<Vec<_>>(), ["a"]);
    card.recover();
    assert_eq!(card.state.tracks().unwrap(), once);
    assert_eq!(card.read(B), b"new song");
    assert_eq!(card.read(&part("c")), b"half");
}

#[test]
fn a_missing_card_is_an_error() {
    let mut card = Card::new();
    card.record("a", A, b"old song");
    card.remove("a", A);
    let intent = card.commit("b", "1", B, b"new song");
    card.begin(&intent);
    card.root = card.root.join("gone");
    let result = recover(&card.root, &mut card.state);
    assert!(matches!(result, Err(SyncError::Storage(_))), "{result:?}");
    assert_eq!(card.state.intents().unwrap().len(), 2);
    assert!(card.row("a").is_some());
    assert!(!card.root.exists());
}
