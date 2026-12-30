use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::library::{Library, LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::source::{Source, SourceError};
use ponticello_bridge::volumes::Volumes;
use ponticello_testkit::fake_library::FakeLibrary;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;
const ONE: &str = "AAAAAAAAAAAAAAAA";
const TWO: &str = "BBBBBBBBBBBBBBBB";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

struct World {
    dir: TempDir,
    root: PathBuf,
    file: PathBuf,
    library: FakeLibrary,
    time: Arc<AtomicI64>,
}

fn track(n: u32, location: Option<String>) -> RawTrack {
    RawTrack {
        pid: format!("{n:016X}"),
        name: format!("Song {n}"),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        album_artist: "Band".to_string(),
        track: 1,
        disc: 1,
        seconds: 1.0,
        size: 7,
        kind: "MPEG audio file".to_string(),
        class: "fileTrack".to_string(),
        location,
    }
}

fn playlist(pid: &str, tracks: Vec<RawTrack>) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_string(),
        name: format!("List {pid}"),
        tracks,
    }
}

impl World {
    fn new() -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("Music");
        fs::create_dir(&root).expect("root");
        let song = root.join("one.mp3");
        fs::write(&song, b"1234567").expect("song");
        let song = song.to_str().expect("utf-8").to_string();
        let library = FakeLibrary::new(vec![
            playlist(ONE, vec![track(1, Some(song))]),
            playlist(TWO, Vec::new()),
        ]);
        World {
            file: dir.path().join("snapshot.json"),
            dir,
            root,
            library,
            time: Arc::new(AtomicI64::new(NOW)),
        }
    }

    fn source_with(&self, library: Box<dyn Library>, playlists: &[&str]) -> Source {
        let root = RootConfig {
            path: self.root.clone(),
            volume_uuid: UUID.to_string(),
        };
        let config = Config {
            instance: INSTANCE.to_string(),
            listen: "127.0.0.1:4747".to_string(),
            names: Vec::new(),
            playlists: playlists.iter().map(|pid| pid.to_string()).collect(),
            api_key_sha256: "0".repeat(64),
            launch_music: false,
            write_history: false,
            write_stars: false,
            photo_albums: Vec::new(),
            roots: vec![root.clone()],
        };
        let time = self.time.clone();
        Source::new(
            library,
            Arc::new(Roots::new(vec![root], Box::new(Fake))),
            &config,
            self.file.clone(),
            Box::new(move || time.load(Ordering::SeqCst)),
        )
    }

    fn source(&self) -> Source {
        self.source_with(Box::new(self.library.clone()), &[ONE, TWO])
    }

    fn pass(&self, seconds: i64) {
        self.time.fetch_add(seconds, Ordering::SeqCst);
    }

    fn silence(&self) {
        self.library.fail_with(LibraryError::Timeout);
    }

    fn remove_drive(&self) {
        fs::rename(&self.root, self.dir.path().join("gone")).expect("rename");
    }

    fn lose_locations(&self) {
        let lost = (1..=6).map(|n| track(n, None)).collect();
        self.library
            .set(vec![playlist(ONE, lost), playlist(TWO, Vec::new())]);
    }
}

// Holds every `playlist` call until the test lets go.
struct Held {
    inner: FakeLibrary,
    entered: Sender<()>,
    release: Mutex<Receiver<()>>,
}

impl Library for Held {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.inner.list()
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        self.entered.send(()).ok();
        self.release.lock().expect("lock").recv().ok();
        self.inner.playlist(pid)
    }
}

// The first call waits a while for a second caller, so two refreshes overlap if they can.
struct Meeting {
    inner: FakeLibrary,
    arrived: Mutex<usize>,
    both: Condvar,
}

impl Library for Meeting {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.inner.list()
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        let mut arrived = self.arrived.lock().expect("lock");
        *arrived += 1;
        self.both.notify_all();
        let wait = Duration::from_millis(500);
        drop(
            self.both
                .wait_timeout_while(arrived, wait, |n| *n < 2)
                .expect("wait"),
        );
        self.inner.playlist(pid)
    }
}

#[test]
fn the_first_refresh_asks_music() {
    let world = World::new();
    let served = world.source().refresh().expect("served");
    assert_eq!(world.library.calls(), 2);
    assert!(!served.stale);
    assert_eq!(served.unapplied, 0);
    assert_eq!(served.snapshot.playlists.len(), 2);
    assert_eq!(served.snapshot.instance, INSTANCE);
    assert_eq!(served.snapshot.as_of, NOW);
    assert!(world.file.exists());
}

#[test]
fn within_60_seconds_it_does_not_ask_again() {
    let world = World::new();
    let source = world.source();
    source.refresh().expect("first");
    world.pass(59);
    let cached = source.refresh().expect("cached");
    assert_eq!(world.library.calls(), 2);
    assert!(!cached.stale);
    world.pass(1);
    source.refresh().expect("again");
    assert_eq!(world.library.calls(), 4);
}

