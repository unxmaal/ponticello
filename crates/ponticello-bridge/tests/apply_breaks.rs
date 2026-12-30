use ponticello_bridge::apply::apply;
use ponticello_bridge::changes::{Facts, Step};
use ponticello_bridge::counts::Counts;
use ponticello_bridge::ledger::{Ledger, Mark};
use ponticello_bridge::library::LibraryError;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen, Outcome};
use ponticello_testkit::fake_counts::FakeCounts;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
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

fn half() -> Facts {
    Facts {
        plays: 5,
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

fn many(n: u32) -> (Vec<String>, Vec<Listen>) {
    let pids: Vec<String> = (0..n).map(|i| format!("{i:016X}")).collect();
    let listens = (0..n).zip(&pids).map(|(i, pid)| listen(i, pid)).collect();
    (pids, listens)
}

fn mark(ledger: &Ledger, listen: &Listen) -> Option<Mark> {
    ledger.mark_of(&listen.id).expect("mark")
}

fn pending(ledger: &Ledger) -> Vec<Listen> {
    ledger.pending().expect("pending")
}

fn open_steps(ledger: &Ledger) -> usize {
    ledger.steps().expect("steps").len()
}

// A Music.app that misbehaves once.
struct Odd {
    inner: FakeCounts,
    sets: AtomicUsize,
    reads: AtomicUsize,
    time_out_set: Option<usize>,
    fail_read: Option<usize>,
    arrives: Option<(PathBuf, Listen)>,
}

impl Odd {
    fn new(inner: FakeCounts) -> Odd {
        Odd {
            inner,
            sets: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            time_out_set: None,
            fail_read: None,
            arrives: None,
        }
    }

    fn sets(&self) -> usize {
        self.sets.load(Ordering::SeqCst)
    }
}

impl Counts for Odd {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError> {
        if let Some((path, listen)) = &self.arrives {
            let ledger = Ledger::open(path, INSTANCE).expect("a ledger");
            ledger.add(std::slice::from_ref(listen)).expect("added");
        }
        if Some(self.reads.fetch_add(1, Ordering::SeqCst) + 1) == self.fail_read {
            return Err(LibraryError::Timeout);
        }
        self.inner.facts(pids)
    }

    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError> {
        if Some(self.sets.fetch_add(1, Ordering::SeqCst) + 1) == self.time_out_set {
            return Err(LibraryError::Timeout);
        }
        self.inner.set(pid, kind, count, at)
    }
}

#[test]
fn a_timeout_stops_the_writing() {
    let (pids, listens) = many(10);
    let (_dir, ledger) = fresh(&listens);
    let mut music = Odd::new(counts(&pids.iter().map(String::as_str).collect::<Vec<_>>()));
    music.time_out_set = Some(1);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    assert_eq!(music.sets(), 1);
    assert_eq!(pending(&ledger).len(), 9);
    assert_eq!(open_steps(&ledger), 1);

    apply(&ledger, &music, INSTANCE).expect("applied");
    let mut written: Vec<String> = music.inner.log().into_iter().map(|set| set.0).collect();
    written.sort();
    assert_eq!(written, pids);
    assert!(pids
        .iter()
        .all(|p| music.inner.facts_of(p) == Some(after())));
    assert!(listens.iter().all(|l| mark(&ledger, l) == Some(Mark::Done)));

    // A half write that times out stops the other half writes and the new ones.
    let all = [listen(1, A), listen(2, B), listen(3, C)];
    let (_dir, ledger) = fresh(&all);
    ledger.begin(&step(&all[0], A)).expect("begun");
    ledger.begin(&step(&all[1], B)).expect("begun");
    let mut music = Odd::new(FakeCounts::new(BTreeMap::from([
        (A.to_string(), half()),
        (B.to_string(), half()),
        (C.to_string(), before()),
    ])));
    music.time_out_set = Some(1);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    assert_eq!(music.sets(), 1);
    assert_eq!(open_steps(&ledger), 2);
    assert_eq!(pending(&ledger), vec![all[2].clone()]);
}

// Ledger holds an open step; Music shows what the death left behind.
fn died(left: Facts, writes: usize) {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    ledger.begin(&step(&l, A)).expect("begun");
    let music = FakeCounts::new(BTreeMap::from([(A.to_string(), left)]));
    apply(&ledger, &music, INSTANCE).expect("applied");
    apply(&ledger, &music, INSTANCE).expect("applied again");
    assert_eq!(music.log().len(), writes);
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
    assert_eq!(music.facts_of(A), Some(after()));
}

#[test]
fn death_after_begin() {
    died(before(), 1);
}

#[test]
fn death_between_count_and_date() {
    died(half(), 1);
}

#[test]
fn death_after_set() {
    died(after(), 0);
}

#[test]
fn the_second_read_fails() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let mut music = Odd::new(counts(&[A]));
    music.fail_read = Some(2);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    assert_eq!(open_steps(&ledger), 1);
    apply(&ledger, &music, INSTANCE).expect("applied");
    assert_eq!(music.inner.log().len(), 1);
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
    assert_eq!(music.inner.facts_of(A), Some(after()));
}

#[test]
fn a_late_write_is_not_doubled() {
    let l = listen(1, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let mut music = Odd::new(counts(&[A]));
    music.time_out_set = Some(1);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    assert_eq!(open_steps(&ledger), 1);
    // The write that timed out is carried out now.
    music
        .inner
        .set(A, Outcome::Play, 5, 1_500)
        .expect("lands late");
    apply(&ledger, &music, INSTANCE).expect("applied");
    assert_eq!(music.inner.log().len(), 1);
    assert_eq!(music.inner.facts_of(A), Some(after()));
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
}

#[test]
fn a_listen_during_apply_waits() {
    let l = listen(1, A);
    let late = listen(2, B);
    let (dir, ledger) = fresh(std::slice::from_ref(&l));
    let mut music = Odd::new(counts(&[A, B]));
    music.arrives = Some((dir.path().join("ledger.db"), late.clone()));
    apply(&ledger, &music, INSTANCE).expect("applied");
    assert_eq!(mark(&ledger, &late), None);
    assert_eq!(pending(&ledger), vec![late]);
    assert_eq!(music.inner.facts_of(A), Some(after()));
    assert_eq!(music.inner.facts_of(B), Some(before()));
}

#[test]
fn half_twice_with_a_new_listen() {
    let l = listen(1, A);
    let new = listen(2, A);
    let (_dir, ledger) = fresh(std::slice::from_ref(&l));
    let music = counts(&[A]);
    music.half_set(A);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    ledger.add(std::slice::from_ref(&new)).expect("added");
    music.fail_set(A);
    assert!(apply(&ledger, &music, INSTANCE).is_err());
    assert_eq!(pending(&ledger), vec![new.clone()]);
    apply(&ledger, &music, INSTANCE).expect("applied");
    apply(&ledger, &music, INSTANCE).expect("applied again");
    assert_eq!(
        music.facts_of(A),
        Some(Facts {
            plays: 6,
            ..after()
        })
    );
    assert_eq!(mark(&ledger, &l), Some(Mark::Done));
    assert_eq!(mark(&ledger, &new), Some(Mark::Done));
}

#[test]
fn fifty_at_a_time() {
    let (pids, listens) = many(60);
    let (_dir, ledger) = fresh(&listens);
    let music = counts(&pids.iter().map(String::as_str).collect::<Vec<_>>());
    apply(&ledger, &music, INSTANCE).expect("applied");
    assert_eq!((music.log().len(), pending(&ledger).len()), (50, 10));
    apply(&ledger, &music, INSTANCE).expect("applied again");
    assert_eq!((music.log().len(), pending(&ledger).len()), (60, 0));
    assert!(pids.iter().all(|p| music.facts_of(p) == Some(after())));
}
