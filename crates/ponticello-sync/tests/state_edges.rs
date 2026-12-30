use std::path::Path;

use ponticello_sync::model::{HavePlaylist, SyncError, TrackInfo};
use ponticello_sync::state::{Intent, State};
use rusqlite::Connection;

const INSTANCE: &str = "0123abcd";

fn open(dir: &Path) -> State {
    State::open(&dir.join("state.db"), INSTANCE).unwrap()
}

fn raw(dir: &Path) -> Connection {
    Connection::open(dir.join("state.db")).unwrap()
}

fn info(id: &str) -> TrackInfo {
    TrackInfo {
        id: id.into(),
        rev: "10-20".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: "Album Artist".into(),
        track: 3,
        disc: 2,
        seconds: 215,
        size: 4096,
        suffix: "mp3".into(),
    }
}

fn commit(id: &str, rel_path: &str) -> Intent {
    Intent::Commit {
        track: info(id),
        rel_path: rel_path.into(),
        fingerprint: "f00d".into(),
        replaces: None,
    }
}

fn intent_rows(dir: &Path) -> i64 {
    raw(dir)
        .query_row("SELECT count(*) FROM intents", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn intent_body_not_json_is_state_error_and_stays() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let db = raw(dir.path());
    db.execute("INSERT INTO intents(body) VALUES ('not json')", [])
        .unwrap();
    let n = db.last_insert_rowid();
    drop(db);

    assert!(matches!(state.intents(), Err(SyncError::State(_))));
    assert!(matches!(state.finish(n), Err(SyncError::State(_))));
    assert_eq!(intent_rows(dir.path()), 1);
    assert!(state.tracks().unwrap().is_empty());
}

#[test]
fn intent_of_unknown_kind_is_state_error_and_stays() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let db = raw(dir.path());
    db.execute(
        "INSERT INTO intents(body) VALUES ('{\"Vanish\":{\"id\":\"tr-1\"}}')",
        [],
    )
    .unwrap();
    let n = db.last_insert_rowid();
    drop(db);

    assert!(matches!(state.intents(), Err(SyncError::State(_))));
    assert!(matches!(state.finish(n), Err(SyncError::State(_))));
    assert_eq!(intent_rows(dir.path()), 1);
    assert!(state.tracks().unwrap().is_empty());
}

#[test]
fn finish_is_all_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let first = state.begin(&commit("tr-a", "Music/a.mp3")).unwrap();
    state.finish(first).unwrap();

    let second = state.begin(&commit("tr-b", "Music/b.mp3")).unwrap();
    raw(dir.path())
        .execute_batch(
            "CREATE TRIGGER no_delete BEFORE DELETE ON intents
             BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
        )
        .unwrap();

    assert!(state.finish(second).is_err());
    let tracks = state.tracks().unwrap();
    assert_eq!(tracks.keys().collect::<Vec<_>>(), ["tr-a"]);
    assert_eq!(tracks["tr-a"].rel_path, "Music/a.mp3");
    assert_eq!(intent_rows(dir.path()), 1);
}

#[test]
fn commit_with_another_ids_rel_path_is_error_and_leaves_that_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let first = state.begin(&commit("tr-a", "Music/same.mp3")).unwrap();
    state.finish(first).unwrap();
    let before = state.tracks().unwrap();

    let second = state.begin(&commit("tr-b", "Music/same.mp3")).unwrap();
    assert!(state.finish(second).is_err());

    assert_eq!(state.tracks().unwrap(), before);
    assert_eq!(state.tracks().unwrap()["tr-a"].rel_path, "Music/same.mp3");
}

#[test]
fn put_playlist_with_another_ids_rel_path_is_error_and_leaves_that_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let kept = HavePlaylist {
        rel_path: "Playlists/a.m3u8".into(),
        hash: "h1".into(),
    };
    state.put_playlist("pl-a", &kept).unwrap();

    let clash = HavePlaylist {
        rel_path: "Playlists/a.m3u8".into(),
        hash: "h2".into(),
    };
    assert!(state.put_playlist("pl-b", &clash).is_err());

    let playlists = state.playlists().unwrap();
    assert_eq!(playlists.keys().collect::<Vec<_>>(), ["pl-a"]);
    assert_eq!(playlists["pl-a"], kept);
}

#[test]
fn abandon_of_unknown_intent_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let n = state.begin(&commit("tr-a", "Music/a.mp3")).unwrap();
    let before = state.intents().unwrap();

    state.abandon(n + 1000).unwrap();

    assert_eq!(state.intents().unwrap(), before);
    assert_eq!(intent_rows(dir.path()), 1);
    assert!(state.tracks().unwrap().is_empty());
}
