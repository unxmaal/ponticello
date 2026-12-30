use std::fs;
use std::path::PathBuf;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::exec::{remove_all, write_playlists};
use ponticello_sync::files::fingerprint;
use ponticello_sync::model::{HavePlaylist, Plan, PlaylistWrite, Removal, TrackInfo};
use ponticello_sync::recover::recover;
use ponticello_sync::state::{Intent, State};
use tempfile::TempDir;

const A: &str = "Music/Ar/Al/01 one ~aaaaaaaa.mp3";
const P: &str = "Playlists/Road.m3u8";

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

    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }

    fn record(&mut self, text: &str) {
        let have = HavePlaylist {
            rel_path: P.to_owned(),
            hash: sha256_hex(text.as_bytes()),
        };
        self.state.put_playlist("p", &have).unwrap();
    }

    fn hash(&self) -> String {
        self.state.playlists().unwrap()["p"].hash.clone()
    }

    fn write(&mut self, text: &str) -> Vec<String> {
        let mut plan = empty();
        plan.playlists = vec![PlaylistWrite {
            id: "p".to_owned(),
            rel_path: P.to_owned(),
            text: text.to_owned(),
            hash: sha256_hex(text.as_bytes()),
        }];
        write_playlists(&self.root, &mut self.state, &plan).unwrap()
    }

    /// A cut during the write of "new" over "old": `on_card` is what was left.
    fn cut(on_card: &str) -> Card {
        let mut card = Card::new();
        card.record("old\n");
        card.put(P, on_card.as_bytes());
        card.state
            .begin(&Intent::WritePlaylist {
                id: "p".to_owned(),
                rel_path: P.to_owned(),
                hash: sha256_hex(b"new\n"),
            })
            .unwrap();
        recover(&card.root, &mut card.state).unwrap();
        card
    }
}

fn empty() -> Plan {
    Plan {
        downloads: Vec::new(),
        removals: Vec::new(),
        forget: Vec::new(),
        kept_changed: Vec::new(),
        playlists: Vec::new(),
        playlist_removals: Vec::new(),
    }
}

#[test]
fn a_written_playlist_is_recorded_after_a_cut() {
    let mut card = Card::cut("new\n");
    assert_eq!(card.hash(), sha256_hex(b"new\n"));
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.write("newer\n"), Vec::<String>::new());
    assert_eq!(card.read(P), "newer\n");
}

#[test]
fn an_unwritten_one_is_abandoned() {
    let card = Card::cut("old\n");
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.read(P), "old\n");
    assert_eq!(card.hash(), sha256_hex(b"old\n"));
}

#[test]
fn an_edited_one_is_abandoned() {
    let card = Card::cut("mine\n");
    assert_eq!(card.state.intents().unwrap(), Vec::new());
    assert_eq!(card.read(P), "mine\n");
    assert_eq!(card.hash(), sha256_hex(b"old\n"));
}

#[test]
fn writing_leaves_no_intent() {
    let mut card = Card::new();
    assert_eq!(card.write("new\n"), Vec::<String>::new());
    assert_eq!(card.read(P), "new\n");
    assert_eq!(card.state.intents().unwrap(), Vec::new());
}

#[test]
fn what_is_kept_is_named() {
    let mut card = Card::new();
    card.put(A, b"song");
    let (size, hash) = fingerprint(&card.root.join(A)).unwrap();
    let track = TrackInfo {
        id: "a".to_owned(),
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
    let intent = Intent::Commit {
        track,
        rel_path: A.to_owned(),
        fingerprint: hash,
        replaces: None,
    };
    let n = card.state.begin(&intent).unwrap();
    card.state.finish(n).unwrap();
    card.put(A, b"mine now");
    card.record("ours\n");
    card.put(P, b"mine\n");
    let mut plan = empty();
    plan.removals = vec![Removal {
        id: "a".to_owned(),
        rel_path: A.to_owned(),
    }];
    plan.playlist_removals = vec![Removal {
        id: "p".to_owned(),
        rel_path: P.to_owned(),
    }];
    let kept = remove_all(&card.root, &mut card.state, &plan).unwrap();
    assert_eq!(kept, [A, P]);
}
