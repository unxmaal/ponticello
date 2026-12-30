use ponticello_bridge::changes::Facts;
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::counts::Counts;
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{Library, LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen, Outcome};
use ponticello_testkit::fake_counts::FakeCounts;
use ponticello_testkit::fake_library::FakeLibrary;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;
const LIST: &str = "AAAAAAAAAAAAAAAA";
const SONG: &str = "1111111111111111";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

type Log = Arc<Mutex<Vec<&'static str>>>;

fn note(log: &Log, what: &'static str) {
    log.lock().expect("log").push(what);
}

struct LoggedLibrary {
    inner: FakeLibrary,
    log: Log,
}

impl Library for LoggedLibrary {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.inner.list()
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        note(&self.log, "playlist");
        self.inner.playlist(pid)
    }
}

struct LoggedCounts {
    inner: FakeCounts,
    log: Log,
}

impl Counts for LoggedCounts {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError> {
        self.inner.facts(pids)
    }

    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError> {
        note(&self.log, "set");
        self.inner.set(pid, kind, count, at)
    }
}

struct World {
    dir: TempDir,
    library: FakeLibrary,
    counts: FakeCounts,
    log: Log,
}

impl World {
    fn new() -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("Music");
        fs::create_dir(&root).expect("root");
        let song = root.join("one.mp3");
        fs::write(&song, b"1234567").expect("song");
        let library = FakeLibrary::new(vec![RawPlaylist {
            pid: LIST.to_string(),
            name: "List".to_string(),
            tracks: vec![RawTrack {
                pid: SONG.to_string(),
                name: "Song".to_string(),
                artist: "Artist".to_string(),
                album: "Album".to_string(),
                album_artist: "Band".to_string(),
                track: 1,
                disc: 1,
                seconds: 200.0,
                size: 7,
                kind: "MPEG audio file".to_string(),
                class: "fileTrack".to_string(),
                location: Some(song.to_str().expect("utf-8").to_string()),
            }],
        }]);
        let facts = Facts {
            plays: 4,
            last_play: Some(500),
            skips: 1,
            last_skip: Some(100),
        };
        World {
            dir,
            library,
            counts: FakeCounts::new(BTreeMap::from([(SONG.to_string(), facts)])),
            log: Log::default(),
        }
    }

    fn plain(&self) -> Source {
        let root = RootConfig {
            path: self.dir.path().join("Music"),
            volume_uuid: UUID.to_string(),
        };
        let config = Config {
            instance: INSTANCE.to_string(),
            listen: "127.0.0.1:4747".to_string(),
            names: Vec::new(),
            playlists: vec![LIST.to_string()],
            api_key_sha256: "0".repeat(64),
            launch_music: false,
            write_history: true,
            write_stars: false,
            photo_albums: Vec::new(),
            roots: vec![root.clone()],
        };
        let library = LoggedLibrary {
            inner: self.library.clone(),
            log: self.log.clone(),
        };
        Source::new(
            Box::new(library),
            Arc::new(Roots::new(vec![root], Box::new(Fake))),
            &config,
            self.dir.path().join("snapshot.json"),
            Box::new(|| NOW),
        )
    }

    fn with(&self, writing: bool) -> Source {
        let ledger = Ledger::open(&self.dir.path().join("ledger.db"), INSTANCE).expect("ledger");
        let counts = writing.then(|| {
            Box::new(LoggedCounts {
                inner: self.counts.clone(),
                log: self.log.clone(),
            }) as Box<dyn Counts>
        });
        let log = self.log.clone();
        self.plain()
            .with_history(ledger, counts, Box::new(move || note(&log, "pause")))
    }

    fn log(&self) -> Vec<&'static str> {
        self.log.lock().expect("log").clone()
    }
}

fn take(source: &Source) {
    let listen = Listen {
        id: format!("{:032x}", 1),
        track: make_id(IdKind::Track, INSTANCE, SONG),
        started: 1_300,
        ended: 1_500,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    };
    let receipt = source
        .take_listens(std::slice::from_ref(&listen))
        .expect("taken");
    assert_eq!(receipt.stored, vec![listen.id]);
}

#[test]
fn listens_are_written_before_music_is_read() {
    let world = World::new();
    let source = world.with(true);
    take(&source);
    source.refresh().expect("served");
    let log = world.log();
    let set = log.iter().position(|what| *what == "set").expect("a set");
    let read = log.iter().position(|what| *what == "playlist");
    assert!(set < read.expect("a read"), "{log:?}");
}

#[test]
fn new_listens_end_the_60_seconds() {
    let world = World::new();
    let source = world.with(true);
    source.refresh().expect("first");
    take(&source);
    source.refresh().expect("again");
    assert_eq!(world.library.calls(), 2);
}

#[test]
fn repeated_listens_do_not() {
    let world = World::new();
    let source = world.with(true);
    take(&source);
    source.refresh().expect("first");
    take(&source);
    source.refresh().expect("cached");
    assert_eq!(world.library.calls(), 1);
}

#[test]
fn it_waits_for_the_smart_playlists() {
    let world = World::new();
    let source = world.with(true);
    take(&source);
    source.refresh().expect("served");
    assert_eq!(world.log(), ["set", "pause", "playlist"]);
}

#[test]
fn nothing_to_write_no_wait() {
    let empty = World::new();
    empty.with(true).refresh().expect("served");
    assert_eq!(empty.log(), ["playlist"]);

    let off = World::new();
    let source = off.with(false);
    take(&source);
    source.refresh().expect("served");
    assert_eq!(off.log(), ["playlist"]);
}

#[test]
fn a_failed_write_still_reads() {
    let world = World::new();
    world.counts.fail_set(SONG);
    let source = world.with(true);
    take(&source);
    let served = source.refresh().expect("served");
    assert_eq!(world.log(), ["set", "pause", "playlist"]);
    assert!(!served.stale);
    assert_eq!(served.unapplied, 1);
}

#[test]
fn writing_off_only_collects() {
    let world = World::new();
    let source = world.with(false);
    take(&source);
    let served = source.refresh().expect("served");
    assert!(!world.log().contains(&"set"));
    assert_eq!(served.unapplied, 1);
}

#[test]
fn no_history_no_listens() {
    let world = World::new();
    assert!(world.plain().take_listens(&[]).is_err());
}

#[test]
fn latest_tells_too() {
    let world = World::new();
    let source = world.with(false);
    assert_eq!(source.refresh().expect("served").unapplied, 0);
    take(&source);
    assert_eq!(source.latest().expect("latest").unapplied, 1);
}
