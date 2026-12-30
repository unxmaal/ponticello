use std::collections::BTreeMap;

use ponticello_bridge::apply::apply;
use ponticello_bridge::changes::{Facts, Step};
use ponticello_bridge::ledger::{Ledger, Mark};
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen, Outcome};
use ponticello_testkit::fake_counts::FakeCounts;
use tempfile::{tempdir, TempDir};

const INSTANCE: &str = "abcdef12";
const A: &str = "1111111111111111";
const B: &str = "2222222222222222";
const C: &str = "3333333333333333";

fn listen(n: u32, pid: &str) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: make_id(IdKind::Track, INSTANCE, pid),
        started: 1_300,
        ended: 1_500,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    }
}

fn before() -> Facts {
    Facts {
        plays: 4,
        last_play: Some(500),
        skips: 1,
        last_skip: Some(100),
    }
}

fn after() -> Facts {
    Facts {
        plays: 5,
        last_play: Some(1_500),
        ..before()
    }
}

fn step(listen: &Listen, pid: &str) -> Step {
    Step {
        pid: pid.to_string(),
        kind: Outcome::Play,
        listens: vec![listen.id.clone()],
        count_before: 4,
        date_before: Some(500),
        count_after: 5,
        date_after: 1_500,
    }
}

fn fresh(listens: &[Listen]) -> (TempDir, Ledger) {
    let dir = tempdir().expect("a folder");
    let ledger = Ledger::open(&dir.path().join("ledger.db"), INSTANCE).expect("a ledger");
    ledger.add(listens).expect("added");
    (dir, ledger)
}

fn counts(pids: &[&str]) -> FakeCounts {
    let facts: BTreeMap<String, Facts> = pids.iter().map(|p| (p.to_string(), before())).collect();
    FakeCounts::new(facts)
}

fn run(ledger: &Ledger, music: &FakeCounts) -> Result<(), String> {
    apply(ledger, music, INSTANCE)
}

fn mark(ledger: &Ledger, listen: &Listen) -> Option<Mark> {
    ledger.mark_of(&listen.id).expect("mark")
}

fn pending(ledger: &Ledger) -> Vec<Listen> {
    ledger.pending().expect("pending")
}

#[test]
fn a_play_arrives() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    run(&ledger, &music).expect("applied");
    assert_eq!(music.facts_of(A), Some(after()));
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
}

#[test]
fn twice_writes_once() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(&[l]);
    let music = counts(&[A]);
    run(&ledger, &music).expect("applied");
    run(&ledger, &music).expect("applied again");
    assert_eq!(music.log(), vec![(A.to_string(), Outcome::Play, 5, 1_500)]);
}

#[test]
fn a_nothing_is_marked() {
    let l = Listen {
        left_at_ms: 1_000,
        end: End::Next,
        ..listen(1, A)
    };
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    run(&ledger, &music).expect("applied");
    assert_eq!(music.log(), vec![]);
    assert_eq!(pending(&ledger), vec![]);
    assert_eq!(mark(&ledger, &l), Some(Mark::Nothing));
}

#[test]
fn a_deleted_track_is_gone() {
    let (a, b, c) = (listen(1, A), listen(2, B), listen(3, C));
    let (_dir, ledger) = fresh(&[a.clone(), b.clone(), c.clone()]);
    let music = counts(&[A, B, C]);
    music.remove(B);
    run(&ledger, &music).expect("applied");
    assert_eq!(mark(&ledger, &b), Some(Mark::Gone));
    assert_eq!(mark(&ledger, &a), Some(Mark::Done));
    assert_eq!(mark(&ledger, &c), Some(Mark::Done));
    assert_eq!(music.facts_of(A), Some(after()));
    assert_eq!(music.facts_of(C), Some(after()));
}

#[test]
fn a_failure_keeps_it_pending() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    music.fail_set(A);
    assert!(run(&ledger, &music).is_err());
    assert_eq!(music.facts_of(A), Some(before()));
    assert_eq!(pending(&ledger), vec![l.clone()]);
    run(&ledger, &music).expect("applied");
    run(&ledger, &music).expect("applied again");
    assert_eq!(music.facts_of(A), Some(after()));
    assert_eq!(music.log().len(), 2);
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
}

