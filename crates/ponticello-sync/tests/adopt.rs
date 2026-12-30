use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use ponticello_proto::fingerprint::SongPrint;
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{Event, Policy, Sink, SyncError, TrackInfo};
use ponticello_sync::names::track_path;
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const LIST: &str = "pl-1";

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

fn files(names: &[&str]) -> BTreeMap<String, Vec<u8>> {
    names
        .iter()
        .map(|name| (format!("tr-{name}"), bytes(name)))
        .collect()
}

fn source(generation: &str, names: &[&str]) -> FakeProvider {
    FakeProvider::new(content(generation, names), files(names))
}

fn downloads(provider: &FakeProvider) -> usize {
    let log = provider.log();
    log.iter()
        .filter(|call| call.starts_with("download"))
        .count()
}

#[derive(Default)]
struct Told(RefCell<Vec<String>>);

impl Sink for Told {
    fn event(&self, event: Event) {
        self.0.borrow_mut().push(format!("{event:?}"));
    }
}

/// Every file and folder under the card, with what is in a file and when it was written.
type Picture = BTreeMap<PathBuf, Option<(Vec<u8>, SystemTime)>>;

struct Card {
    dir: TempDir,
    root: PathBuf,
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
            free: 1 << 30,
        }
    }

    fn sync(&self, provider: &dyn Provider) -> Result<Report, SyncError> {
        self.sync_until(provider, &AtomicBool::new(false))
    }

    fn sync_until(
        &self,
        provider: &dyn Provider,
        cancel: &AtomicBool,
    ) -> Result<Report, SyncError> {
        self.sync_told(provider, cancel, &Told::default())
    }

    fn sync_told(
        &self,
        provider: &dyn Provider,
        cancel: &AtomicBool,
        told: &Told,
    ) -> Result<Report, SyncError> {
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
        run(&job, provider, cancel, told)
    }

    fn with(names: &[&str]) -> Card {
        let card = Card::new();
        card.sync(&source("g1", names)).unwrap();
        card
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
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

/// A card with these songs on it and no record of them.
fn unrecorded(names: &[&str]) -> Card {
    let card = Card::with(names);
    fs::remove_file(card.dir.path().join("state.db")).unwrap();
    card
}

#[test]
fn songs_on_the_card_without_a_record_are_not_fetched_again() {
    let card = unrecorded(&["a", "b", "c"]);
    let before = card.picture();
    let provider = source("g1", &["a", "b", "c", "d"]);
    let done = card.sync(&provider).unwrap();
    assert_eq!((done.added, done.removed, downloads(&provider)), (1, 0, 1));
    let after = card.picture();
    for name in ["a", "b", "c"] {
        let path = card.path(&path(name));
        assert_eq!(after[&path], before[&path], "{name}");
    }
    let again = source("g1", &["a", "b", "c", "d"]);
    assert_eq!(card.sync(&again).unwrap().added, 0);
    assert_eq!(downloads(&again), 0);
}

#[test]
fn songs_on_the_card_without_a_record_need_no_second_room() {
    let mut card = unrecorded(&["a", "b", "c"]);
    card.free = 1;
    let provider = source("g1", &["a", "b", "c"]);
    assert_eq!(card.sync(&provider), Ok(report(0, 0, 1)));
}

#[test]
fn a_file_of_the_same_name_and_size_but_other_content_stays_and_is_not_recorded() {
    let card = unrecorded(&["a", "b"]);
    let other = vec![b'x'; bytes("a").len()];
    fs::write(card.path(&path("a")), &other).unwrap();
    let provider = source("g1", &["a", "b"]);
    let done = card.sync(&provider).unwrap();
    assert_eq!((done.added, done.removed), (0, 0));
    assert!(done.kept.contains(&path("a")), "{:?}", done.kept);
    assert_eq!(downloads(&provider), 1);
    assert_eq!(fs::read(card.path(&path("a"))).unwrap(), other);
}

#[test]
fn a_file_of_another_size_is_not_asked_about() {
    let card = unrecorded(&["a"]);
    fs::write(card.path(&path("a")), b"short").unwrap();
    let provider = source("g1", &["a"]);
    card.sync(&provider).unwrap();
    assert!(!provider.log().iter().any(|call| call.starts_with("finger")));
    assert_eq!(fs::read(card.path(&path("a"))).unwrap(), b"short");
}

#[test]
fn songs_nobody_asks_for_stay_on_a_card_without_a_record() {
    let card = unrecorded(&["a", "b"]);
    let done = card.sync(&source("g2", &["a"])).unwrap();
    assert_eq!(done.removed, 0);
    assert!(card.has("b"));
}

#[test]
fn a_source_without_fingerprints_is_asked_once_and_everything_comes_as_before() {
    let card = unrecorded(&["a", "b"]);
    let provider = source("g1", &["a", "b"]);
    provider.without_fingerprints();
    assert_eq!(card.sync(&provider), Ok(report(2, 0, 1)));
    assert_eq!(downloads(&provider), 2);
}

#[test]
fn a_card_with_its_record_is_never_compared() {
    let card = Card::with(&["a", "b"]);
    let provider = source("g1", &["a", "b"]);
    card.sync(&provider).unwrap();
    assert!(!provider.log().iter().any(|call| call.starts_with("finger")));
}

#[test]
fn an_old_record_is_filled_up_with_the_songs_it_lacks() {
    let card = Card::with(&["a"]);
    let db = card.dir.path().join("state.db");
    let old = fs::read(&db).unwrap();
    card.sync(&source("g2", &["a", "b", "c"])).unwrap();
    fs::write(&db, old).unwrap();
    let provider = source("g2", &["a", "b", "c"]);
    let done = card.sync(&provider).unwrap();
    assert_eq!((done.added, done.removed, downloads(&provider)), (0, 0, 0));
    assert!(provider.log().contains(&"fingerprints 2".to_owned()));
}

/// Says cancel while it answers the second request for fingerprints.
struct Cancelling<'a>(FakeProvider, &'a AtomicBool);