#[test]
fn music_silent_serves_the_old_one_as_stale() {
    let world = World::new();
    let source = world.source();
    let good = source.refresh().expect("good");
    world.pass(60);
    world.silence();
    let old = source.refresh().expect("old");
    assert!(old.stale);
    assert_eq!(old.snapshot.generation, good.snapshot.generation);
    assert!(source.latest().expect("latest").stale);
}

#[test]
fn music_silent_and_nothing_saved_is_an_error() {
    let world = World::new();
    world.silence();
    let source = world.source();
    let result = source.refresh();
    assert!(matches!(result, Err(SourceError::Library(_))), "{result:?}");
    assert!(source.latest().is_none());
}

#[test]
fn a_restart_uses_the_saved_file() {
    let world = World::new();
    let good = world.source().refresh().expect("good");
    world.silence();
    let restarted = world.source();
    assert!(restarted.latest().is_none());
    let old = restarted.refresh().expect("saved");
    assert!(old.stale);
    assert_eq!(old.snapshot.generation, good.snapshot.generation);
    assert!(restarted.latest().expect("latest").stale);
}

#[test]
fn drive_gone_is_an_error_even_with_a_saved_one() {
    let world = World::new();
    let source = world.source();
    source.refresh().expect("good");
    world.remove_drive();
    world.pass(60);
    let result = source.refresh();
    assert!(matches!(result, Err(SourceError::Drive(_))), "{result:?}");
    world.silence();
    let result = source.refresh();
    assert!(matches!(result, Err(SourceError::Drive(_))), "{result:?}");
    let result = world.source().refresh();
    assert!(matches!(result, Err(SourceError::Drive(_))), "{result:?}");
}

#[test]
fn broken_library_is_an_error_even_with_a_saved_one() {
    let world = World::new();
    let source = world.source();
    source.refresh().expect("good");
    let saved = fs::read(&world.file).expect("saved");
    world.lose_locations();
    world.pass(60);
    let result = source.refresh();
    assert!(
        matches!(result, Err(SourceError::LooksBroken(_))),
        "{result:?}"
    );
    assert_eq!(fs::read(&world.file).expect("saved"), saved);
}

#[test]
fn a_missing_playlist_is_an_error_not_an_empty_one() {
    let world = World::new();
    let source = world.source();
    let good = source.refresh().expect("good");
    world.library.set(vec![playlist(TWO, Vec::new())]);
    world.pass(60);
    let old = source.refresh().expect("old");
    assert!(old.stale);
    assert_eq!(old.snapshot.playlists, good.snapshot.playlists);
    // A saved file from before a playlist was configured does not hold it.
    let more = [ONE, TWO, "CCCCCCCCCCCCCCCC"];
    let wider = world.source_with(Box::new(world.library.clone()), &more);
    let result = wider.refresh();
    assert!(matches!(result, Err(SourceError::Library(_))), "{result:?}");
}

#[test]
fn an_error_is_not_cached() {
    let world = World::new();
    let source = world.source();
    source.refresh().expect("good");
    world.lose_locations();
    world.pass(60);
    source.refresh().expect_err("broken");
    let asked = world.library.calls();
    source.refresh().expect_err("still broken");
    assert_eq!(world.library.calls(), asked + 2);
}

#[test]
fn a_stale_answer_is_not_cached() {
    let world = World::new();
    let source = world.source();
    source.refresh().expect("good");
    world.pass(60);
    world.silence();
    assert!(source.refresh().expect("old").stale);
    world.library.heal();
    assert!(!source.refresh().expect("fresh").stale);
}

#[test]
fn latest_never_asks() {
    let world = World::new();
    let source = world.source();
    assert!(source.latest().is_none());
    assert_eq!(world.library.calls(), 0);

    // It also answers while a refresh waits for Music.
    let (entered, inside) = channel();
    let (release, gate) = channel();
    let held = Held {
        inner: world.library.clone(),
        entered,
        release: Mutex::new(gate),
    };
    let source = Arc::new(world.source_with(Box::new(held), &[ONE, TWO]));
    let refreshing = source.clone();
    let refresh = thread::spawn(move || refreshing.refresh().map(|served| served.stale));
    inside
        .recv_timeout(Duration::from_secs(10))
        .expect("asking");
    let (answer, answered) = channel();
    let asking = source.clone();
    thread::spawn(move || answer.send(asking.latest().is_none()));
    let at_once = answered.recv_timeout(Duration::from_secs(5));
    drop(release);
    assert_eq!(refresh.join().expect("thread"), Ok(false));
    assert_eq!(at_once, Ok(true));
}

#[test]
fn two_at_once_ask_once() {
    let world = World::new();
    let meeting = Meeting {
        inner: world.library.clone(),
        arrived: Mutex::new(0),
        both: Condvar::new(),
    };
    let source = world.source_with(Box::new(meeting), &[ONE, TWO]);
    thread::scope(|scope| {
        let first = scope.spawn(|| source.refresh().expect("first").stale);
        let second = scope.spawn(|| source.refresh().expect("second").stale);
        assert!(!first.join().expect("first"));
        assert!(!second.join().expect("second"));
    });
    assert_eq!(world.library.calls(), 2);
}
