use std::collections::BTreeMap;

use ponticello_sync::model::{
    Download, Have, HaveTrack, Health, Plan, Policy, Refusal, Removal, TrackInfo,
};
use ponticello_sync::plan::judge;

fn policy(free: u64, reserve: u64, budget: Option<u64>) -> Policy {
    Policy {
        free_bytes: free,
        reserve_bytes: reserve,
        budget_bytes: budget,
        removals_confirmed: false,
    }
}

fn download(id: &str, size: u64) -> Download {
    Download {
        track: TrackInfo {
            id: id.to_string(),
            rev: "1".to_string(),
            title: format!("Song {id}"),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 100,
            size,
            suffix: "mp3".to_string(),
        },
        rel_path: format!("Music/{id}.mp3"),
        replaces: None,
    }
}

fn removal(id: &str) -> Removal {
    Removal {
        id: id.to_string(),
        rel_path: format!("Music/{id}.mp3"),
    }
}

fn have(tracks: &[(String, u64)]) -> Have {
    Have {
        tracks: tracks
            .iter()
            .map(|(id, size)| {
                let had = HaveTrack {
                    rel_path: format!("Music/{id}.mp3"),
                    rev: "1".to_string(),
                    size: *size,
                    fingerprint: "f".to_string(),
                    title: format!("Song {id}"),
                    artist: "Artist".to_string(),
                    seconds: 100,
                    health: Health::Good,
                };
                (id.clone(), had)
            })
            .collect::<BTreeMap<_, _>>(),
        playlists: BTreeMap::new(),
    }
}

fn plan(downloads: Vec<Download>, removals: Vec<Removal>) -> Plan {
    Plan {
        downloads,
        removals,
        forget: Vec::new(),
        kept_changed: Vec::new(),
        playlists: Vec::new(),
        playlist_removals: Vec::new(),
    }
}

// n tracks of 10 bytes named t0, t1, ...; the first `removed` of them are removed
fn many(n: usize, removed: usize) -> (Have, Plan) {
    let tracks: Vec<(String, u64)> = (0..n).map(|i| (format!("t{i}"), 10)).collect();
    let removals = (0..removed).map(|i| removal(&format!("t{i}"))).collect();
    (have(&tracks), plan(Vec::new(), removals))
}

#[test]
fn enough_space_passes() {
    let p = plan(vec![download("new", 100)], Vec::new());
    assert_eq!(judge(&p, &have(&[]), &policy(200, 100, None)), Ok(()));
}

#[test]
fn one_byte_short_is_refused() {
    let p = plan(vec![download("new", 100)], Vec::new());
    assert_eq!(
        judge(&p, &have(&[]), &policy(199, 100, None)),
        Err(Refusal::NoSpace {
            needed: 200,
            free: 199
        })
    );
}

#[test]
fn removals_do_not_make_room() {
    let h = have(&[("gone".to_string(), 1000)]);
    let p = plan(vec![download("new", 100)], vec![removal("gone")]);
    assert_eq!(
        judge(&p, &h, &policy(199, 100, None)),
        Err(Refusal::NoSpace {
            needed: 200,
            free: 199
        })
    );
}

#[test]
fn the_budget_counts_what_stays() {
    let h = have(&[("kept".to_string(), 50)]);
    let p = plan(vec![download("new", 60)], Vec::new());
    assert_eq!(
        judge(&p, &h, &policy(1000, 0, Some(100))),
        Err(Refusal::OverBudget {
            needed: 110,
            budget: 100
        })
    );
}

#[test]
fn the_budget_ignores_what_goes() {
    let h = have(&[("gone".to_string(), 50)]);
    let p = plan(vec![download("new", 60)], vec![removal("gone")]);
    assert_eq!(judge(&p, &h, &policy(1000, 0, Some(100))), Ok(()));
}

#[test]
fn twenty_removals_pass() {
    let (h, p) = many(30, 20);
    assert_eq!(judge(&p, &h, &policy(1000, 0, None)), Ok(()));
}

#[test]
fn twenty_one_of_a_quarter_or_less_pass() {
    let (h, p) = many(84, 21);
    assert_eq!(judge(&p, &h, &policy(1000, 0, None)), Ok(()));
}

#[test]
fn twenty_one_of_more_than_a_quarter_are_refused() {
    let (h, p) = many(83, 21);
    assert_eq!(
        judge(&p, &h, &policy(1000, 0, None)),
        Err(Refusal::ManyRemovals { count: 21, of: 83 })
    );
}

#[test]
fn confirmed_removals_pass() {
    let (h, p) = many(83, 21);
    let mut confirmed = policy(1000, 0, None);
    confirmed.removals_confirmed = true;
    assert_eq!(judge(&p, &h, &confirmed), Ok(()));
}

#[test]
fn huge_sizes_do_not_overflow() {
    let p = plan(
        vec![download("a", u64::MAX), download("b", u64::MAX)],
        Vec::new(),
    );
    assert!(matches!(
        judge(&p, &have(&[]), &policy(1000, 0, None)),
        Err(Refusal::NoSpace { .. })
    ));
    let h = have(&[("k1".to_string(), u64::MAX), ("k2".to_string(), u64::MAX)]);
    assert!(matches!(
        judge(
            &plan(Vec::new(), Vec::new()),
            &h,
            &policy(1000, 0, Some(100))
        ),
        Err(Refusal::OverBudget { .. })
    ));
}

#[test]
fn exactly_the_budget_passes() {
    let h = have(&[("kept".to_string(), 40)]);
    let p = plan(vec![download("new", 60)], Vec::new());
    assert_eq!(judge(&p, &h, &policy(1000, 0, Some(100))), Ok(()));
}

#[test]
fn a_replaced_track_counts_once() {
    let h = have(&[("t".to_string(), 50)]);
    let mut again = download("t", 60);
    again.replaces = Some("Music/t.mp3".to_string());
    let p = plan(vec![again], Vec::new());
    assert_eq!(judge(&p, &h, &policy(1000, 0, Some(60))), Ok(()));
}
