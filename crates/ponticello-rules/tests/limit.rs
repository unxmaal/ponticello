use ponticello_rules::facts::TrackFacts;
use ponticello_rules::limit::cut;
use ponticello_rules::rule::{Limit, LimitUnit, Pick};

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
        seconds: 0,
        size: 0,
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

fn limit(amount: u64, unit: LimitUnit, pick: Pick) -> Limit {
    Limit { amount, unit, pick }
}

fn chosen<'a>(tracks: &'a [TrackFacts], limit: &Limit) -> Vec<&'a str> {
    cut(tracks.iter().collect(), limit)
        .into_iter()
        .map(|t| t.id.as_str())
        .collect()
}

fn three(set: impl Fn(&mut TrackFacts, i64), values: [i64; 3]) -> Vec<TrackFacts> {
    ["a", "b", "c"]
        .into_iter()
        .zip(values)
        .map(|(id, value)| {
            let mut t = track(id);
            set(&mut t, value);
            t
        })
        .collect()
}

fn lengths(seconds: [u32; 3]) -> Vec<TrackFacts> {
    three(|t, v| t.seconds = v as u32, seconds.map(i64::from))
}

fn sizes(bytes: [u32; 3]) -> Vec<TrackFacts> {
    three(|t, v| t.size = v as u64, bytes.map(i64::from))
}

#[test]
fn songs() {
    let tracks = [track("a"), track("b"), track("c")];
    let two = limit(2, LimitUnit::Songs, Pick::HighestRating);
    assert_eq!(chosen(&tracks, &two), ["a", "b"]);
}

#[test]
fn minutes() {
    let tracks = lengths([90, 31, 10]);
    let two = limit(2, LimitUnit::Minutes, Pick::HighestRating);
    assert_eq!(chosen(&tracks, &two), ["a"]);
}

#[test]
fn megabytes() {
    let tracks = sizes([1_500_000, 500_001, 10]);
    let two = limit(2, LimitUnit::Megabytes, Pick::HighestRating);
    assert_eq!(chosen(&tracks, &two), ["a"]);
}

#[test]
fn each_pick() {
    let rating = three(|t, v| t.rating = v as u32, [60, 20, 100]);
    let plays = three(|t, v| t.plays = v as u32, [5, 1, 9]);
    let played = three(|t, v| t.last_play = Some(v), [200, 100, 300]);
    let added = three(|t, v| t.added = Some(v), [200, 100, 300]);
    let cases = [
        (&rating, Pick::HighestRating, ["c", "a"]),
        (&rating, Pick::LowestRating, ["b", "a"]),
        (&plays, Pick::MostPlayed, ["c", "a"]),
        (&plays, Pick::LeastPlayed, ["b", "a"]),
        (&played, Pick::LastPlayedNewest, ["c", "a"]),
        (&played, Pick::LastPlayedOldest, ["b", "a"]),
        (&added, Pick::AddedNewest, ["c", "a"]),
        (&added, Pick::AddedOldest, ["b", "a"]),
    ];
    for (tracks, pick, want) in cases {
        let two = limit(2, LimitUnit::Songs, pick);
        assert_eq!(chosen(tracks, &two), want, "{pick:?}");
    }
}

#[test]
fn never_played_is_oldest() {
    let mut tracks = [track("a"), track("b"), track("c")];
    tracks[0].last_play = Some(5);
    tracks[2].last_play = Some(10);
    let oldest = limit(3, LimitUnit::Songs, Pick::LastPlayedOldest);
    assert_eq!(chosen(&tracks, &oldest), ["b", "a", "c"]);
    let newest = limit(3, LimitUnit::Songs, Pick::LastPlayedNewest);
    assert_eq!(chosen(&tracks, &newest), ["c", "a", "b"]);
}

#[test]
fn ties_are_steady() {
    let orders = [
        ["a", "b", "c"],
        ["a", "c", "b"],
        ["b", "a", "c"],
        ["b", "c", "a"],
        ["c", "a", "b"],
        ["c", "b", "a"],
    ];
    for pick in [Pick::HighestRating, Pick::LowestRating] {
        for order in orders {
            let tracks = order.map(track);
            let two = limit(2, LimitUnit::Songs, pick);
            assert_eq!(chosen(&tracks, &two), ["a", "b"], "{pick:?} {order:?}");
        }
    }
}

#[test]
fn exactly_full_fits() {
    let songs = lengths([60, 60, 1]);
    let minutes = limit(2, LimitUnit::Minutes, Pick::HighestRating);
    assert_eq!(chosen(&songs, &minutes), ["a", "b"]);
    let files = sizes([400_000, 600_000, 1]);
    let megabyte = limit(1, LimitUnit::Megabytes, Pick::HighestRating);
    assert_eq!(chosen(&files, &megabyte), ["a", "b"]);
}

#[test]
fn sizes_do_not_overflow() {
    let mut tracks = [track("a"), track("b")];
    tracks[0].size = u64::MAX;
    tracks[1].size = u64::MAX;
    // just over u64::MAX bytes: room for one of them and not two
    let most = limit(
        18_446_744_073_710,
        LimitUnit::Megabytes,
        Pick::HighestRating,
    );
    assert_eq!(chosen(&tracks, &most), ["a"]);
}
