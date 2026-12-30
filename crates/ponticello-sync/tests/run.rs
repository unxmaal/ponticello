use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use ponticello_proto::hex::sha256_hex;
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::wire::{Absent, Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{Event, Policy, Refusal, Sink, SyncError, TrackInfo};
use ponticello_sync::names::track_path;
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const LIST: &str = "pl-1";
const M3U: &str = "Playlists/Road.m3u8";

fn bytes(name: &str) -> Vec<u8> {
    format!("the song called {name};").into_bytes()
}

fn info(name: &str) -> TrackInfo {
    TrackInfo {
        id: format!("tr-{name}"),
        rev: "1".to_owned(),
        title: name.to_owned(),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 61,
        size: bytes(name).len() as u64,
        suffix: "mp3".to_owned(),
    }
}

fn path(name: &str) -> String {
    track_path(&info(name))
}

fn part(name: &str) -> String {
    let id = format!("tr-{name}");
    format!(".ponticello/part/{}.part", &sha256_hex(id.as_bytes())[..8])
}

fn song(name: &str) -> Song {
    let info = info(name);
    Song {
        id: info.id,
        is_dir: false,
        title: info.title,
        artist: info.artist,
        album: info.album,
        display_album_artist: info.album_artist,
        track: info.track,
        disc_number: info.disc,
        duration: info.seconds,
        size: info.size,
        suffix: info.suffix,
        content_type: "audio/mpeg".to_owned(),
        ponticello_rev: Some(info.rev),
    }
}

fn content(generation: &str, names: &[&str]) -> Vec<Playlist> {
    vec![Playlist {
        info: PlaylistInfo {
            id: LIST.to_owned(),
            name: "Road".to_owned(),
            song_count: names.len() as u32,
            duration: 0,
            created: "2026-12-26T21:05:56Z".to_owned(),
            changed: "2026-12-26T21:05:56Z".to_owned(),
        },
        entry: names.iter().map(|name| song(name)).collect(),
        ponticello: Some(SnapshotInfo {
            generation: generation.to_owned(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 3,
        }),
    }]
}

fn files() -> BTreeMap<String, Vec<u8>> {
    ["a", "b", "c", "d"]
        .iter()
        .map(|name| (format!("tr-{name}"), bytes(name)))
        .collect()
}

fn source(generation: &str, names: &[&str]) -> FakeProvider {
    FakeProvider::new(content(generation, names), files())
}

fn downloads(provider: &FakeProvider) -> usize {
    let log = provider.log();
    log.iter()
        .filter(|call| call.starts_with("download"))
        .count()
}

#[derive(Default)]
struct Events {
    seen: RefCell<Vec<Event>>,
    /// Written over when the sync says Finishing, as a user might just then.
    edit: RefCell<Option<PathBuf>>,
}

impl Sink for Events {
    fn event(&self, event: Event) {
        if event == Event::Finishing {
            if let Some(path) = self.edit.take() {
                fs::write(path, b"edited during the sync").unwrap();
            }
        }
        self.seen.borrow_mut().push(event);
    }
}

struct Deaf(FakeProvider);

impl Provider for Deaf {
    fn ping(&self) -> Result<(), SyncError> {
        Err(SyncError::Source("unreachable".to_owned()))
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        self.0.playlists()
    }

    fn playlist(&self, id: &str) -> Result<Playlist, SyncError> {
        self.0.playlist(id)
    }

    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        self.0.download(track, part, cancel, progress)
    }

    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError> {
        self.0.send_listens(listens)
    }
}

/// Every file and folder under the card, with what is in a file and when it was written.
type Picture = BTreeMap<PathBuf, Option<(Vec<u8>, SystemTime)>>;

struct Card {
    dir: TempDir,
    root: PathBuf,
    events: Events,
    free: u64,
}

impl Card {
    fn new() -> Card {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fs::create_dir(&root).unwrap();
        Card {
            dir,
            root,
            events: Events::default(),
            free: 1 << 30,
        }
    }

    fn sync(&self, provider: &dyn Provider) -> Result<Report, SyncError> {
        let job = Job {
            root: &self.root,
            state_file: &self.dir.path().join("state.db"),
            instance: "0123abcd",
            playlists: &[LIST.to_owned()],
            policy: Policy {
                free_bytes: self.free,
                reserve_bytes: 0,
                budget_bytes: None,
                removals_confirmed: false,
            },
            history: None,
        };
        run(&job, provider, &AtomicBool::new(false), &self.events)
    }

    fn with(names: &[&str]) -> Card {
        let card = Card::new();
        card.sync(&source("g1", names)).unwrap();
        card
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn has(&self, name: &str) -> bool {
        fs::read(self.path(&path(name))).is_ok_and(|read| read == bytes(name))
    }

    fn picture(&self) -> Picture {
        let mut picture = Picture::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let found = if path.is_dir() {
                    folders.push(path.clone());
                    None
                } else {
                    let written = fs::metadata(&path).unwrap().modified().unwrap();
                    Some((fs::read(&path).unwrap(), written))
                };
                picture.insert(path, found);
            }
        }
        picture
    }
}

