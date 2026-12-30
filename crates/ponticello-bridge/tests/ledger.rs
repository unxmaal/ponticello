use std::os::unix::fs::PermissionsExt;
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

fn step(listens: &[&Listen]) -> Step {
    Step {
        pid: PID.to_string(),
        kind: Outcome::Play,
        listens: listens.iter().map(|l| l.id.clone()).collect(),
        count_before: 4,
        date_before: Some(500),
        count_after: 4 + listens.len() as u32,
        date_after: listens.iter().map(|l| l.ended).max().expect("a listen"),
    }
}

fn open(path: &Path) -> Ledger {
    Ledger::open(path, INSTANCE).expect("a ledger")
}

fn fresh() -> (TempDir, Ledger) {
    let dir = tempdir().expect("a folder");
    let ledger = open(&dir.path().join("ledger.db"));
    (dir, ledger)
}

#[test]
fn what_is_stored_is_pending() {
    let (_dir, ledger) = fresh();
    let (a, b) = (listen(1), listen(2));
    let receipt = ledger.add(&[a.clone(), b.clone()]).expect("added");
    assert_eq!(receipt.stored, vec![a.id.clone(), b.id.clone()]);
    assert!(receipt.refused.is_empty());
    assert_eq!(ledger.pending().expect("pending"), vec![a, b]);
}

#[test]
fn a_repeat_is_stored_once() {
    let (_dir, ledger) = fresh();
    let a = listen(1);
    ledger.add(std::slice::from_ref(&a)).expect("added");
    let receipt = ledger.add(std::slice::from_ref(&a)).expect("added again");
    assert_eq!(receipt.stored, vec![a.id.clone()]);
    assert!(receipt.refused.is_empty());
    assert_eq!(ledger.pending().expect("pending"), vec![a]);
}

#[test]
fn a_repeat_after_done_stays_done() {
    let (_dir, ledger) = fresh();
    let a = listen(1);
    ledger.add(std::slice::from_ref(&a)).expect("added");
    ledger
        .mark(std::slice::from_ref(&a.id), Mark::Done)
        .expect("marked");
    let receipt = ledger.add(std::slice::from_ref(&a)).expect("added again");
    assert_eq!(receipt.stored, vec![a.id.clone()]);
    assert!(ledger.pending().expect("pending").is_empty());
    assert_eq!(ledger.mark_of(&a.id).expect("mark"), Some(Mark::Done));
}

#[test]
fn another_instance_is_refused() {
    let (_dir, ledger) = fresh();
    let good = listen(1);
    let mut other = listen(2);
    other.track = make_id(IdKind::Track, "ffffffff", PID);
    let receipt = ledger.add(&[other.clone(), good.clone()]).expect("added");
    assert_eq!(receipt.refused, vec![other.id]);
    assert_eq!(receipt.stored, vec![good.id.clone()]);
    assert_eq!(ledger.pending().expect("pending"), vec![good]);
    assert_eq!(ledger.tally().expect("tally"), (1, 0));
}

#[test]
fn a_bad_listen_id_is_refused() {
    let (_dir, ledger) = fresh();
    let mut bad = listen(1);
    bad.id = "x".to_string();
    let receipt = ledger.add(&[bad]).expect("added");
    assert_eq!(receipt.refused, vec!["x".to_string()]);
    assert!(receipt.stored.is_empty());
    assert!(ledger.pending().expect("pending").is_empty());
}

#[test]
fn a_begun_step_hides_its_listens() {
    let (_dir, ledger) = fresh();
    let (a, b) = (listen(1), listen(2));
    ledger.add(&[a.clone(), b.clone()]).expect("added");
    let wanted = step(&[&a, &b]);
    let n = ledger.begin(&wanted).expect("begun");
    assert_eq!(ledger.steps().expect("steps"), vec![(n, wanted)]);
    assert!(ledger.pending().expect("pending").is_empty());
}

#[test]
fn finish_marks_them() {
    let (_dir, ledger) = fresh();
    let a = listen(1);
    ledger.add(std::slice::from_ref(&a)).expect("added");
    let n = ledger.begin(&step(&[&a])).expect("begun");
    ledger.finish(n, Mark::Done).expect("finished");
    assert!(ledger.pending().expect("pending").is_empty());
    assert!(ledger.steps().expect("steps").is_empty());
    assert_eq!(ledger.mark_of(&a.id).expect("mark"), Some(Mark::Done));
}

#[test]
fn abandon_brings_them_back() {
    let (_dir, ledger) = fresh();
    let a = listen(1);
    ledger.add(std::slice::from_ref(&a)).expect("added");
    let n = ledger.begin(&step(&[&a])).expect("begun");
    ledger.abandon(n).expect("abandoned");
    assert!(ledger.steps().expect("steps").is_empty());
    assert_eq!(ledger.pending().expect("pending"), vec![a]);
}

#[test]
fn a_step_survives_a_restart() {
    let (dir, ledger) = fresh();
    let a = listen(1);
    ledger.add(std::slice::from_ref(&a)).expect("added");
    let wanted = step(&[&a]);
    let n = ledger.begin(&wanted).expect("begun");
    drop(ledger);
    let ledger = open(&dir.path().join("ledger.db"));
    assert_eq!(ledger.steps().expect("steps"), vec![(n, wanted)]);
    assert!(ledger.pending().expect("pending").is_empty());
}

#[test]
fn a_mark_can_be_read() {
    let (_dir, ledger) = fresh();
    let marks = [Mark::Done, Mark::Nothing, Mark::Gone, Mark::Doubt];
    for (n, mark) in (1..).zip(marks) {
        let a = listen(n);
        ledger.add(std::slice::from_ref(&a)).expect("added");
        ledger
            .mark(std::slice::from_ref(&a.id), mark)
            .expect("marked");
        assert_eq!(ledger.mark_of(&a.id).expect("mark"), Some(mark));
    }
    let unmarked = listen(5);
    ledger.add(std::slice::from_ref(&unmarked)).expect("added");
    assert_eq!(ledger.mark_of(&unmarked.id).expect("mark"), None);
}

#[test]
fn tally_counts() {
    let (_dir, ledger) = fresh();
    let all = [listen(1), listen(2), listen(3), listen(4)];
    ledger.add(&all).expect("added");
    ledger.begin(&step(&[&all[1]])).expect("begun");
    ledger
        .mark(std::slice::from_ref(&all[2].id), Mark::Done)
        .expect("marked");
    ledger
        .mark(std::slice::from_ref(&all[3].id), Mark::Doubt)
        .expect("marked");
    assert_eq!(ledger.tally().expect("tally"), (2, 1));
}

#[test]
fn the_file_is_private() {
    let (dir, _ledger) = fresh();
    let meta = std::fs::metadata(dir.path().join("ledger.db")).expect("the file");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
}

#[test]
fn rubbish_is_refused_and_kept() {
    let dir = tempdir().expect("a folder");
    let path = dir.path().join("ledger.db");
    let rubbish = b"this is not a ledger\n".repeat(300);
    std::fs::write(&path, &rubbish).expect("written");
    assert!(Ledger::open(&path, INSTANCE).is_err());
    assert_eq!(std::fs::read(&path).expect("read"), rubbish);
}