impl Provider for Cancelling<'_> {
    fn ping(&self) -> Result<(), SyncError> {
        self.0.ping()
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
    fn fingerprints(&self, ids: &[&str]) -> Result<Vec<SongPrint>, SyncError> {
        let prints = self.0.fingerprints(ids);
        self.1.store(asked(&self.0).len() == 2, Ordering::SeqCst);
        prints
    }
}

fn asked(provider: &FakeProvider) -> Vec<String> {
    let mut log = provider.log();
    log.retain(|call| call.starts_with("finger"));
    log
}

#[test]
fn a_cancelled_comparison_changes_no_file_and_goes_on_where_it_stopped() {
    let names: Vec<String> = (0..60).map(|n| format!("s{n:02}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let source = || {
        let files = names.iter().map(|n| (format!("tr-{n}"), bytes(n)));
        FakeProvider::new(content("g1", &names), files.collect())
    };
    let card = Card::new();
    card.sync(&source()).unwrap();
    fs::remove_file(card.dir.path().join("state.db")).unwrap();
    let before = card.picture();
    let cancel = AtomicBool::new(false);
    let first = Cancelling(source(), &cancel);
    assert_eq!(card.sync_until(&first, &cancel), Err(SyncError::Cancelled));
    assert_eq!(asked(&first.0), ["fingerprints 50", "fingerprints 10"]);
    assert_eq!(card.picture(), before);
    let next = source();
    assert_eq!(card.sync(&next).unwrap().added, 0);
    assert_eq!(asked(&next), ["fingerprints 10"]);
    assert_eq!(downloads(&next), 0);
}

#[test]
fn a_comparison_says_how_far_it_is() {
    let names: Vec<String> = (0..120).map(|n| format!("s{n:03}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let card = unrecorded(&names);
    let compared = |card: &Card| {
        let told = Told::default();
        let go = AtomicBool::new(false);
        card.sync_told(&source("g1", &names), &go, &told).unwrap();
        let told = told.0.into_inner();
        assert_eq!(told[0], "Checking");
        let compared = told
            .into_iter()
            .filter(|event| event.starts_with("Comparing"));
        compared.collect::<Vec<_>>()
    };
    let steps = [0, 50, 100].map(|done| format!("Comparing {{ done: {done}, of: 120 }}"));
    assert_eq!(compared(&card), steps);
    assert_eq!(compared(&card), [""; 0], "nothing left to compare");
}