fn report(added: usize, removed: usize, playlists: usize) -> Report {
    Report {
        added,
        removed,
        playlists,
        kept: Vec::new(),
        deferred: Vec::new(),
        stale: false,
        listens_sent: 0,
        listens_refused: 0,
        listens_unapplied: 3,
        listens_failed: false,
    }
}

#[test]
fn first_sync_brings_everything() {
    let card = Card::new();
    let done = card.sync(&source("g1", &["a", "b", "c"]));
    assert_eq!(done, Ok(report(3, 0, 1)));
    assert!(card.has("a") && card.has("b") && card.has("c"));
    let text = fs::read_to_string(card.path(M3U)).unwrap();
    assert!(text.contains(&path("c")), "{text}");
}

#[test]
fn second_sync_does_nothing() {
    let card = Card::with(&["a", "b", "c"]);
    let before = card.picture();
    let provider = source("g1", &["a", "b", "c"]);
    assert_eq!(card.sync(&provider), Ok(report(0, 0, 0)));
    assert_eq!(downloads(&provider), 0);
    assert_eq!(card.picture(), before);
}

#[test]
fn a_dropped_track_is_removed() {
    let card = Card::with(&["a", "b"]);
    assert_eq!(card.sync(&source("g2", &["a"])), Ok(report(0, 1, 1)));
    assert!(card.has("a"));
    assert!(!card.path(&path("b")).exists());
}

#[test]
fn a_failed_download_removes_nothing() {
    let card = Card::with(&["a", "b"]);
    let provider = source("g2", &["a", "c"]);
    provider.fail_download("tr-c", 9);
    let done = card.sync(&provider);
    assert!(matches!(done, Err(SyncError::Source(_))), "{done:?}");
    assert!(card.has("b"));
}

#[test]
fn a_source_that_moves_removes_nothing() {
    let card = Card::with(&["a", "b"]);
    let provider = source("g2", &["a", "c"]);
    provider.then(content("g3", &["a", "c"]));
    assert_eq!(card.sync(&provider), Err(SyncError::SourceMoved));
    assert!(card.has("c"));
    assert!(card.has("b"));
}

#[test]
fn a_stale_source_adds_and_keeps() {
    let card = Card::with(&["a", "b"]);
    card.put(&part("d"), b"half");
    let mut stale = content("g2", &["a", "c"]);
    stale[0].ponticello.as_mut().unwrap().stale = true;
    let done = card.sync(&FakeProvider::new(stale, files()));
    let expected = Report {
        stale: true,
        ..report(1, 0, 1)
    };
    assert_eq!(done, Ok(expected));
    assert!(card.has("b") && card.has("c"));
    assert!(card.path(&part("d")).exists());

    // Stale only at the second look is stale too.
    let mut later = content("g3", &["a"]);
    later[0].ponticello.as_mut().unwrap().stale = true;
    let provider = source("g3", &["a"]);
    provider.then(later);
    let done = card.sync(&provider).unwrap();
    assert_eq!((done.removed, done.stale), (0, true));
    assert!(card.has("b") && card.has("c"));
}

#[test]
fn every_location_lost_changes_nothing() {
    let card = Card::with(&["a", "b"]);
    let before = card.picture();
    let mut lost = content("g2", &[]);
    lost[0].ponticello.as_mut().unwrap().held = ["a", "b"]
        .iter()
        .zip(0..)
        .map(|(name, position)| Absent {
            id: format!("tr-{name}"),
            title: (*name).to_owned(),
            reason: "noLocation".to_owned(),
            position,
        })
        .collect();
    let done = card.sync(&FakeProvider::new(lost, files()));
    assert_eq!(done, Ok(report(0, 0, 0)));
    assert_eq!(card.picture(), before);
}

#[test]
fn an_unreachable_source_changes_nothing() {
    let card = Card::with(&["a", "b"]);
    let before = card.picture();
    let done = card.sync(&Deaf(source("g2", &["a", "c"])));
    assert_eq!(done, Err(SyncError::Source("unreachable".to_owned())));
    assert_eq!(card.picture(), before);
}

