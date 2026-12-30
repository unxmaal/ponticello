use std::collections::BTreeMap;

use ponticello_proto::stars::{settle, Given, Star, Stars, Wish};

fn star(track: &str, rating: u32, mac: u32) -> Star {
    Star {
        track: track.to_string(),
        rating,
        mac,
    }
}

fn given(track: &str, rating: u32) -> Given {
    Given {
        track: track.to_string(),
        rating,
    }
}

fn wish(track: &str, before: u32, rating: u32) -> Wish {
    Wish {
        track: track.to_string(),
        before,
        rating,
    }
}

fn mac(tracks: &[(&str, u32)]) -> BTreeMap<String, u32> {
    tracks
        .iter()
        .map(|(track, rating)| (track.to_string(), *rating))
        .collect()
}

#[test]
fn a_new_star_on_the_mac_is_given() {
    let got = settle(&[], &mac(&[("t", 80)]));
    assert_eq!(got, (vec![given("t", 80)], vec![]));
}

#[test]
fn no_star_anywhere_says_nothing() {
    let got = settle(&[], &mac(&[("t", 0)]));
    assert_eq!(got, (vec![], vec![]));
}

#[test]
fn agreed_is_silent() {
    let got = settle(&[star("t", 80, 80)], &mac(&[("t", 80)]));
    assert_eq!(got, (vec![], vec![]));
}

#[test]
fn agreed_by_chance_is_told() {
    let got = settle(&[star("t", 80, 0)], &mac(&[("t", 80)]));
    assert_eq!(got, (vec![given("t", 80)], vec![]));
}

#[test]
fn the_mac_changed() {
    let got = settle(&[star("t", 60, 60)], &mac(&[("t", 100)]));
    assert_eq!(got, (vec![given("t", 100)], vec![]));
}

#[test]
fn the_mac_cleared_it() {
    let got = settle(&[star("t", 60, 60)], &mac(&[("t", 0)]));
    assert_eq!(got, (vec![given("t", 0)], vec![]));
}

#[test]
fn the_player_changed() {
    let got = settle(&[star("t", 100, 60)], &mac(&[("t", 60)]));
    assert_eq!(got, (vec![], vec![wish("t", 60, 100)]));
}

#[test]
fn the_player_cleared_it() {
    let got = settle(&[star("t", 0, 60)], &mac(&[("t", 60)]));
    assert_eq!(got, (vec![], vec![wish("t", 60, 0)]));
}

#[test]
fn both_changed_the_mac_wins() {
    let got = settle(&[star("t", 20, 60)], &mac(&[("t", 100)]));
    assert_eq!(got, (vec![given("t", 100)], vec![]));
}

#[test]
fn over_100_is_no_entry() {
    let got = settle(&[star("t", 101, 60)], &mac(&[("t", 60)]));
    assert_eq!(got, (vec![given("t", 60)], vec![]));
}

#[test]
fn a_strange_track_is_left_out() {
    let got = settle(&[star("strange", 80, 0)], &mac(&[]));
    assert_eq!(got, (vec![], vec![]));
}

#[test]
fn the_first_of_two_counts() {
    let got = settle(&[star("t", 100, 60), star("t", 20, 60)], &mac(&[("t", 60)]));
    assert_eq!(got, (vec![], vec![wish("t", 60, 100)]));
}

#[test]
fn in_order_of_track() {
    let player = [
        star("f", 100, 60),
        star("e", 100, 60),
        star("d", 100, 60),
        star("c", 60, 60),
        star("b", 60, 60),
        star("a", 60, 60),
    ];
    let library = mac(&[
        ("a", 80),
        ("b", 80),
        ("c", 80),
        ("d", 60),
        ("e", 60),
        ("f", 60),
    ]);
    let got = settle(&player, &library);
    assert_eq!(
        got,
        (
            vec![given("a", 80), given("b", 80), given("c", 80)],
            vec![wish("d", 60, 100), wish("e", 60, 100), wish("f", 60, 100)],
        )
    );
}

#[test]
fn json_names() {
    let read: Star = serde_json::from_str(r#"{"track":"t","rating":80,"mac":60}"#).unwrap();
    assert_eq!(read, star("t", 80, 60));
    let reply = Stars {
        given: vec![given("t", 80)],
        written: 1,
        waiting: 2,
    };
    assert_eq!(
        serde_json::to_string(&reply).unwrap(),
        r#"{"given":[{"track":"t","rating":80}],"written":1,"waiting":2}"#
    );
}
