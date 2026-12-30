use std::fs;
use std::path::PathBuf;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::exec::{remove_all, write_playlists};
use ponticello_sync::files::fingerprint;
use ponticello_sync::model::{HavePlaylist, Plan, PlaylistWrite, Removal, SyncError, TrackInfo};
use ponticello_sync::state::{Intent, State};
use tempfile::TempDir;

const A: &str = "Music/Ar/Al/01 one ~aaaaaaaa.mp3";
const B: &str = "Music/Br/Bl/02 two ~bbbbbbbb.mp3";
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

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    /// A song on the card with its record, as a download leaves them.
    fn song(&mut self, id: &str, rel: &str) {
        self.put(rel, format!("song {id};").as_bytes());
        let (size, hash) = fingerprint(&self.path(rel)).unwrap();
        let track = TrackInfo {
            id: id.to_owned(),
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
            rel_path: rel.to_owned(),
            fingerprint: hash,
            replaces: None,
        };
        let n = self.state.begin(&intent).unwrap();
        self.state.finish(n).unwrap();
    }

    fn list(&mut self, id: &str, rel: &str, text: &str) {
        self.put(rel, text.as_bytes());
        self.record(id, rel, text);
    }

    fn record(&mut self, id: &str, rel: &str, text: &str) {
        let have = HavePlaylist {
            rel_path: rel.to_owned(),
            hash: sha256_hex(text.as_bytes()),
        };
        self.state.put_playlist(id, &have).unwrap();
    }

    fn songs(&self) -> Vec<String> {
        self.state.tracks().unwrap().into_keys().collect()
    }

    fn hash(&self, id: &str) -> String {
        self.state.playlists().unwrap()[id].hash.clone()
    }

    fn write(&mut self, writes: &[(&str, &str, &str)]) -> Vec<String> {
        let mut plan = empty();
        plan.playlists = writes
            .iter()
            .map(|(id, rel, text)| PlaylistWrite {
                id: (*id).to_owned(),
                rel_path: (*rel).to_owned(),
                text: (*text).to_owned(),
                hash: sha256_hex(text.as_bytes()),
            })
            .collect();
        write_playlists(&self.root, &mut self.state, &plan).unwrap()
    }

    fn remove(&mut self, songs: &[(&str, &str)]) {
        let mut plan = empty();
        plan.removals = songs.iter().map(removal).collect();
        remove_all(&self.root, &mut self.state, &plan).unwrap();
        assert_eq!(self.state.intents().unwrap(), Vec::new());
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

fn removal(named: &(&str, &str)) -> Removal {
    Removal {
        id: named.0.to_owned(),
        rel_path: named.1.to_owned(),
    }
}

#[test]
fn a_playlist_is_written_and_recorded() {
    let mut card = Card::new();
    assert!(card.write(&[("p", P, "new\n")]).is_empty());
    assert_eq!(card.read(P), "new\n");
    assert_eq!(card.state.playlists().unwrap()["p"].rel_path, P);
    assert_eq!(card.hash("p"), sha256_hex(b"new\n"));

    // A file that is still what we recorded takes the next text.
    assert!(card.write(&[("p", P, "newer\n")]).is_empty());
    assert_eq!(card.read(P), "newer\n");
    assert_eq!(card.hash("p"), sha256_hex(b"newer\n"));

    // So does one that was deleted from the card.
    fs::remove_file(card.path(P)).unwrap();
    assert!(card.write(&[("p", P, "newer\n")]).is_empty());
    assert_eq!(card.read(P), "newer\n");
}

#[test]
fn an_edited_playlist_is_kept() {
    let mut card = Card::new();
    card.list("p", P, "old\n");
    card.put(P, b"mine\n");
    assert_eq!(card.write(&[("p", P, "new\n")]), [P]);
    assert_eq!(card.read(P), "mine\n");
    assert_eq!(card.hash("p"), sha256_hex(b"old\n"));
}

#[test]
fn a_stranger_playlist_is_kept() {
    let mut card = Card::new();
    card.put(P, b"not ours\n");
    let other = "Playlists/Other.m3u8";
    // Another playlist's record says nothing about this path.
    card.record("q", other, "not ours\n");
    assert_eq!(card.write(&[("p", P, "new\n")]), [P]);
    assert_eq!(card.read(P), "not ours\n");
    assert!(!card.state.playlists().unwrap().contains_key("p"));
}

#[test]
fn a_playlist_written_before_a_cut_is_recorded() {
    let mut card = Card::new();
    card.put(P, b"new\n");
    assert!(card.write(&[("p", P, "new\n")]).is_empty());
    assert_eq!(card.hash("p"), sha256_hex(b"new\n"));

    // The same when the record still has the text before it.
    card.record("p", P, "old\n");
    assert!(card.write(&[("p", P, "new\n")]).is_empty());
    assert_eq!(card.hash("p"), sha256_hex(b"new\n"));
}

#[test]
fn a_removed_track_is_gone() {
    let mut card = Card::new();
    card.song("a", A);
    card.song("b", B);
    card.remove(&[("a", A)]);
    assert!(!card.path(A).exists());
    assert!(card.path(B).exists());
    assert_eq!(card.songs(), ["b"]);
}

#[test]
fn an_edited_track_is_not_removed() {
    let mut card = Card::new();
    card.song("a", A);
    card.song("b", B);
    card.put(A, b"mine now");
    card.remove(&[("a", A), ("b", B)]);
    assert_eq!(card.read(A), "mine now");
    assert_eq!(card.songs(), ["a"]);

    // A removal that names another path than the record deletes nothing.
    card.put(B, b"song a;");
    card.remove(&[("a", B)]);
    assert!(card.path(B).exists());
    assert_eq!(card.songs(), ["a"]);
}

#[test]
fn empty_folders_go_but_not_others() {
    let mut card = Card::new();
    card.song("a", A);
    card.song("b", B);
    card.put("Music/Br/Bl/cover.jpg", b"mine");
    card.remove(&[("a", A), ("b", B)]);
    assert!(!card.path("Music/Ar").exists());
    assert!(!card.path(B).exists());
    assert!(card.path("Music/Br/Bl/cover.jpg").exists());

    card.song("a", A);
    fs::remove_file(card.path("Music/Br/Bl/cover.jpg")).unwrap();
    fs::remove_dir_all(card.path("Music/Br")).unwrap();
    card.remove(&[("a", A)]);
    assert!(card.path("Music").is_dir());
}

#[test]
fn a_file_already_gone_is_fine() {
    let mut card = Card::new();
    card.song("a", A);
    fs::remove_file(card.path(A)).unwrap();
    card.remove(&[("a", A)]);
    assert!(card.songs().is_empty());
}

#[test]
fn forget_drops_the_row() {
    let mut card = Card::new();
    card.song("a", A);
    card.song("b", B);
    let mut plan = empty();
    plan.forget = vec!["a".to_owned()];
    remove_all(&card.root, &mut card.state, &plan).unwrap();
    assert_eq!(card.songs(), ["b"]);
    // Forgetting deletes no file.
    assert!(card.path(A).exists());
}

#[test]
fn an_unwanted_playlist_goes() {
    let mut card = Card::new();
    let edited = "Playlists/Edited.m3u8";
    let gone = "Playlists/Gone.m3u8";
    card.list("p", P, "ours\n");
    card.list("q", edited, "ours\n");
    card.list("r", gone, "ours\n");
    card.put(edited, b"mine\n");
    fs::remove_file(card.path(gone)).unwrap();
    let mut plan = empty();
    plan.playlist_removals = [("p", P), ("q", edited), ("r", gone)]
        .iter()
        .map(removal)
        .collect();
    remove_all(&card.root, &mut card.state, &plan).unwrap();
    assert!(!card.path(P).exists());
    assert_eq!(card.read(edited), "mine\n");
    let rows: Vec<String> = card.state.playlists().unwrap().into_keys().collect();
    assert_eq!(rows, ["q"]);
}

#[test]
fn a_missing_root_is_not_made() {
    let mut card = Card::new();
    card.song("a", A);
    card.list("p", P, "ours\n");
    card.root = card.root.join("gone");
    let mut plan = empty();
    plan.playlists = vec![PlaylistWrite {
        id: "p".to_owned(),
        rel_path: P.to_owned(),
        text: "new\n".to_owned(),
        hash: sha256_hex(b"new\n"),
    }];
    plan.removals = vec![removal(&("a", A))];
    plan.forget = vec!["a".to_owned()];
    plan.playlist_removals = vec![removal(&("p", P))];
    let written = write_playlists(&card.root, &mut card.state, &plan);
    assert!(matches!(written, Err(SyncError::Storage(_))), "{written:?}");
    let removed = remove_all(&card.root, &mut card.state, &plan);
    assert!(matches!(removed, Err(SyncError::Storage(_))), "{removed:?}");
    assert!(!card.root.exists());
    assert_eq!(card.songs(), ["a"]);
    assert_eq!(card.state.playlists().unwrap().len(), 1);
}
