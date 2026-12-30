use ponticello_rules::eval::members;
use ponticello_rules::facts::TrackFacts;
use ponticello_rules::rule::{parse_lists, RuleError, SmartList};
use std::collections::{BTreeMap, BTreeSet};

const NOW: i64 = 1_798_318_800;
const DAY: i64 = 86_400;

fn track(id: &str) -> TrackFacts {
    TrackFacts {
        id: id.to_string(),
        title: String::new(),
        artist: String::new(),
        album: String::new(),
        album_artist: String::new(),
        genre: String::new(),
        kind: String::new(),
        year: 0,
        seconds: 200,
        size: 1,
        rating: 0,
        plays: 0,
        skips: 0,
        last_play: None,
        last_skip: None,
        added: None,
        favorite: false,
        checked: true,
    }
}

fn rated(id: &str, rating: u32) -> TrackFacts {
    TrackFacts {
        rating,
        ..track(id)
    }
}

fn favorite(id: &str) -> TrackFacts {
    TrackFacts {
        favorite: true,
        ..track(id)
    }
}

fn lists(json: &str) -> Vec<SmartList> {
    parse_lists(json).expect("parses")
}

fn list(id: &str, rule: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{id}","rule":{rule}}}"#)
}

fn within(id: &str, not: bool) -> String {
    format!(r#"{{"inPlaylist":{{"id":"{id}","not":{not}}}}}"#)
}

const FAVORITE: &str = r#"{"flag":{"field":"favorite","value":true}}"#;
const RATED_80: &str = r#"{"number":{"field":"rating","op":"is","value":80}}"#;

fn plain(id: &str, members: &[&str]) -> BTreeMap<String, BTreeSet<String>> {
    let set = members.iter().map(|m| m.to_string()).collect();
    BTreeMap::from([(id.to_string(), set)])
}

fn run(
    id: &str,
    json: &[String],
    fixed: &BTreeMap<String, BTreeSet<String>>,
    tracks: &[TrackFacts],
) -> Result<Vec<String>, RuleError> {
    let all = lists(&format!("[{}]", json.join(",")));
    members(id, &all, fixed, tracks, NOW)
}

fn ids(want: &[&str]) -> Result<Vec<String>, RuleError> {
    Ok(want.iter().map(|w| w.to_string()).collect())
}

fn two_rules(group: &str) -> Vec<String> {
    let rule = format!(r#"{{"{group}":[{FAVORITE},{RATED_80}]}}"#);
    vec![list("a", &rule)]
}

#[test]
fn all_needs_every_rule() {
    let both = TrackFacts {
        rating: 80,
        ..favorite("1")
    };
    let tracks = [both, favorite("2"), rated("3", 80)];
    let got = run("a", &two_rules("all"), &BTreeMap::new(), &tracks);
    assert_eq!(got, ids(&["1"]));
}

#[test]
fn any_needs_one() {
    let tracks = [favorite("1"), rated("2", 80), track("3")];
    let got = run("a", &two_rules("any"), &BTreeMap::new(), &tracks);
    assert_eq!(got, ids(&["1", "2"]));
}

#[test]
fn a_rotation() {
    let json = r#"[{"id":"rot","name":"Rotation","onlyChecked":false,"rule":{"all":[{"number":{"field":"rating","op":"is","value":80}},{"inTheLast":{"field":"lastSkipped","count":3,"unit":"months","not":true}},{"inTheLast":{"field":"lastPlayed","count":1,"unit":"months","not":true}}]}}]"#;
    let played = |id: &str, days: i64| TrackFacts {
        last_play: Some(NOW - days * DAY),
        ..rated(id, 80)
    };
    let skipped = TrackFacts {
        last_skip: Some(NOW - 60 * DAY),
        ..rated("4", 80)
    };
    let tracks = [rated("1", 80), played("2", 40), played("3", 10), skipped];
    let got = members("rot", &lists(json), &BTreeMap::new(), &tracks, NOW);
    assert_eq!(got, ids(&["1", "2"]));
}

#[test]
fn a_list_of_lists() {
    let rule = format!(
        r#"{{"any":[{},{}]}}"#,
        within("s", false),
        within("p", false)
    );
    let json = [list("a", &rule), list("s", RATED_80)];
    let tracks = [rated("1", 80), rated("2", 80), track("3"), track("4")];
    let got = run("a", &json, &plain("p", &["2", "3"]), &tracks);
    assert_eq!(got, ids(&["1", "2", "3"]));
}

#[test]
fn not_in_a_playlist() {
    let json = [list("a", &within("p", true))];
    let tracks = [track("1"), track("2"), track("3")];
    let got = run("a", &json, &plain("p", &["2"]), &tracks);
    assert_eq!(got, ids(&["1", "3"]));
}

#[test]
fn three_deep_works() {
    let json = [
        list("a", &within("b", false)),
        list("b", &within("c", false)),
        list("c", FAVORITE),
    ];
    let tracks = [track("1"), favorite("2"), track("3")];
    let got = run("a", &json, &BTreeMap::new(), &tracks);
    assert_eq!(got, ids(&["2"]));
}

#[test]
fn the_inner_limit_counts() {
    let inner = r#"{"id":"b","name":"B","limit":{"amount":1,"unit":"songs","pick":"highestRating"},"rule":{"all":[{"number":{"field":"rating","op":"greater","value":0}}]}}"#;
    let json = [list("a", &within("b", false)), inner.to_string()];
    let tracks = [rated("1", 40), rated("2", 100), rated("3", 60)];
    let got = run("a", &json, &BTreeMap::new(), &tracks);
    assert_eq!(got, ids(&["2"]));
}

#[test]
fn a_circle_is_refused() {
    let json = [
        list("a", &within("b", false)),
        list("b", &within("a", false)),
    ];
    match run("a", &json, &BTreeMap::new(), &[track("1")]) {
        Err(RuleError::Circle(mut circle)) => {
            circle.sort();
            assert_eq!(circle, ["a", "b"]);
        }
        other => panic!("expected Circle, got {other:?}"),
    }
}

#[test]
fn an_unknown_playlist_is_refused() {
    let json = [list("a", &within("nobody", false))];
    let got = run("a", &json, &BTreeMap::new(), &[track("1")]);
    assert_eq!(got, Err(RuleError::UnknownPlaylist("nobody".to_string())));
}

#[test]
fn only_checked() {
    let json = format!(r#"[{{"id":"a","name":"A","onlyChecked":true,"rule":{FAVORITE}}}]"#);
    let unchecked = TrackFacts {
        checked: false,
        ..favorite("2")
    };
    let tracks = [favorite("1"), unchecked, favorite("3")];
    let got = members("a", &lists(&json), &BTreeMap::new(), &tracks, NOW);
    assert_eq!(got, ids(&["1", "3"]));
}

#[test]
fn order_is_that_of_the_tracks() {
    let json = [list("a", FAVORITE)];
    let tracks = [favorite("3"), favorite("1"), favorite("2")];
    let got = run("a", &json, &BTreeMap::new(), &tracks);
    assert_eq!(got, ids(&["3", "1", "2"]));
}
