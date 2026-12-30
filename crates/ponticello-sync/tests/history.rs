use std::fs;
use std::path::{Path, PathBuf};

use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;
use ponticello_sync::model::SyncError;

fn listen(n: u32, started: i64) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: "tr-0123abcd-1111111111111111".into(),
        started,
        ended: started + 200,
        duration_ms: 200_000,
        left_at_ms: 15_000,
        end: End::Next,
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("history.db")
}

fn is_state_error(path: &Path) -> bool {
    matches!(History::open(path), Err(SyncError::State(_)))
}

#[test]
fn what_is_added_is_unsent() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = History::open(&file(dir.path())).unwrap();
    history.add(&listen(1, 100)).unwrap();
    assert_eq!(history.unsent(10).unwrap(), vec![listen(1, 100)]);
}

#[test]
fn the_same_id_twice_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = History::open(&file(dir.path())).unwrap();
    history.add(&listen(1, 100)).unwrap();
    history.add(&listen(1, 500)).unwrap();
    assert_eq!(history.all().unwrap(), vec![listen(1, 100)]);
}

#[test]
fn oldest_first_and_limited() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = History::open(&file(dir.path())).unwrap();
    history.add(&listen(1, 300)).unwrap();
    history.add(&listen(2, 100)).unwrap();
    history.add(&listen(3, 200)).unwrap();
    assert_eq!(
        history.unsent(2).unwrap(),
        vec![listen(2, 100), listen(3, 200)]
    );
}

#[test]
fn sent_ones_stay_in_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = History::open(&file(dir.path())).unwrap();
    history.add(&listen(1, 100)).unwrap();
    history.add(&listen(2, 200)).unwrap();
    history.mark_sent(&[listen(1, 100).id]).unwrap();
    assert_eq!(history.unsent(10).unwrap(), vec![listen(2, 200)]);
    assert_eq!(history.all().unwrap(), vec![listen(1, 100), listen(2, 200)]);
}

#[test]
fn it_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = History::open(&file(dir.path())).unwrap();
    history.add(&listen(1, 100)).unwrap();
    history.add(&listen(2, 200)).unwrap();
    history.mark_sent(&[listen(1, 100).id]).unwrap();
    drop(history);
    let history = History::open(&file(dir.path())).unwrap();
    assert_eq!(history.unsent(10).unwrap(), vec![listen(2, 200)]);
    assert_eq!(history.all().unwrap(), vec![listen(1, 100), listen(2, 200)]);
}

#[test]
fn rubbish_is_refused_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path());
    fs::write(&path, vec![b'x'; 4096]).unwrap();
    assert!(is_state_error(&path));
    assert_eq!(fs::read(&path).unwrap(), vec![b'x'; 4096]);
}

#[test]
fn a_newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path());
    History::open(&path).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version = 99")
        .unwrap();
    let before = fs::read(&path).unwrap();
    assert!(is_state_error(&path));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn reading_while_another_adds() {
    let dir = tempfile::tempdir().unwrap();
    let first = History::open(&file(dir.path())).unwrap();
    let mut second = History::open(&file(dir.path())).unwrap();
    second.add(&listen(1, 100)).unwrap();
    assert_eq!(first.all().unwrap(), vec![listen(1, 100)]);
    assert_eq!(second.all().unwrap(), vec![listen(1, 100)]);
}
