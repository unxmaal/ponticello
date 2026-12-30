use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::source::Source;
use ponticello_bridge::stars::StarBook;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::stars::{Given, Star, Wish};
use ponticello_testkit::fake_library::FakeLibrary;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;
const LIST: &str = "AAAAAAAAAAAAAAAA";
const OUTSIDE: u32 = 0xFFFF;

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

#[derive(Default)]
struct Book {
    ratings: BTreeMap<String, u32>,
    reads: usize,
    sets: Vec<Vec<(String, u32, u32)>>,
    fail_read: bool,
    fail_set: bool,
    // None: every wish is done.
    done: Option<Vec<String>>,
    // The ledger to look into during `set`, and what its log held then.
    ledger: Option<PathBuf>,
    logged: Vec<(i64, Wish)>,
}

#[derive(Clone, Default)]
struct FakeBook(Arc<Mutex<Book>>);

impl FakeBook {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.lock().expect("book")
    }
}

impl StarBook for FakeBook {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError> {
        let mut book = self.book();
        book.reads += 1;
        if book.fail_read {
            return Err(LibraryError::Timeout);
        }
        Ok(book.ratings.clone())
    }

    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        let mut book = self.book();
        book.sets.push(wishes.to_vec());
        if let Some(path) = &book.ledger {
            let ledger = Ledger::open(path, INSTANCE).expect("ledger");
            book.logged = ledger.star_log().expect("log");
        }
        if book.fail_set {
            return Err(LibraryError::Timeout);
        }
        Ok(book
            .done
            .clone()
            .unwrap_or_else(|| wishes.iter().map(|(pid, ..)| pid.clone()).collect()))
    }
}

fn pid(n: u32) -> String {
    format!("{n:016X}")
}

fn id(n: u32) -> String {
    make_id(IdKind::Track, INSTANCE, &pid(n))
}

fn star(n: u32, rating: u32, mac: u32) -> Star {
    Star {
        track: id(n),
        rating,
        mac,
    }
}

fn given(n: u32, rating: u32) -> Given {
    Given {
        track: id(n),
        rating,
    }
}

fn wish(n: u32, before: u32, rating: u32) -> Wish {
    Wish {
        track: id(n),
        before,
        rating,
    }
}

struct World {
    dir: TempDir,
    library: FakeLibrary,
    book: FakeBook,
}

impl World {
    // A playlist of the songs 1 to `songs`, and Music.app's stars.
    fn new(songs: u32, ratings: &[(u32, u32)]) -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("Music");
        fs::create_dir(&root).expect("root");
        let song = root.join("one.mp3");
        fs::write(&song, b"1234567").expect("song");
        let tracks = (1..=songs)
            .map(|n| RawTrack {
                pid: pid(n),
                name: format!("Song {n}"),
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
            })
            .collect();
        let library = FakeLibrary::new(vec![RawPlaylist {
            pid: LIST.to_string(),
            name: "List".to_string(),
            tracks,
        }]);
        let book = FakeBook::default();
        book.book().ratings = ratings.iter().map(|&(n, r)| (pid(n), r)).collect();
        World { dir, library, book }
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
            write_history: false,
            write_stars: false,
            photo_albums: Vec::new(),
            roots: vec![root.clone()],
        };
        Source::new(
            Box::new(self.library.clone()),
            Arc::new(Roots::new(vec![root], Box::new(Fake))),
            &config,
            self.dir.path().join("snapshot.json"),
            Box::new(|| NOW),
        )
        .with_history(self.ledger(), None, Box::new(|| {}))
    }

    fn with(&self, write: bool) -> Source {
        self.plain().with_stars(Box::new(self.book.clone()), write)
    }

    fn served(&self, write: bool) -> Source {
        let source = self.with(write);
        source.refresh().expect("served");
        source
    }

    fn ledger(&self) -> Ledger {
        Ledger::open(&self.dir.path().join("ledger.db"), INSTANCE).expect("ledger")
    }

    fn waiting(&self) -> Vec<Wish> {
        self.ledger().waiting_stars().expect("waiting")
    }
}

#[test]
fn stars_of_served_tracks_are_given() {
    let world = World::new(1, &[(1, 80), (OUTSIDE, 60)]);
    let stars = world.served(false).take_stars(&[]).expect("stars");
    assert_eq!(stars.given, [given(1, 80)]);
    assert_eq!((stars.written, stars.waiting), (0, 0));
}

