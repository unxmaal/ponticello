use ponticello_bridge::changes::{changes, step, verdict, Change, Facts, Step, Verdict};
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen, Outcome};

const INSTANCE: &str = "0123abcd";
const PID: &str = "1111111111111111";

fn id(n: u32) -> String {
    format!("{n:032x}")
}

fn listen(n: u32, ended: i64, end: End, left_at_ms: u64) -> Listen {
    Listen {
        id: id(n),
        track: make_id(IdKind::Track, INSTANCE, PID),
        started: ended - 1,
        ended,
        duration_ms: 200_000,
        left_at_ms,
        end,
    }
}

fn play(n: u32, ended: i64) -> Listen {
    listen(n, ended, End::Finished, 200_000)
}

fn skip(n: u32, ended: i64) -> Listen {
    listen(n, ended, End::Next, 15_000)
}

fn change(kind: Outcome, add: u32, at: i64, listens: &[u32]) -> Change {
    Change {
        pid: PID.into(),
        kind,
        add,
        at,
        listens: listens.iter().copied().map(id).collect(),
    }
}

fn facts(plays: u32, last_play: Option<i64>, skips: u32, last_skip: Option<i64>) -> Facts {
    Facts {
        plays,
        last_play,
        skips,
        last_skip,
    }
}

// Five plays, the last at 50, and two more at 300.
fn planned() -> Step {
    step(
        &change(Outcome::Play, 2, 300, &[1, 2]),
        &facts(5, Some(50), 0, None),
    )
}

fn judged(plays: u32, last_play: i64) -> Verdict {
    verdict(&planned(), &facts(plays, Some(last_play), 0, None))
}

#[test]
fn plays_of_one_track_are_one_change() {
    let (found, nothing) = changes(&[play(1, 100), play(2, 300)], INSTANCE);
    assert_eq!(found, vec![change(Outcome::Play, 2, 300, &[1, 2])]);
    assert!(nothing.is_empty());
    let (found, _) = changes(&[play(2, 300), play(1, 100)], INSTANCE);
    assert_eq!(found, vec![change(Outcome::Play, 2, 300, &[2, 1])]);
}

#[test]
fn plays_and_skips_are_apart() {
    let (found, _) = changes(&[skip(1, 100), play(2, 300)], INSTANCE);
    assert_eq!(
        found,
        vec![
            change(Outcome::Skip, 1, 100, &[1]),
            change(Outcome::Play, 1, 300, &[2]),
        ]
    );
}

#[test]
fn nothing_is_listed_apart() {
    let short = listen(2, 200, End::Other, 1_000);
    let (found, nothing) = changes(&[play(1, 100), short], INSTANCE);
    assert_eq!(found, vec![change(Outcome::Play, 1, 100, &[1])]);
    assert_eq!(nothing, vec![id(2)]);
}

#[test]
fn step_adds_and_dates() {
    assert_eq!(
        planned(),
        Step {
            pid: PID.into(),
            kind: Outcome::Play,
            listens: vec![id(1), id(2)],
            count_before: 5,
            date_before: Some(50),
            count_after: 7,
            date_after: 300,
        }
    );
}

#[test]
fn a_date_never_goes_back() {
    let found = step(
        &change(Outcome::Play, 1, 300, &[1]),
        &facts(5, Some(900), 0, None),
    );
    assert_eq!(found.date_after, 900);
}

#[test]
fn never_played_has_no_date_before() {
    let found = step(
        &change(Outcome::Play, 1, 300, &[1]),
        &facts(0, None, 3, Some(40)),
    );
    assert_eq!(found.date_before, None);
    assert_eq!(found.date_after, 300);
}

#[test]
fn skips_use_the_skip_fields() {
    let found = step(
        &change(Outcome::Skip, 1, 300, &[1]),
        &facts(5, Some(900), 3, Some(40)),
    );
    assert_eq!(found.count_before, 3);
    assert_eq!(found.date_before, Some(40));
    assert_eq!(found.count_after, 4);
    assert_eq!(found.date_after, 300);
    let after = facts(5, Some(900), 4, Some(300));
    assert_eq!(verdict(&found, &after), Verdict::Done);
}

#[test]
fn done() {
    assert_eq!(judged(7, 300), Verdict::Done);
}

#[test]
fn not_done() {
    assert_eq!(judged(5, 50), Verdict::NotDone);
}

#[test]
fn half_done() {
    assert_eq!(judged(7, 50), Verdict::HalfDone);
}

#[test]
fn a_play_on_the_mac_meanwhile_is_doubt() {
    assert_eq!(judged(7, 400), Verdict::Doubt);
}

#[test]
fn a_count_beyond_is_doubt() {
    assert_eq!(judged(8, 300), Verdict::Doubt);
}

#[test]
fn a_full_counter_does_not_overflow() {
    let found = step(
        &change(Outcome::Play, 2, 300, &[1, 2]),
        &facts(u32::MAX, Some(50), 0, None),
    );
    assert_eq!(found.count_after, u32::MAX);
}
