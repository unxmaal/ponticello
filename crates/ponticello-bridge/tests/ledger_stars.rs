use std::path::PathBuf;

use ponticello_bridge::ledger::Ledger;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen};
use ponticello_proto::stars::Wish;
use tempfile::{tempdir, TempDir};

const INSTANCE: &str = "abcdef12";

fn wish(n: u32, before: u32, rating: u32) -> Wish {
    Wish {
        track: make_id(IdKind::Track, INSTANCE, &format!("{n:016X}")),
        before,
        rating,
    }
}

fn fresh() -> (TempDir, PathBuf, Ledger) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path, INSTANCE).unwrap();
    (dir, path, ledger)
}

#[test]
fn they_wait() {
    let (_dir, path, ledger) = fresh();
    let (first, second) = (wish(1, 0, 80), wish(2, 60, 0));
    ledger
        .keep_waiting(&[second.clone(), first.clone()])
        .unwrap();
    let both = vec![first, second];
    assert_eq!(ledger.waiting_stars().unwrap(), both);
    drop(ledger);
    let again = Ledger::open(&path, INSTANCE).unwrap();
    assert_eq!(again.waiting_stars().unwrap(), both);
}

#[test]
fn the_next_ones_replace_them() {
    let (_dir, _path, ledger) = fresh();
    ledger
        .keep_waiting(&[wish(1, 0, 80), wish(2, 60, 0)])
        .unwrap();
    let new = vec![wish(1, 0, 40), wish(3, 20, 100)];
    ledger.keep_waiting(&new).unwrap();
    assert_eq!(ledger.waiting_stars().unwrap(), new);
}

#[test]
fn none_replaces_them_too() {
    let (_dir, _path, ledger) = fresh();
    ledger
        .keep_waiting(&[wish(1, 0, 80), wish(2, 60, 0)])
        .unwrap();
    ledger.keep_waiting(&[]).unwrap();
    assert!(ledger.waiting_stars().unwrap().is_empty());
}

#[test]
fn the_log_keeps_all() {
    let (_dir, _path, ledger) = fresh();
    let (early, late) = (wish(2, 0, 80), wish(1, 60, 0));
    ledger.log_stars(std::slice::from_ref(&early), 100).unwrap();
    ledger.log_stars(std::slice::from_ref(&late), 200).unwrap();
    let both = vec![(100, early), (200, late)];
    assert_eq!(ledger.star_log().unwrap(), both);
    ledger.keep_waiting(&[wish(3, 0, 20)]).unwrap();
    ledger.keep_waiting(&[]).unwrap();
    assert_eq!(ledger.star_log().unwrap(), both);
}

#[test]
fn an_old_ledger_gets_the_tables() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let listen = Listen {
        id: format!("{:032x}", 1),
        track: wish(1, 0, 0).track,
        started: 1_000,
        ended: 1_200,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    };
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(
        "CREATE TABLE meta (instance TEXT NOT NULL);
         CREATE TABLE listens (id TEXT PRIMARY KEY, body TEXT NOT NULL, mark TEXT, step INTEGER);
         CREATE TABLE steps (n INTEGER PRIMARY KEY, body TEXT NOT NULL, open INTEGER NOT NULL);
         PRAGMA application_id = 1347374668;
         PRAGMA user_version = 1;",
    )
    .unwrap();
    old.execute("INSERT INTO meta (instance) VALUES (?1)", [INSTANCE])
        .unwrap();
    old.execute(
        "INSERT INTO listens (id, body) VALUES (?1, ?2)",
        (&listen.id, serde_json::to_string(&listen).unwrap()),
    )
    .unwrap();
    drop(old);

    let ledger = Ledger::open(&path, INSTANCE).unwrap();
    assert_eq!(ledger.pending().unwrap(), vec![listen]);
    let kept = vec![wish(1, 0, 80)];
    ledger.keep_waiting(&kept).unwrap();
    ledger.log_stars(&kept, 100).unwrap();
    assert_eq!(ledger.waiting_stars().unwrap(), kept);
    assert_eq!(ledger.star_log().unwrap(), vec![(100, kept[0].clone())]);
}

#[test]
fn a_repeated_track_is_refused() {
    let (_dir, _path, ledger) = fresh();
    let before = vec![wish(1, 0, 80), wish(2, 60, 0)];
    ledger.keep_waiting(&before).unwrap();
    let twice = [wish(3, 0, 20), wish(4, 0, 40), wish(4, 0, 60)];
    assert!(ledger.keep_waiting(&twice).is_err());
    assert_eq!(ledger.waiting_stars().unwrap(), before);
}

#[test]
fn listens_do_not_notice() {
    let (_dir, _path, ledger) = fresh();
    ledger.keep_waiting(&[wish(1, 0, 80)]).unwrap();
    ledger.log_stars(&[wish(2, 60, 0)], 100).unwrap();
    assert_eq!(ledger.tally().unwrap(), (0, 0));
}
