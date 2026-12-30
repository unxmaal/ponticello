use ponticello_proto::listen::{outcome, End, Listen, Outcome};

const SONG: u64 = 200_000;

fn listen(end: End, duration_ms: u64, left_at_ms: u64) -> Listen {
    Listen {
        id: "0".repeat(32),
        track: "tr-00000000-0000000000000001".to_string(),
        started: 0,
        ended: 0,
        duration_ms,
        left_at_ms,
        end,
    }
}

#[test]
fn finished_is_a_play() {
    assert_eq!(outcome(&listen(End::Finished, SONG, SONG)), Outcome::Play);
    assert_eq!(outcome(&listen(End::Finished, SONG, 5_000)), Outcome::Play);
}

#[test]
fn next_in_the_first_two_seconds_is_nothing() {
    assert_eq!(outcome(&listen(End::Next, SONG, 1_999)), Outcome::Nothing);
}

#[test]
fn next_from_two_seconds_is_a_skip() {
    assert_eq!(outcome(&listen(End::Next, SONG, 2_000)), Outcome::Skip);
    assert_eq!(outcome(&listen(End::Next, SONG, 19_999)), Outcome::Skip);
}

#[test]
fn next_from_twenty_seconds_is_nothing() {
    assert_eq!(outcome(&listen(End::Next, SONG, 20_000)), Outcome::Nothing);
    assert_eq!(outcome(&listen(End::Next, SONG, 100_000)), Outcome::Nothing);
}

#[test]
fn the_last_ten_seconds_are_a_play() {
    assert_eq!(outcome(&listen(End::Next, SONG, 190_000)), Outcome::Play);
    assert_eq!(outcome(&listen(End::Other, SONG, 190_000)), Outcome::Play);
}

#[test]
fn just_before_the_last_ten_seconds_is_nothing() {
    assert_eq!(outcome(&listen(End::Next, SONG, 189_999)), Outcome::Nothing);
}

#[test]
fn something_else_is_never_a_skip() {
    assert_eq!(outcome(&listen(End::Other, SONG, 5_000)), Outcome::Nothing);
}

#[test]
fn a_short_song_prefers_the_play() {
    assert_eq!(outcome(&listen(End::Next, 15_000, 6_000)), Outcome::Play);
    assert_eq!(outcome(&listen(End::Next, 15_000, 1_000)), Outcome::Nothing);
}

#[test]
fn past_the_end_does_not_panic() {
    assert_eq!(outcome(&listen(End::Next, SONG, 300_000)), Outcome::Play);
}

#[test]
fn json_uses_the_contract_names() {
    let value = serde_json::to_value(listen(End::Next, SONG, 0)).unwrap();
    assert!(value.get("leftAtMs").is_some());
    assert!(value.get("durationMs").is_some());
    assert_eq!(value["end"], "next");
}
