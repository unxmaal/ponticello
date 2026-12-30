use std::path::Path;

use ponticello_bridge::changes::Step;
use ponticello_bridge::ledger::{Ledger, Mark};
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen, Outcome};
use tempfile::{tempdir, TempDir};

const INSTANCE: &str = "abcdef12";
const PID: &str = "1111111111111111";

fn listen(n: u32) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: make_id(IdKind::Track, INSTANCE, PID),
        started: 1_000 + i64::from(n) * 300,
        ended: 1_200 + i64::from(n) * 300,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    }
}

fn step(listens: &[&Listen], kind: Outcome) -> Step {
    Step {
        pid: PID.to_string(),
        kind,
        listens: listens.iter().map(|l| l.id.clone()).collect(),
        count_before: 4,
        date_before: Some(500),
        count_after: 4 + listens.len() as u32,
        date_after: listens.iter().map(|l| l.ended).max().unwrap_or(0),
    }
}

fn fresh() -> (TempDir, std::path::PathBuf, Ledger) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path, INSTANCE).unwrap();
    (dir, path, ledger)
}

type View = (Vec<Listen>, Vec<(i64, Step)>, Vec<Option<Mark>>);

fn view(ledger: &Ledger, ids: &[String]) -> View {
    let marks = ids.iter().map(|id| ledger.mark_of(id).unwrap()).collect();
    (ledger.pending().unwrap(), ledger.steps().unwrap(), marks)
}

#[test]
fn a_repeat_is_stored_and_the_first_copy_wins() {
    let (_dir, _path, ledger) = fresh();
    let first = listen(1);
    ledger.add(std::slice::from_ref(&first)).unwrap();
    let mut again = listen(1);
    again.duration_ms = 1;
    let receipt = ledger.add(std::slice::from_ref(&again)).unwrap();
    assert_eq!(receipt.stored, vec![first.id.clone()]);
    assert!(receipt.refused.is_empty());
    assert_eq!(ledger.pending().unwrap(), vec![first]);
}

#[test]
fn begin_refuses_an_empty_list() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let ids = vec![listen(1).id];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[], Outcome::Play)).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn begin_refuses_a_repeated_listen() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1), listen(2)]).unwrap();
    let (a, b) = (listen(1), listen(2));
    let ids = vec![a.id.clone(), b.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[&a, &a], Outcome::Play)).is_err());
    assert!(ledger.begin(&step(&[&a, &b, &a], Outcome::Play)).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn begin_refuses_an_unknown_listen() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let (a, ghost) = (listen(1), listen(9));
    let ids = vec![a.id.clone(), ghost.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[&a, &ghost], Outcome::Play)).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn begin_refuses_a_marked_listen() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1), listen(2)]).unwrap();
    let (a, b) = (listen(1), listen(2));
    ledger
        .mark(std::slice::from_ref(&b.id), Mark::Done)
        .unwrap();
    let ids = vec![a.id.clone(), b.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[&a, &b], Outcome::Play)).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn begin_refuses_a_listen_that_is_in_an_open_step() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let a = listen(1);
    ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    let ids = vec![a.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[&a], Outcome::Skip)).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn begin_refuses_a_second_open_step_for_the_same_track_and_kind() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1), listen(2)]).unwrap();
    let (a, b) = (listen(1), listen(2));
    ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    let ids = vec![a.id.clone(), b.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.begin(&step(&[&b], Outcome::Play)).is_err());
    assert_eq!(view(&ledger, &ids), before);
    // A different kind for the same track is a different count, so it is allowed.
    assert!(ledger.begin(&step(&[&b], Outcome::Skip)).is_ok());
}

#[test]
fn finish_and_abandon_refuse_a_step_that_is_not_open() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let a = listen(1);
    let n = ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    ledger.finish(n, Mark::Done).unwrap();
    let ids = vec![a.id.clone()];
    let before = view(&ledger, &ids);
    assert!(ledger.finish(n, Mark::Doubt).is_err());
    assert!(ledger.abandon(n).is_err());
    assert!(ledger.abandon(99).is_err());
    assert!(ledger.finish(99, Mark::Done).is_err());
    assert_eq!(view(&ledger, &ids), before);
}