#[test]
fn a_wish_waits_when_writing_is_off() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.served(false);
    let stars = source.take_stars(&[star(1, 80, 60)]).expect("stars");
    assert_eq!((stars.written, stars.waiting), (0, 1));
    assert!(stars.given.is_empty());
    assert!(world.book.book().sets.is_empty());
    assert_eq!(world.waiting(), [wish(1, 60, 80)]);
}

#[test]
fn a_wish_taken_back_is_forgotten() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.served(false);
    source.take_stars(&[star(1, 80, 60)]).expect("wished");
    let stars = source.take_stars(&[star(1, 60, 60)]).expect("taken back");
    assert_eq!(stars.waiting, 0);
    assert_eq!(world.waiting(), []);
}

#[test]
fn a_wish_is_written() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.served(true);
    let stars = source.take_stars(&[star(1, 80, 60)]).expect("stars");
    assert_eq!(world.book.book().sets, [vec![(pid(1), 60, 80)]]);
    assert_eq!(stars.given, [given(1, 80)]);
    assert_eq!((stars.written, stars.waiting), (1, 0));
    assert_eq!(world.waiting(), []);
}

#[test]
fn it_is_logged_before_it_is_written() {
    let world = World::new(2, &[(1, 60), (2, 40)]);
    let source = world.served(true);
    {
        let mut book = world.book.book();
        book.fail_set = true;
        book.ledger = Some(world.dir.path().join("ledger.db"));
    }
    let stars = source.take_stars(&[star(1, 80, 60)]).expect("stars");
    let entry = (NOW, wish(1, 60, 80));
    assert_eq!(world.book.book().logged, std::slice::from_ref(&entry));
    assert_eq!(world.ledger().star_log().expect("log"), [entry]);
    assert_eq!((stars.written, stars.waiting), (0, 1));
    assert_eq!(stars.given, [given(2, 40)]);
    assert_eq!(world.waiting(), [wish(1, 60, 80)]);
}

#[test]
fn one_that_was_not_done_waits() {
    let world = World::new(3, &[(1, 60), (2, 60), (3, 40)]);
    let source = world.served(true);
    world.book.book().done = Some(vec![pid(1)]);
    let stars = source
        .take_stars(&[star(1, 80, 60), star(2, 100, 60)])
        .expect("stars");
    assert_eq!((stars.written, stars.waiting), (1, 1));
    assert_eq!(stars.given, [given(1, 80), given(3, 40)]);
    assert_eq!(world.waiting(), [wish(2, 60, 100)]);
}

#[test]
fn at_most_100() {
    let ratings: Vec<(u32, u32)> = (1..=150).map(|n| (n, 60)).collect();
    let player: Vec<Star> = (1..=150).map(|n| star(n, 80, 60)).collect();
    let world = World::new(150, &ratings);
    let source = world.served(true);
    let stars = source.take_stars(&player).expect("stars");
    let sizes: Vec<usize> = world.book.book().sets.iter().map(Vec::len).collect();
    assert_eq!(sizes, [100]);
    assert_eq!((stars.written, stars.waiting), (100, 50));
    let left: Vec<Wish> = (101..=150).map(|n| wish(n, 60, 80)).collect();
    assert_eq!(world.waiting(), left);
}

#[test]
fn writing_asks_music_again() {
    let again = |write: bool, fail: bool| {
        let world = World::new(1, &[(1, 60)]);
        let source = world.served(write);
        world.book.book().fail_set = fail;
        source.take_stars(&[star(1, 80, 60)]).expect("stars");
        source.refresh().expect("again");
        world.library.calls()
    };
    assert_eq!(again(true, false), 2, "written");
    assert_eq!(again(false, false), 1, "writing off");
    assert_eq!(again(true, true), 2, "it may have written before it failed");
}

#[test]
fn reading_fails() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.served(false);
    source.take_stars(&[star(1, 80, 60)]).expect("wished");
    world.book.book().fail_read = true;
    assert!(source.take_stars(&[]).is_err());
    assert_eq!(world.waiting(), [wish(1, 60, 80)]);
}

#[test]
fn no_playlists_yet() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.with(true);
    assert!(source.take_stars(&[star(1, 80, 60)]).is_err());
    assert_eq!(world.book.book().reads, 0);
    assert_eq!(world.library.calls(), 0);
}

#[test]
fn without_stars_it_is_an_error() {
    let world = World::new(1, &[(1, 60)]);
    let source = world.plain();
    source.refresh().expect("served");
    assert!(source.take_stars(&[]).is_err());
}