#[test]
fn set_worked_but_the_answer_was_lost() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    music.lose_answer(A);
    assert!(run(&ledger, &music).is_err());
    run(&ledger, &music).expect("applied");
    assert_eq!(music.facts_of(A), Some(after()));
    assert_eq!(music.log().len(), 1);
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
}

#[test]
fn half_a_write_is_completed() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    music.half_set(A);
    assert!(run(&ledger, &music).is_err());
    assert_eq!(
        music.facts_of(A),
        Some(Facts {
            plays: 5,
            ..before()
        })
    );
    run(&ledger, &music).expect("applied");
    assert_eq!(music.facts_of(A), Some(after()));
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
}

#[test]
fn doubt_is_never_written_again() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    ledger.begin(&step(&l, A)).expect("begun");
    let other = Facts {
        plays: 9,
        last_play: Some(900),
        ..before()
    };
    let music = FakeCounts::new(BTreeMap::from([(A.to_string(), other.clone())]));
    run(&ledger, &music).expect("applied");
    run(&ledger, &music).expect("applied again");
    assert_eq!(mark(&ledger, &l), Some(Mark::Doubt));
    assert_eq!(music.log(), vec![]);
    assert_eq!(music.facts_of(A), Some(other));
}

#[test]
fn facts_failing_changes_nothing() {
    let nothing = Listen {
        left_at_ms: 1_000,
        end: End::Next,
        ..listen(2, B)
    };
    let all = [listen(1, A), nothing];
    let (_dir, ledger) = fresh(&all);
    let music = counts(&[A, B]);
    music.fail_facts();
    assert!(run(&ledger, &music).is_err());
    assert_eq!(pending(&ledger), all.to_vec());
    assert_eq!(music.log(), vec![]);
}

#[test]
fn an_empty_library_loses_nothing() {
    let all = [listen(1, A), listen(2, B)];
    let (_dir, ledger) = fresh(&all);
    let music = counts(&[]);
    assert!(run(&ledger, &music).is_err());
    assert_eq!(mark(&ledger, &all[0]), None);
    assert_eq!(mark(&ledger, &all[1]), None);
    assert_eq!(pending(&ledger), all.to_vec());
}

#[test]
fn a_step_of_a_deleted_track_is_gone() {
    let (a, b) = (listen(1, A), listen(2, B));
    let (_dir, ledger) = fresh(&[a.clone(), b.clone()]);
    ledger.begin(&step(&b, B)).expect("begun");
    let music = counts(&[A]);
    run(&ledger, &music).expect("applied");
    assert_eq!(mark(&ledger, &b), Some(Mark::Gone));
    assert_eq!(mark(&ledger, &a), Some(Mark::Done));
    assert_eq!(ledger.steps().expect("steps"), vec![]);
}

#[test]
fn one_bad_track_does_not_block() {
    let (a, b) = (listen(1, A), listen(2, B));
    let (_dir, ledger) = fresh(&[a.clone(), b.clone()]);
    let music = counts(&[A, B]);
    music.fail_set(A);
    assert!(run(&ledger, &music).is_err());
    assert_eq!(music.facts_of(B), Some(after()));
    assert_eq!(mark(&ledger, &b), Some(Mark::Done));
    assert_eq!(pending(&ledger), vec![a]);
}

#[test]
fn a_backlog_asks_twice() {
    let pids: Vec<String> = (0..30).map(|i| format!("{i:016X}")).collect();
    let listens: Vec<Listen> = (0..30).map(|i| listen(i, &pids[i as usize])).collect();
    let (_dir, ledger) = fresh(&listens);
    let music = counts(&pids.iter().map(String::as_str).collect::<Vec<_>>());
    run(&ledger, &music).expect("applied");
    assert_eq!(music.log().len(), 30);
    assert_eq!(music.facts_calls(), 2);
}