#[test]
fn mark_is_all_or_nothing() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1), listen(2)]).unwrap();
    let (a, c) = (listen(1), listen(2));
    ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    let ids = [a.id.clone(), c.id.clone(), "nope".to_string()];
    let before = view(&ledger, &ids[..2]);
    // c is pending and would be marked first, a is in an open step and refuses.
    assert!(ledger
        .mark(&[c.id.clone(), a.id.clone()], Mark::Done)
        .is_err());
    assert!(ledger.mark(&["nope".to_string()], Mark::Done).is_err());
    assert_eq!(view(&ledger, &ids[..2]), before);
    assert_eq!(ledger.mark_of(&c.id).unwrap(), None);
}

#[test]
fn mark_refuses_a_different_mark_and_accepts_the_same_one() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let a = listen(1);
    ledger
        .mark(std::slice::from_ref(&a.id), Mark::Gone)
        .unwrap();
    ledger
        .mark(std::slice::from_ref(&a.id), Mark::Gone)
        .unwrap();
    assert!(ledger
        .mark(std::slice::from_ref(&a.id), Mark::Done)
        .is_err());
    assert_eq!(ledger.mark_of(&a.id).unwrap(), Some(Mark::Gone));
}

#[test]
fn mark_refuses_a_listen_that_is_in_an_open_step() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let a = listen(1);
    ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    assert!(ledger
        .mark(std::slice::from_ref(&a.id), Mark::Done)
        .is_err());
    assert_eq!(ledger.mark_of(&a.id).unwrap(), None);
}

#[test]
fn a_step_whose_track_is_gone_is_finished_as_gone() {
    let (_dir, _path, ledger) = fresh();
    ledger.add(&[listen(1)]).unwrap();
    let a = listen(1);
    let n = ledger.begin(&step(&[&a], Outcome::Play)).unwrap();
    ledger.finish(n, Mark::Gone).unwrap();
    assert!(ledger.steps().unwrap().is_empty());
    assert_eq!(ledger.mark_of(&a.id).unwrap(), Some(Mark::Gone));
    assert!(ledger.pending().unwrap().is_empty());
}

#[test]
fn another_instances_ledger_is_refused_and_keeps_its_bytes() {
    let (_dir, path, ledger) = fresh();
    drop(ledger);
    let before = std::fs::read(&path).unwrap();
    assert!(Ledger::open(&path, "ffffffff").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn an_empty_file_is_refused_and_keeps_its_bytes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("empty");
    std::fs::write(&path, b"").unwrap();
    assert!(Ledger::open(&path, INSTANCE).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"");
}

#[test]
fn a_foreign_sqlite_file_is_refused_and_keeps_its_bytes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("foreign");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE x (y)").unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    assert!(Ledger::open(&path, INSTANCE).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

fn write_cut(path: &Path, whole: &[u8], len: usize) {
    std::fs::write(path, &whole[..len]).unwrap();
}

#[test]
fn a_ledger_cut_short_is_refused_and_keeps_its_bytes() {
    let (dir, path, ledger) = fresh();
    ledger.add(&[listen(1), listen(2)]).unwrap();
    drop(ledger);
    let whole = std::fs::read(&path).unwrap();
    let cut = dir.path().join("cut");
    for len in [50, 100, 4096, whole.len() - 100] {
        write_cut(&cut, &whole, len);
        assert!(Ledger::open(&cut, INSTANCE).is_err(), "{len}");
        assert_eq!(std::fs::read(&cut).unwrap(), &whole[..len]);
    }
}

#[test]
fn creating_a_ledger_leaves_no_other_file_in_the_folder() {
    let (dir, _path, ledger) = fresh();
    drop(ledger);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("ledger.db")]);
}
