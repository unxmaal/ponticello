use std::fs;
use std::path::Path;

use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;
use ponticello_sync::intake::take_in;
use ponticello_sync::model::TrackInfo;
use ponticello_sync::state::{Intent, State};
use rusqlite::Connection;
use serde_json::json;
use tempfile::{tempdir, TempDir};

const INSTANCE: &str = "0123abcd";
const ONE: &str = "Music/Artist/Album/01 One ~aaaaaaaa.mp3";
const TWO: &str = "Music/Artist/Album/02 Two ~bbbbbbbb.mp3";
const FIRST: &str = "tr-0123abcd-0000000000000001";
const SECOND: &str = "tr-0123abcd-0000000000000002";

struct Rig {
    dir: TempDir,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            dir: tempdir().unwrap(),
        }
    }

    fn state(&self) -> State {
        State::open(&self.dir.path().join("state.db"), INSTANCE).unwrap()
    }

    // The listens that one line about `path` leaves in an empty history.
    fn heard(&self, state: &State, path: &str) -> Vec<Listen> {
        let other = tempdir().unwrap();
        let file = other.path().join("listens.jsonl");
        let line = json!({
            "id": id(), "path": path, "duration_ms": 200_000, "left_at_ms": 200_000,
            "end": "finished", "started": 1_700_000_000, "ended": 1_700_000_200,
        });
        fs::write(&file, format!("{line}\n")).unwrap();
        let mut history = History::open(&other.path().join("history.db")).unwrap();
        take_in(&file, state, &mut history).unwrap();
        history.all().unwrap()
    }
}

fn id() -> String {
    format!("{:032x}", 1)
}

fn listen(track: &str) -> Listen {
    Listen {
        id: id(),
        track: track.to_owned(),
        started: 1_700_000_000,
        ended: 1_700_000_200,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    }
}

fn commit(id: &str, rel_path: &str) -> Intent {
    Intent::Commit {
        track: TrackInfo {
            id: id.to_owned(),
            rev: "1-1".to_owned(),
            title: "Song".to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 200,
            size: 1,
            suffix: "mp3".to_owned(),
        },
        rel_path: rel_path.to_owned(),
        fingerprint: "f".to_owned(),
        replaces: None,
    }
}

fn remove(id: &str, rel_path: &str) -> Intent {
    Intent::Remove {
        id: id.to_owned(),
        rel_path: rel_path.to_owned(),
    }
}

fn sql(rig: &Rig, batch: &str) {
    let db = Connection::open(rig.dir.path().join("state.db")).unwrap();
    db.execute_batch(batch).unwrap();
}

// The row of a song cannot go, so the change fails after it has begun.
const STUCK: &str = "CREATE TRIGGER stuck BEFORE DELETE ON tracks
    BEGIN SELECT RAISE(ABORT, 'stuck'); END";

fn done(state: &mut State, intent: &Intent) {
    let n = state.begin(intent).unwrap();
    state.finish(n).unwrap();
}

#[test]
fn a_removed_song_keeps_its_listen() {
    let rig = Rig::new();
    let mut state = rig.state();
    done(&mut state, &commit(FIRST, ONE));
    done(&mut state, &remove(FIRST, ONE));
    // The card ignores case.
    assert_eq!(rig.heard(&state, &ONE.to_uppercase()), [listen(FIRST)]);
    let past: Vec<_> = state.past().unwrap().into_iter().collect();
    assert_eq!(past, [(ONE.to_owned(), FIRST.to_owned())]);
}

#[test]
fn so_does_a_forgotten_one() {
    let rig = Rig::new();
    let mut state = rig.state();
    done(&mut state, &commit(FIRST, ONE));
    state.forget(FIRST).unwrap();
    drop(state);
    let mut state = rig.state();
    assert_eq!(rig.heard(&state, ONE), [listen(FIRST)]);

    // What is not forgotten is not in the past either.
    done(&mut state, &commit(SECOND, TWO));
    sql(&rig, STUCK);
    assert!(state.forget(SECOND).is_err());
    let n = state.begin(&remove(SECOND, TWO)).unwrap();
    assert!(state.finish(n).is_err());
    let past: Vec<_> = state.past().unwrap().into_keys().collect();
    assert_eq!(past, [ONE]);
}

#[test]
fn so_does_a_moved_one() {
    let rig = Rig::new();
    let mut state = rig.state();
    done(&mut state, &commit(FIRST, ONE));
    done(&mut state, &commit(FIRST, TWO));
    assert_eq!(rig.heard(&state, ONE), [listen(FIRST)]);
    assert_eq!(rig.heard(&state, TWO), [listen(FIRST)]);

    // The last song that was at a path is the one remembered.
    done(&mut state, &commit(SECOND, ONE));
    state.forget(SECOND).unwrap();
    assert_eq!(rig.heard(&state, ONE), [listen(SECOND)]);
}

#[test]
fn the_song_there_now_wins() {
    let rig = Rig::new();
    let mut state = rig.state();
    done(&mut state, &commit(FIRST, ONE));
    done(&mut state, &remove(FIRST, ONE));
    assert_eq!(rig.heard(&state, ONE), [listen(FIRST)]);
    done(&mut state, &commit(SECOND, &ONE.to_uppercase()));
    assert_eq!(rig.heard(&state, ONE), [listen(SECOND)]);

    // A song that a cut sync left unfinished is there now too.
    done(&mut state, &commit(FIRST, TWO));
    state.forget(FIRST).unwrap();
    state.begin(&commit(SECOND, TWO)).unwrap();
    assert_eq!(rig.heard(&state, TWO), [listen(SECOND)]);
}

#[test]
fn an_older_state_file_opens() {
    let rig = Rig::new();
    let path = rig.dir.path().join("state.db");
    old_file(&path);

    let mut state = rig.state();
    let tracks: Vec<_> = state.tracks().unwrap().into_keys().collect();
    assert_eq!(tracks, [FIRST]);
    state.forget(FIRST).unwrap();
    assert_eq!(rig.heard(&state, ONE), [listen(FIRST)]);
    drop(state);
    let version: i64 = Connection::open(&path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
}

// The layout of the version before, as it wrote it.
fn old_file(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE meta(key PRIMARY KEY, value);
         CREATE TABLE tracks(id PRIMARY KEY, rel_path UNIQUE, rev, size, fingerprint,
             title, artist, seconds);
         CREATE TABLE playlists(id PRIMARY KEY, rel_path UNIQUE, hash);
         CREATE TABLE intents(n INTEGER PRIMARY KEY, body);
         INSERT INTO meta(key, value) VALUES ('instance', '{INSTANCE}');
         INSERT INTO tracks VALUES ('{FIRST}', '{ONE}', '1-1', 1, 'f', 'Song', 'Artist', 200);
         PRAGMA user_version = 1;"
    ))
    .unwrap();
}

#[test]
fn a_removal_that_is_abandoned_changes_nothing() {
    let rig = Rig::new();
    let mut state = rig.state();
    done(&mut state, &commit(FIRST, ONE));
    let before = state.tracks().unwrap();
    let n = state.begin(&remove(FIRST, ONE)).unwrap();
    state.abandon(n).unwrap();
    assert_eq!(state.tracks().unwrap(), before);
}
