use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::inventory::take;
use ponticello_sync::model::{Event, Have, Health, Policy, Sink, SyncError, TrackInfo};
use ponticello_sync::names::track_path;
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_sync::state::State;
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
            unapplied: 0,
        }),
    }]
}

fn files() -> BTreeMap<String, Vec<u8>> {
    ["a", "b", "c"]
        .iter()
        .map(|name| (format!("tr-{name}"), bytes(name)))
        .collect()
}

fn source(generation: &str, names: &[&str]) -> FakeProvider {
    FakeProvider::new(content(generation, names), files())
}

#[derive(Default)]
struct Events(RefCell<Vec<Event>>);

impl Sink for Events {
    fn event(&self, event: Event) {
        self.0.borrow_mut().push(event);
    }
}

/// Sets the flag during the call that `at` names, as the log names it.
struct Cancelling<'a> {
    inner: FakeProvider,
    flag: &'a AtomicBool,
    at: String,
}

impl Cancelling<'_> {
    fn called(&self, call: &str) {
        if call == self.at {
            self.flag.store(true, Ordering::SeqCst);
        }
    }
}

impl Provider for Cancelling<'_> {
    fn ping(&self) -> Result<(), SyncError> {
        self.called("ping");
        self.inner.ping()
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        self.inner.playlists()
    }

    fn playlist(&self, id: &str) -> Result<Playlist, SyncError> {
        self.called(&format!("playlist {id}"));
        self.inner.playlist(id)
    }

    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        self.inner.download(track, part, cancel, progress)
    }

    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError> {
        self.inner.send_listens(listens)
    }
}

struct Card {
    dir: TempDir,
    root: PathBuf,
    events: Events,
}

impl Card {
    fn with(names: &[&str]) -> Card {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fs::create_dir(&root).unwrap();
        let card = Card {
            dir,
            root,
            events: Events::default(),
        };
        card.sync(&source("g1", names), &AtomicBool::new(false))
            .unwrap();
        card.events.0.borrow_mut().clear();
        card
    }

    fn sync(&self, provider: &dyn Provider, cancel: &AtomicBool) -> Result<Report, SyncError> {
        let job = Job {
            root: &self.root,
            state_file: &self.dir.path().join("state.db"),
            instance: "0123abcd",
            playlists: &[LIST.to_owned()],
            policy: Policy {
                free_bytes: 1 << 30,
                reserve_bytes: 0,
                budget_bytes: None,
                removals_confirmed: false,
            },
            history: None,
        };
        run(&job, provider, cancel, &self.events)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn state(&self) -> State {
        State::open(&self.dir.path().join("state.db"), "0123abcd").unwrap()
    }

    fn look(&self) -> Result<Have, SyncError> {
        take(&self.root, &self.state())
    }

    // what the state records, and the bytes of the songs and the playlist
    fn picture(&self) -> impl PartialEq + std::fmt::Debug {
        let state = self.state();
        let files: Vec<_> = [path("a"), path("b"), path("c"), M3U.to_owned()]
            .iter()
            .map(|rel| fs::read(self.path(rel)).ok())
            .collect();
        (state.tracks().unwrap(), state.playlists().unwrap(), files)
    }
}

fn downloads(provider: &FakeProvider) -> usize {
    let log = provider.log();
    log.iter()
        .filter(|call| call.starts_with("download"))
        .count()
}

#[test]
fn a_song_of_the_right_size_is_not_read() {
    let card = Card::with(&["a"]);
    let file = card.path(&path("a"));
    fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
    let got = card.look().map(|have| have.tracks["tr-a"].health.clone());
    fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    assert_eq!(got, Ok(Health::Good));
}

#[test]
fn an_edited_song_of_the_same_size_is_not_removed() {
    let card = Card::with(&["a", "b"]);
    let edited = bytes("x");
    assert_eq!(edited.len(), bytes("b").len());
    fs::write(card.path(&path("b")), &edited).unwrap();
    let done = card
        .sync(&source("g2", &["a"]), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(fs::read(card.path(&path("b"))).unwrap(), edited);
    assert_eq!(done.kept, [path("b")]);
    assert_eq!(done.removed, 0);
}

#[test]
fn an_edited_song_of_the_same_size_is_not_replaced() {
    let card = Card::with(&["a", "b"]);
    let edited = bytes("x");
    assert_eq!(edited.len(), bytes("b").len());
    fs::write(card.path(&path("b")), &edited).unwrap();
    // the new revision has the same size, so only the fingerprint tells
    let mut later = content("g2", &["a", "b"]);
    later[0].entry[1].ponticello_rev = Some("2".to_owned());
    let mut served = files();
    served.insert("tr-b".to_owned(), bytes("y"));
    let done = card
        .sync(&FakeProvider::new(later, served), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(fs::read(card.path(&path("b"))).unwrap(), edited);
    assert_eq!(done.kept, [path("b")]);
}

#[test]
fn a_cancel_during_the_look_ends_it() {
    let card = Card::with(&["a", "b"]);
    let before = card.picture();
    let flag = AtomicBool::new(false);
    let provider = Cancelling {
        inner: source("g2", &["a", "c"]),
        flag: &flag,
        at: format!("playlist {LIST}"),
    };
    assert_eq!(card.sync(&provider, &flag), Err(SyncError::Cancelled));
    assert_eq!(downloads(&provider.inner), 0);
    assert_eq!(card.picture(), before);
    // the look was not finished, so nothing was planned
    assert_eq!(*card.events.0.borrow(), [Event::Checking]);
}

#[test]
fn a_cancel_before_the_list_is_asked_for_ends_it() {
    let card = Card::with(&["a"]);
    let flag = AtomicBool::new(false);
    let provider = Cancelling {
        inner: source("g2", &["a", "c"]),
        flag: &flag,
        at: "ping".to_owned(),
    };
    assert_eq!(card.sync(&provider, &flag), Err(SyncError::Cancelled));
    assert_eq!(provider.inner.log(), ["ping"]);
}

#[test]
fn a_missing_song_and_one_of_another_size_are_found() {
    let card = Card::with(&["a", "b"]);
    fs::remove_file(card.path(&path("a"))).unwrap();
    fs::write(
        card.path(&path("b")),
        b"longer than the song that was there",
    )
    .unwrap();
    let have = card.look().unwrap();
    assert_eq!(have.tracks["tr-a"].health, Health::Missing);
    assert_eq!(have.tracks["tr-b"].health, Health::Changed);
}
