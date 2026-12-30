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
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;
const KEPT: &str = "AAAAAAAAAAAAAAAA";
const REMOVED: &str = "BBBBBBBBBBBBBBBB";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

#[derive(Default)]
struct Book {
    ratings: BTreeMap<String, u32>,
    sets: Vec<Vec<(String, u32, u32)>>,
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
        Ok(self.book().ratings.clone())
    }

    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        self.book().sets.push(wishes.to_vec());
        Ok(wishes.iter().map(|(pid, ..)| pid.clone()).collect())
    }
}

fn pid(n: u32) -> String {
    format!("{n:016X}")
}

fn id(n: u32) -> String {
    make_id(IdKind::Track, INSTANCE, &pid(n))
}

struct World {
    dir: TempDir,
    library: FakeLibrary,
    book: FakeBook,
}

impl World {
    // Song 1 is in the kept list, song 2 in the removed one, song 3 in both.
    fn new(ratings: &[(u32, u32)]) -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("Music");
        fs::create_dir(&root).expect("root");
        let song = root.join("one.mp3");
        fs::write(&song, b"1234567").expect("song");
        let track = |n: u32| RawTrack {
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
        };
        let library = FakeLibrary::new(vec![
            RawPlaylist {
                pid: KEPT.to_string(),
                name: "Kept".to_string(),
                tracks: vec![track(1), track(3)],
            },
            RawPlaylist {
                pid: REMOVED.to_string(),
                name: "Removed".to_string(),
                tracks: vec![track(2), track(3)],
            },
        ]);
        let book = FakeBook::default();
        book.book().ratings = ratings.iter().map(|&(n, r)| (pid(n), r)).collect();
        World { dir, library, book }
    }

    fn source(&self, playlists: &[&str]) -> Source {
        let root = RootConfig {
            path: self.dir.path().join("Music"),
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
        Source::new(
            Box::new(self.library.clone()),
            Arc::new(Roots::new(vec![root], Box::new(Fake))),
            &config,
            self.dir.path().join("snapshot.json"),
            Box::new(|| NOW),
        )
        .with_history(self.ledger(), None, Box::new(|| {}))
    }

    // Saved with both lists, then started again with one while Music is silent.
    fn restarted(&self, write: bool) -> Source {
        self.source(&[KEPT, REMOVED]).refresh().expect("saved");
        self.library.fail_with(LibraryError::Timeout);
        let source = self
            .source(&[KEPT])
            .with_stars(Box::new(self.book.clone()), write);
        let served = source.refresh().expect("old");
        assert!(served.stale);
        assert_eq!(served.snapshot.playlists.len(), 2);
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
fn a_removed_playlist_gives_no_stars() {
    let world = World::new(&[(1, 40), (2, 80)]);
    let stars = world.restarted(false).take_stars(&[]).expect("stars");
    assert_eq!(
        stars.given,
        [Given {
            track: id(1),
            rating: 40
        }]
    );
}

#[test]
fn a_removed_playlist_takes_no_stars() {
    let world = World::new(&[(2, 60)]);
    let wish = Star {
        track: id(2),
        rating: 80,
        mac: 60,
    };
    let stars = world.restarted(true).take_stars(&[wish]).expect("stars");
    assert!(world.book.book().sets.is_empty());
    assert_eq!((stars.written, stars.waiting), (0, 0));
    assert_eq!(world.waiting(), []);
}

#[test]
fn a_song_in_both_still_counts() {
    let world = World::new(&[(3, 100)]);
    let stars = world.restarted(false).take_stars(&[]).expect("stars");
    assert_eq!(
        stars.given,
        [Given {
            track: id(3),
            rating: 100
        }]
    );
}