#[test]
fn a_missing_card_is_not_created() {
    let mut card = Card::new();
    card.root = card.dir.path().join("gone");
    let done = card.sync(&source("g1", &["a"]));
    assert!(matches!(done, Err(SyncError::Storage(_))), "{done:?}");
    assert!(!card.root.exists());
}

#[test]
fn a_refusal_downloads_nothing() {
    let mut card = Card::new();
    card.free = 3;
    let provider = source("g1", &["a"]);
    let done = card.sync(&provider);
    let refusal = Refusal::NoSpace {
        needed: info("a").size,
        free: 3,
    };
    assert_eq!(done, Err(SyncError::Refused(refusal)));
    assert_eq!(downloads(&provider), 0);
}

#[test]
fn two_at_once_is_busy() {
    let card = Card::new();
    card.put(".ponticello/lock", b"");
    let held = File::open(card.path(".ponticello/lock")).unwrap();
    held.try_lock().unwrap();
    let provider = source("g1", &["a"]);
    assert_eq!(card.sync(&provider), Err(SyncError::Busy));
    assert_eq!(downloads(&provider), 0);
}

#[test]
fn a_lock_left_by_a_crash_does_not_block() {
    let card = Card::new();
    card.put(".ponticello/lock", b"");
    assert_eq!(card.sync(&source("g1", &["a"])), Ok(report(1, 0, 1)));
}

#[test]
fn events_come_in_order() {
    let card = Card::new();
    card.sync(&source("g1", &["a", "b"])).unwrap();
    let events = card.events.seen.borrow();
    let planned = Event::Planned {
        downloads: 2,
        bytes: info("a").size + info("b").size,
        removals: 0,
    };
    assert_eq!(events[..2], [Event::Checking, planned]);
    assert_eq!(events.last(), Some(&Event::Finishing));
    let between = &events[2..events.len() - 1];
    let done: Vec<usize> = between
        .iter()
        .map(|event| match event {
            Event::Downloading { done, of: 2, .. } => *done,
            other => panic!("{other:?} among the downloads"),
        })
        .collect();
    assert!(done.contains(&1) && done.contains(&2), "{done:?}");
}

#[test]
fn leftover_parts_go() {
    let card = Card::new();
    let left = part("gone");
    let rev = format!("{left}.rev");
    let outside = [".ponticello/mine.part", "Music/mine.part"];
    card.put(&left, b"half");
    card.put(&rev, b"1");
    for other in outside {
        card.put(other, b"mine");
    }
    card.put(".ponticello/part/folder/mine.part", b"mine");

    let provider = source("g1", &["a"]);
    provider.fail_download("tr-a", 9);
    card.sync(&provider).unwrap_err();
    assert!(card.path(&left).exists() && card.path(&rev).exists());

    card.sync(&source("g1", &["a"])).unwrap();
    assert!(!card.path(&left).exists());
    assert!(!card.path(&rev).exists());
    assert!(outside.iter().all(|other| card.path(other).exists()));
    assert!(card.path(".ponticello/part/folder/mine.part").exists());
}

#[test]
fn kept_files_are_reported() {
    let card = Card::with(&["a", "b"]);
    card.put(&path("c"), b"a stranger");
    card.put(&path("b"), b"my own cut of b");
    card.put(M3U, b"my own list");
    let done = card.sync(&source("g2", &["a", "c"])).unwrap();
    assert_eq!(done.kept, [path("c"), M3U.to_owned(), path("b")]);
    assert_eq!((done.added, done.removed, done.playlists), (0, 0, 0));

    // One that is edited after the card was looked at is named too.
    let card = Card::with(&["a", "b"]);
    *card.events.edit.borrow_mut() = Some(card.path(&path("b")));
    let done = card.sync(&source("g2", &["a"])).unwrap();
    assert_eq!((done.kept, done.removed), (vec![path("b")], 0));
}

#[test]
fn strangers_are_untouched() {
    let card = Card::new();
    card.put("Music/Mine/own.mp3", b"my song");
    card.put("Playlists/Mine.m3u8", b"my list");
    fs::create_dir(card.path("Mine")).unwrap();
    let theirs = |picture: Picture| -> Picture {
        picture
            .into_iter()
            .filter(|(path, _)| {
                path.strip_prefix(&card.root)
                    .unwrap()
                    .to_string_lossy()
                    .contains("Mine")
            })
            .collect()
    };
    let before = theirs(card.picture());
    assert_eq!(before.len(), 4);
    card.sync(&source("g1", &["a", "b"])).unwrap();
    assert_eq!(card.sync(&source("g2", &["a"])), Ok(report(0, 1, 1)));
    assert_eq!(theirs(card.picture()), before);
}
