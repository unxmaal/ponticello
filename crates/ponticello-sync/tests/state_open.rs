use std::fs;
use std::path::{Path, PathBuf};

use ponticello_sync::model::SyncError;
use ponticello_sync::state::State;
use rusqlite::Connection;

const INSTANCE: &str = "0123abcd";

fn made(dir: &Path) -> PathBuf {
    let path = dir.join("state.db");
    State::open(&path, INSTANCE).unwrap();
    path
}

fn sql(path: &Path, batch: &str) {
    Connection::open(path)
        .unwrap()
        .execute_batch(batch)
        .unwrap();
}

fn is_state_error(path: &Path) -> bool {
    matches!(State::open(path, INSTANCE), Err(SyncError::State(_)))
}

#[test]
fn a_new_file_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let state = State::open(&dir.path().join("state.db"), INSTANCE).unwrap();
    assert!(state.tracks().unwrap().is_empty());
    assert!(state.playlists().unwrap().is_empty());
    assert!(state.intents().unwrap().is_empty());
}

#[test]
fn it_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = made(dir.path());
    let state = State::open(&path, INSTANCE).unwrap();
    assert!(state.tracks().unwrap().is_empty());
}

#[test]
fn another_instance_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = made(dir.path());
    assert!(matches!(
        State::open(&path, "ffffffff"),
        Err(SyncError::WrongSource)
    ));
}

#[test]
fn rubbish_is_refused_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    fs::write(&path, vec![b'x'; 4096]).unwrap();
    assert!(is_state_error(&path));
    assert_eq!(fs::read(&path).unwrap(), vec![b'x'; 4096]);
}

#[test]
fn a_newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = made(dir.path());
    sql(&path, "PRAGMA user_version = 99");
    let before = fs::read(&path).unwrap();
    assert!(is_state_error(&path));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_missing_table_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = made(dir.path());
    sql(&path, "DROP TABLE tracks");
    let before = fs::read(&path).unwrap();
    assert!(is_state_error(&path));
    assert_eq!(fs::read(&path).unwrap(), before);
    let count: i64 = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'tracks'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}
