use std::collections::BTreeMap;
use std::fs::{self, File, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use ponticello_sync::exec::download_all;
use ponticello_sync::files::fingerprint;
use ponticello_sync::model::{Download, Event, Plan, Sink, SyncError, TrackInfo};
use ponticello_sync::state::{Intent, State};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const A: &str = "Music/A/X/01 one ~aaaaaaaa.mp3";
const B: &str = "Music/B/Y/02 two ~bbbbbbbb.mp3";
const C: &str = "Music/C/Z/03 three ~cccccccc.mp3";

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

    fn run(&mut self, songs: &[Song]) -> Result<Vec<String>, SyncError> {
        self.ask(&provider(songs), songs)
    }

    fn ask(&mut self, provider: &FakeProvider, songs: &[Song]) -> Result<Vec<String>, SyncError> {
        let plan = plan(songs);
        let go = AtomicBool::new(false);
        download_all(&self.root, &mut self.state, provider, &plan, &go, &Quiet)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        fs::read(self.path(rel)).unwrap()
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn recorded(&self) -> Vec<String> {
        self.state.tracks().unwrap().into_keys().collect()
    }

    fn parts(&self) -> usize {
        fs::read_dir(self.path(".ponticello/part")).unwrap().count()
    }
}

#[derive(Clone)]
struct Song {
    id: &'static str,
    rev: &'static str,
    path: &'static str,
    replaces: Option<String>,
    bytes: Vec<u8>,
}

fn song(id: &'static str, rev: &'static str, path: &'static str) -> Song {
    Song {
        id,
        rev,
        path,
        replaces: None,
        bytes: format!("{id} at {rev};").repeat(100).into_bytes(),
    }
}

fn replacing(mut song: Song, old: &str) -> Song {
    song.replaces = Some(old.to_owned());
    song
}

fn provider(songs: &[Song]) -> FakeProvider {
    let files: BTreeMap<String, Vec<u8>> = songs
        .iter()
        .map(|s| (s.id.to_owned(), s.bytes.clone()))
        .collect();
    FakeProvider::new(Vec::new(), files)
}

fn download(song: &Song) -> Download {
    let track = TrackInfo {
        id: song.id.to_owned(),
        rev: song.rev.to_owned(),
        title: "T".to_owned(),
        artist: "R".to_owned(),
        album: "L".to_owned(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 61,
        size: song.bytes.len() as u64,
        suffix: "mp3".to_owned(),
    };
    Download {
        track,
        rel_path: song.path.to_owned(),
        replaces: song.replaces.clone(),
    }
}

fn plan(songs: &[Song]) -> Plan {
    Plan {
        downloads: songs.iter().map(download).collect(),
        removals: Vec::new(),
        forget: Vec::new(),
        kept_changed: Vec::new(),
        playlists: Vec::new(),
        playlist_removals: Vec::new(),
    }
}

#[track_caller]
fn storage(result: Result<Vec<String>, SyncError>) {
    assert!(matches!(result, Err(SyncError::Storage(_))), "{result:?}");
}

#[track_caller]
fn source(result: Result<Vec<String>, SyncError>) {
    assert!(matches!(result, Err(SyncError::Source(_))), "{result:?}");
}

fn lock(dir: &Path, mode: u32) {
    fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_track_lands_and_is_recorded() {
    let mut card = Card::new();
    let one = song("a", "1", A);
    card.run(std::slice::from_ref(&one)).unwrap();
    assert_eq!(card.read(A), one.bytes);
    let tracks = card.state.tracks().unwrap();
    let (size, hash) = fingerprint(&card.path(A)).unwrap();
    assert_eq!(tracks["a"].rel_path, A);
    assert_eq!(tracks["a"].rev, "1");
    assert_eq!((tracks["a"].size, &tracks["a"].fingerprint), (size, &hash));
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.parts(), 0);
}

#[test]
fn a_failure_keeps_what_came_before() {
    let mut card = Card::new();
    let songs = [song("a", "1", A), song("b", "1", B), song("c", "1", C)];
    let fake = provider(&songs);
    fake.fail_download("b", 1);
    source(card.ask(&fake, &songs));
    assert_eq!(card.recorded(), ["a"]);
    assert_eq!(card.read(A), songs[0].bytes);
    assert_eq!(fake.log(), ["download a", "download b"]);

    // A song that arrives short of its size is not put in place.
    let short = provider(&[song("b", "1", B)]);
    let mut longer = song("b", "1", B);
    longer.bytes.push(0);
    source(card.ask(&short, &[longer]));
    assert_eq!(card.recorded(), ["a"]);
    assert!(!card.path(B).exists());
    assert_eq!(card.parts(), 0);

    // The new file cannot be put in place: the intent is there first, and the old file is whole.
    let moved = replacing(song("a", "2", B), A);
    fs::create_dir_all(card.path(B).parent().unwrap()).unwrap();
    lock(card.path(B).parent().unwrap(), 0o500);
    storage(card.run(std::slice::from_ref(&moved)));
    lock(card.path(B).parent().unwrap(), 0o700);
    assert_eq!(card.read(A), songs[0].bytes);
    let intents = card.state.intents().unwrap();
    assert!(matches!(&intents[..], [(_, Intent::Commit { rel_path, .. })] if rel_path == B));
    card.state.abandon(intents[0].0).unwrap();

    // The old file cannot be deleted: the new one is in place and the record waits.
    lock(card.path(A).parent().unwrap(), 0o500);
    storage(card.run(std::slice::from_ref(&moved)));
    lock(card.path(A).parent().unwrap(), 0o700);
    assert_eq!(card.read(B), moved.bytes);
    assert_eq!(card.state.intents().unwrap().len(), 1);
    assert_eq!(card.state.tracks().unwrap()["a"].rel_path, A);
}

#[test]
fn a_new_version_removes_the_old_file() {
    let mut card = Card::new();
    card.run(&[song("a", "1", A)]).unwrap();
    let new = replacing(song("a", "2", B), A);
    card.run(std::slice::from_ref(&new)).unwrap();
    assert!(!card.path(A).exists());
    assert_eq!(card.read(B), new.bytes);
    assert_eq!(card.state.tracks().unwrap()["a"].rel_path, B);
}

#[test]
fn the_same_path_is_replaced() {
    let mut card = Card::new();
    card.run(&[song("a", "1", A)]).unwrap();
    let new = song("a", "2", A);
    card.run(std::slice::from_ref(&new)).unwrap();
    assert_eq!(card.read(A), new.bytes);
    assert_eq!(card.state.tracks().unwrap()["a"].rev, "2");

    // A card ignores case: an old path that differs only in case is the new file.
    let mut same = replacing(new.clone(), &A.to_uppercase());
    same.rev = "3";
    card.run(std::slice::from_ref(&same)).unwrap();
    assert_eq!(card.read(A), new.bytes);
}

#[test]
fn an_old_file_that_was_edited_stays() {
    let mut card = Card::new();
    card.run(&[song("a", "1", A)]).unwrap();
    card.put(A, b"mine now");
    let new = replacing(song("a", "2", B), A);
    card.run(std::slice::from_ref(&new)).unwrap();
    assert_eq!(card.read(A), b"mine now");
    assert_eq!(card.read(B), new.bytes);
}

#[test]
fn a_stranger_in_the_way_is_not_overwritten() {
    let mut card = Card::new();
    card.put(A, b"not ours");
    assert_eq!(card.run(&[song("a", "1", A)]), Ok(vec![A.to_owned()]));
    assert_eq!(card.read(A), b"not ours");
    assert!(card.recorded().is_empty());
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.parts(), 0);
}

#[test]
fn our_own_lost_file_is_adopted() {
    let mut card = Card::new();
    let one = song("a", "1", A);
    card.put(A, &one.bytes);
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = File::options().write(true).open(card.path(A)).unwrap();
    file.set_modified(then).unwrap();
    let inode = fs::metadata(card.path(A)).unwrap().ino();
    card.run(std::slice::from_ref(&one)).unwrap();
    let found = fs::metadata(card.path(A)).unwrap();
    assert_eq!((found.ino(), found.modified().unwrap()), (inode, then));
    assert_eq!(card.recorded(), ["a"]);
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.parts(), 0);
}

