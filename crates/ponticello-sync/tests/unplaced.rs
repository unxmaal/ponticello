use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{Event, Policy, Sink, TrackInfo};
use ponticello_sync::names::track_path;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const LIST: &str = "pl-1";
const M3U: &str = "Playlists/Road.m3u8";
const STRANGER: &[u8] = b"a stranger";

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

fn newer(name: &str, album: &str, suffix: &str) -> TrackInfo {
    TrackInfo {
        rev: "2".to_owned(),
        album: album.to_owned(),
        suffix: suffix.to_owned(),
        ..info(name)
    }
}

fn path(name: &str) -> String {
    track_path(&info(name))
}

fn song(info: TrackInfo) -> Song {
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

fn source(generation: &str, tracks: Vec<TrackInfo>) -> FakeProvider {
    let files: BTreeMap<String, Vec<u8>> = ["a", "b", "c"]
        .iter()
        .map(|name| (format!("tr-{name}"), bytes(name)))
        .collect();
    let playlist = Playlist {
        info: PlaylistInfo {
            id: LIST.to_owned(),
            name: "Road".to_owned(),
            song_count: tracks.len() as u32,
            duration: 0,
            created: "2026-12-26T21:05:56Z".to_owned(),
            changed: "2026-12-26T21:05:56Z".to_owned(),
        },
        entry: tracks.into_iter().map(song).collect(),
        ponticello: Some(SnapshotInfo {
            generation: generation.to_owned(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 0,
        }),
    };
    FakeProvider::new(vec![playlist], files)
}

fn plain(generation: &str, names: &[&str]) -> FakeProvider {
    source(generation, names.iter().map(|name| info(name)).collect())
}

/// The playlist text with a line for each (title, path).
fn text(lines: &[(&str, &str)]) -> String {
    let mut text = "#EXTM3U\n".to_owned();
    for (title, rel) in lines {
        text.push_str(&format!("#EXTINF:61,Artist - {title}\n../{rel}\n"));
    }
    text
}

#[derive(Default)]
struct Events {
    /// Written over once the first download is done, as a user might just then.
    edit: RefCell<Option<PathBuf>>,
}

impl Sink for Events {
    fn event(&self, event: Event) {
        if matches!(event, Event::Downloading { done: 1, .. }) {
            if let Some(path) = self.edit.take() {
                fs::write(path, STRANGER).unwrap();
            }
        }
    }
}

struct Card {
    dir: TempDir,
    root: PathBuf,
    events: Events,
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
        }
    }

    fn with(names: &[&str]) -> Card {
        let card = Card::new();
        card.sync(&plain("g1", names));
        card
    }

    fn sync(&self, provider: &FakeProvider) -> Report {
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
        run(&job, provider, &AtomicBool::new(false), &self.events).unwrap()
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn list(&self) -> String {
        fs::read_to_string(self.root.join(M3U)).unwrap()
    }

    fn written(&self) -> SystemTime {
        fs::metadata(self.root.join(M3U))
            .unwrap()
            .modified()
            .unwrap()
    }
}

#[test]
fn a_new_song_in_the_way_has_no_line() {
    let card = Card::new();
    card.put(&path("b"), STRANGER);
    let done = card.sync(&plain("g1", &["a", "b", "c"]));
    assert_eq!(done.kept, [path("b")]);
    let expected = text(&[("a", &path("a")), ("c", &path("c"))]);
    assert_eq!(card.list(), expected);

    // A playlist that the user edited is still kept and named.
    let card = Card::with(&["a"]);
    card.put(M3U, b"my own list");
    card.put(&path("b"), STRANGER);
    let done = card.sync(&plain("g2", &["a", "b", "c"]));
    assert_eq!(done.kept, [path("b"), M3U.to_owned()]);
    assert_eq!((done.added, done.playlists), (1, 0));
    assert_eq!(card.list(), "my own list");
}

#[test]
fn a_moved_song_keeps_its_old_line() {
    let moved = newer("b", "Other", "mp3");
    let new_path = track_path(&moved);
    let card = Card::with(&["a", "b"]);
    card.put(&new_path, STRANGER);
    let done = card.sync(&source("g2", vec![info("a"), moved, info("c")]));
    assert_eq!(done.kept, [new_path]);
    let expected = text(&[("a", &path("a")), ("b", &path("b")), ("c", &path("c"))]);
    assert_eq!(card.list(), expected);
    assert_eq!(fs::read(card.root.join(path("b"))).unwrap(), bytes("b"));

    // With the old file gone there is no old path to name.
    let other = newer("b", "Album", "flac");
    let new_path = track_path(&other);
    let card = Card::with(&["a", "b"]);
    fs::remove_file(card.root.join(path("b"))).unwrap();
    card.put(&new_path, STRANGER);
    let done = card.sync(&source("g2", vec![info("a"), other]));
    assert_eq!(done.kept, [new_path]);
    assert_eq!(card.list(), text(&[("a", &path("a"))]));

    // Nor when the user's file has taken the old path itself, during the sync.
    let card = Card::with(&["a", "b"]);
    *card.events.edit.borrow_mut() = Some(card.root.join(path("b")));
    let newest = vec![
        newer("a", "Album", "mp3"),
        newer("b", "Album", "mp3"),
        info("c"),
    ];
    let done = card.sync(&source("g2", newest));
    assert_eq!(done.kept, [path("b")]);
    let expected = text(&[("a", &path("a")), ("c", &path("c"))]);
    assert_eq!(card.list(), expected);
}

#[test]
fn the_line_comes_when_the_way_is_free() {
    let card = Card::new();
    card.put(&path("b"), STRANGER);
    card.sync(&plain("g1", &["a", "b"]));
    assert_eq!(card.list(), text(&[("a", &path("a"))]));

    fs::remove_file(card.root.join(path("b"))).unwrap();
    let done = card.sync(&plain("g1", &["a", "b"]));
    assert_eq!((done.added, done.playlists), (1, 1));
    assert_eq!(fs::read(card.root.join(path("b"))).unwrap(), bytes("b"));
    let expected = text(&[("a", &path("a")), ("b", &path("b"))]);
    assert_eq!(card.list(), expected);
}

#[test]
fn nothing_in_the_way_changes_nothing() {
    let card = Card::with(&["a", "b"]);
    let moved = newer("b", "Other", "mp3");
    let new_path = track_path(&moved);
    let done = card.sync(&source("g2", vec![info("a"), moved, info("c")]));
    assert_eq!(done.kept, Vec::<String>::new());
    assert_eq!((done.added, done.playlists), (2, 1));
    let expected = text(&[("a", &path("a")), ("b", &new_path), ("c", &path("c"))]);
    assert_eq!(card.list(), expected);
}

#[test]
fn a_second_sync_is_quiet() {
    let card = Card::new();
    card.put(&path("b"), STRANGER);
    card.sync(&plain("g1", &["a", "b"]));
    let written = card.written();
    let done = card.sync(&plain("g1", &["a", "b"]));
    assert_eq!(done.kept, [path("b")]);
    assert_eq!(done.playlists, 0);
    assert_eq!(card.written(), written);
    assert_eq!(card.list(), text(&[("a", &path("a"))]));
}
