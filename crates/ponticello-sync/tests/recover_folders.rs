use std::fs;
use std::path::PathBuf;

use ponticello_sync::files::fingerprint;
use ponticello_sync::model::TrackInfo;
use ponticello_sync::recover::recover;
use ponticello_sync::state::{Intent, State};
use tempfile::TempDir;

const OLD: &str = "Music/A/X/01 one ~aaaaaaaa.mp3";
const NEW: &str = "Music/B/Y/01 one ~aaaaaaaa.mp3";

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

    /// The intent to put `bytes` at `rel`.
    fn commit(&self, rel: &str, bytes: &[u8], replaces: Option<&str>) -> Intent {
        let file = self.dir.path().join("print");
        fs::write(&file, bytes).unwrap();
        let (size, hash) = fingerprint(&file).unwrap();
        let track = TrackInfo {
            id: "one".to_owned(),
            rev: "1".to_owned(),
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
            replaces: replaces.map(str::to_owned),
        }
    }

    /// A record of the old song, and the intent that replaces it, with the new file in place.
    fn replacing(&mut self) {
        let old = self.commit(OLD, b"old", None);
        let n = self.state.begin(&old).unwrap();
        self.state.finish(n).unwrap();
        self.put(NEW, b"new song");
        let new = self.commit(NEW, b"new song", Some(OLD));
        self.state.begin(&new).unwrap();
    }

    fn removing(&mut self) {
        let old = self.commit(OLD, b"old", None);
        let n = self.state.begin(&old).unwrap();
        self.state.finish(n).unwrap();
        let remove = Intent::Remove {
            id: "one".to_owned(),
            rel_path: OLD.to_owned(),
        };
        self.state.begin(&remove).unwrap();
    }

    fn recover(&mut self) {
        recover(&self.root, &mut self.state).unwrap();
        assert!(self.state.intents().unwrap().is_empty());
    }
}

#[test]
fn a_removed_songs_folder_goes() {
    let mut card = Card::new();
    card.removing();
    fs::create_dir_all(card.path("Music/A/X")).unwrap();
    card.recover();
    assert!(!card.path("Music/A/X").exists());
    assert!(!card.path("Music/A").exists());
    assert!(card.path("Music").is_dir());
    assert!(card.state.tracks().unwrap().is_empty());
}

#[test]
fn a_replaced_songs_old_folder_goes() {
    let mut card = Card::new();
    card.put(OLD, b"old");
    card.replacing();
    card.recover();
    assert!(!card.path(OLD).exists());
    assert!(!card.path("Music/A").exists());
    assert_eq!(fs::read(card.path(NEW)).unwrap(), b"new song");
    assert_eq!(card.state.tracks().unwrap()["one"].rel_path, NEW);
}

#[test]
fn the_old_file_was_gone_already() {
    let mut card = Card::new();
    fs::create_dir_all(card.path("Music/A/X")).unwrap();
    card.replacing();
    card.recover();
    assert!(!card.path("Music/A").exists());
    assert_eq!(fs::read(card.path(NEW)).unwrap(), b"new song");
    assert_eq!(card.state.tracks().unwrap()["one"].rel_path, NEW);
}

#[test]
fn a_folder_with_something_in_it_stays() {
    let mut card = Card::new();
    card.put("Music/A/X/cover.jpg", b"mine");
    card.removing();
    card.recover();
    assert_eq!(fs::read(card.path("Music/A/X/cover.jpg")).unwrap(), b"mine");
}

#[test]
fn an_abandoned_removal_keeps_its_folder() {
    let mut card = Card::new();
    card.put(OLD, b"old");
    card.removing();
    card.recover();
    assert_eq!(fs::read(card.path(OLD)).unwrap(), b"old");
    assert_eq!(card.state.tracks().unwrap()["one"].rel_path, OLD);
}