#[test]
fn an_edited_file_at_the_same_path_stays() {
    let mut card = Card::new();
    card.run(&[song("a", "1", A)]).unwrap();
    card.put(A, b"mine now");
    assert_eq!(card.run(&[song("a", "2", A)]), Ok(vec![A.to_owned()]));
    assert_eq!(card.read(A), b"mine now");
    assert_eq!(card.state.tracks().unwrap()["a"].rev, "1");
}

#[test]
fn a_path_out_of_the_root_is_refused() {
    let mut card = Card::new();
    let out = song("a", "1", "../x");
    let fake = provider(std::slice::from_ref(&out));
    storage(card.ask(&fake, std::slice::from_ref(&out)));
    storage(card.ask(&fake, &[replacing(song("a", "1", A), "../x")]));
    assert!(fake.log().is_empty());
    assert!(!card.root.parent().unwrap().join("x").exists());

    // A card that is not there is not made on whatever is underneath.
    let inserted = card.root.clone();
    card.root = card.root.join("gone");
    storage(card.ask(&fake, &[song("a", "1", A)]));
    storage(card.ask(&fake, &[]));
    assert!(!card.root.exists());
    assert!(fake.log().is_empty());

    // Nor is one that is pulled between two songs.
    card.root = inserted;
    let songs = [song("a", "1", A), song("b", "1", B)];
    let go = AtomicBool::new(false);
    let pulled = PullAfterOne(&card.root);
    let result = download_all(
        &card.root,
        &mut card.state,
        &provider(&songs),
        &plan(&songs),
        &go,
        &pulled,
    );
    storage(result);
    assert!(!card.root.exists());
}

struct PullAfterOne<'a>(&'a Path);

impl Sink for PullAfterOne<'_> {
    fn event(&self, event: Event) {
        if matches!(event, Event::Downloading { done: 1, .. }) && self.0.exists() {
            fs::rename(self.0, self.0.with_extension("pulled")).unwrap();
        }
    }
}

struct StopAfterOne<'a>(&'a AtomicBool);

impl Sink for StopAfterOne<'_> {
    fn event(&self, event: Event) {
        if matches!(event, Event::Downloading { done: 1, .. }) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}

#[test]
fn cancel_between_tracks() {
    let mut card = Card::new();
    let songs = [song("a", "1", A), song("b", "1", B)];
    let fake = provider(&songs);
    let cancel = AtomicBool::new(false);
    let result = download_all(
        &card.root,
        &mut card.state,
        &fake,
        &plan(&songs),
        &cancel,
        &StopAfterOne(&cancel),
    );
    assert!(matches!(result, Err(SyncError::Cancelled)), "{result:?}");
    assert_eq!(card.recorded(), ["a"]);
    assert_eq!(fake.log(), ["download a"]);
    assert!(!card.path(B).exists());
}
