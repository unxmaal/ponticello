use std::path::{Path, PathBuf};

use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;

const NOW: i64 = 1_798_000_100;

fn listen(n: u32) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: "tr-0123abcd-1111111111111111".into(),
        started: 5,
        ended: 7,
        duration_ms: 200_000,
        left_at_ms: 15_000,
        end: End::Next,
    }
}

fn dated(n: u32, started: i64, ended: i64) -> Listen {
    Listen {
        started,
        ended,
        ..listen(n)
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("history.db")
}

fn open(dir: &Path) -> History {
    History::open(&file(dir)).unwrap()
}

#[test]
fn an_undated_listen_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    assert_eq!(history.undated().unwrap(), 1);
    assert_eq!(history.unsent(10).unwrap(), vec![]);
    assert_eq!(history.all().unwrap(), vec![]);
}

#[test]
fn it_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    drop(history);
    assert_eq!(open(dir.path()).undated().unwrap(), 1);
}

#[test]
fn this_boot_gets_the_exact_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    assert_eq!(history.date("a", 100_000, NOW).unwrap(), 1);
    assert_eq!(
        history.all().unwrap(),
        vec![dated(1, 1_798_000_040, 1_798_000_060)]
    );
    assert_eq!(history.unsent(10).unwrap(), history.all().unwrap());
    assert_eq!(history.undated().unwrap(), 0);
}

#[test]
fn an_earlier_boot_gets_the_start_of_this_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    history.date("b", 100_000, NOW).unwrap();
    assert_eq!(
        history.all().unwrap(),
        vec![dated(1, 1_798_000_000, 1_798_000_000)]
    );
}

#[test]
fn earlier_boots_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(3), "a", 90_000, 95_000)
        .unwrap();
    history
        .add_undated(&listen(1), "a", 50_000, 55_000)
        .unwrap();
    history
        .add_undated(&listen(2), "b", 10_000, 15_000)
        .unwrap();
    history.date("c", 100_000, NOW).unwrap();
    let ids: Vec<String> = history
        .unsent(10)
        .unwrap()
        .into_iter()
        .map(|listen| listen.id)
        .collect();
    assert_eq!(ids, vec![listen(3).id, listen(1).id, listen(2).id]);
}

#[test]
fn the_same_id_twice_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    history
        .add_undated(&listen(1), "a", 70_000, 80_000)
        .unwrap();
    assert_eq!(history.undated().unwrap(), 1);
    history.add(&dated(2, 100, 200)).unwrap();
    history
        .add_undated(&listen(2), "a", 40_000, 60_000)
        .unwrap();
    assert_eq!(history.undated().unwrap(), 1);
    history.date("a", 100_000, NOW).unwrap();
    assert_eq!(
        history.all().unwrap(),
        vec![dated(2, 100, 200), dated(1, 1_798_000_040, 1_798_000_060)]
    );
}

#[test]
fn a_time_after_now_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 160_000)
        .unwrap();
    history.date("a", 100_000, NOW).unwrap();
    assert_eq!(history.all().unwrap(), vec![dated(1, 1_798_000_040, NOW)]);
}

#[test]
fn dating_twice_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    history.date("a", 100_000, NOW).unwrap();
    let before = history.all().unwrap();
    assert_eq!(history.date("b", 200_000, NOW + 500).unwrap(), 0);
    assert_eq!(history.all().unwrap(), before);
}

#[test]
fn what_was_sent_stays_sent() {
    let dir = tempfile::tempdir().unwrap();
    let mut history = open(dir.path());
    history
        .add_undated(&listen(1), "a", 40_000, 60_000)
        .unwrap();
    history.add(&dated(1, 100, 200)).unwrap();
    history.mark_sent(&[listen(1).id]).unwrap();
    history
        .add_undated(&listen(2), "a", 40_000, 60_000)
        .unwrap();
    history.date("a", 100_000, NOW).unwrap();
    assert_eq!(
        history.unsent(10).unwrap(),
        vec![dated(2, 1_798_000_040, 1_798_000_060)]
    );
}
