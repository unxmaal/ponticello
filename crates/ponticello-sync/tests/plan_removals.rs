use std::collections::BTreeMap;

use ponticello_sync::model::{
    Download, Entry, Have, HavePlaylist, HaveTrack, Health, Plan, Removal, TrackInfo, Wanted,
    WantedPlaylist,
};
use ponticello_sync::names::track_path;
use ponticello_sync::plan::plan;

fn track(id: &str, rev: &str) -> TrackInfo {
    TrackInfo {
        id: id.to_string(),
        rev: rev.to_string(),
        title: format!("Song {id}"),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 100,
        size: 10,
        suffix: "mp3".to_string(),
    }
}

fn song(id: &str, rev: &str) -> Entry {
    Entry::Track(track(id, rev))
}

fn wanted(playlists: Vec<Vec<Entry>>) -> Wanted {
    Wanted {
        generation: "g".to_string(),
        stale: false,
        unapplied: 0,
        playlists: playlists
            .into_iter()
            .enumerate()
            .map(|(n, entries)| WantedPlaylist {
                id: format!("pl-{n}"),
                name: format!("List {n}"),
                entries,
            })
            .collect(),
    }
}

fn have(tracks: &[(&str, &str, Health)]) -> Have {
    Have {
        tracks: tracks
            .iter()
            .map(|(id, rel_path, health)| {
                let had = HaveTrack {
                    rel_path: rel_path.to_string(),
                    rev: "1".to_string(),
                    size: 10,
                    fingerprint: "f".to_string(),
                    title: format!("Song {id}"),
                    artist: "Artist".to_string(),
                    seconds: 100,
                    health: health.clone(),
                };
                (id.to_string(), had)
            })
            .collect(),
        playlists: BTreeMap::new(),
    }
}

fn gone(got: &Plan) -> (&[Removal], &[String]) {
    (&got.removals, &got.forget)
}

const NONE: (&[Removal], &[String]) = (&[], &[]);

#[test]
fn an_unwanted_track_goes() {
    let h = have(&[("a", "Music/old/a.mp3", Health::Good)]);
    let got = plan(&wanted(vec![vec![]]), &h);
    let removal = Removal {
        id: "a".to_string(),
        rel_path: "Music/old/a.mp3".to_string(),
    };
    assert_eq!(got.removals, [removal]);
}

#[test]
fn a_track_still_in_one_playlist_stays() {
    let h = have(&[("a", "Music/a.mp3", Health::Good)]);
    for rev in ["1", "2"] {
        let w = wanted(vec![vec![], vec![song("a", rev)]]);
        assert_eq!(gone(&plan(&w, &h)), NONE);
    }
    // an unwanted record naming a wanted file, or a file about to be written
    let path = track_path(&track("c", "1"));
    let h = have(&[
        ("a", "Music/a.mp3", Health::Good),
        ("b", "Music/A.mp3", Health::Good),
        ("d", &path, Health::Good),
    ]);
    let w = wanted(vec![vec![song("a", "1"), song("c", "1")]]);
    assert_eq!(gone(&plan(&w, &h)), NONE);
}

#[test]
fn a_held_track_stays() {
    let w = wanted(vec![vec![
        Entry::Held("a".to_string()),
        Entry::Held("b".to_string()),
    ]]);
    let h = have(&[
        ("a", "Music/a.mp3", Health::Good),
        ("b", "Music/b.mp3", Health::Missing),
    ]);
    assert_eq!(gone(&plan(&w, &h)), NONE);
}

#[test]
fn a_stale_source_removes_nothing() {
    let mut w = wanted(vec![vec![]]);
    w.stale = true;
    let mut h = have(&[
        ("a", "Music/a.mp3", Health::Good),
        ("b", "Music/b.mp3", Health::Missing),
    ]);
    let old = HavePlaylist {
        rel_path: "Playlists/Old.m3u8".to_string(),
        hash: "h".to_string(),
    };
    h.playlists.insert("pl-old".to_string(), old);
    let got = plan(&w, &h);
    assert_eq!(gone(&got), NONE);
    assert_eq!(got.playlist_removals, []);
}

#[test]
fn an_unwanted_changed_file_stays() {
    let h = have(&[("a", "Music/a.mp3", Health::Changed)]);
    let got = plan(&wanted(vec![vec![]]), &h);
    assert_eq!(got.kept_changed, ["a"]);
    assert_eq!(got.removals, []);
}

#[test]
fn an_unwanted_missing_file_is_forgotten() {
    let h = have(&[("a", "Music/a.mp3", Health::Missing)]);
    let got = plan(&wanted(vec![vec![]]), &h);
    assert_eq!(got.forget, ["a"]);
    assert_eq!(got.removals, []);
}

#[test]
fn every_location_lost_removes_nothing() {
    let ids: Vec<String> = (0..100).map(|n| format!("t{n:03}")).collect();
    let paths: Vec<String> = ids.iter().map(|id| format!("Music/{id}.mp3")).collect();
    let tracks: Vec<(&str, &str, Health)> = (0..100)
        .map(|n| {
            let health = if n % 2 == 0 {
                Health::Good
            } else {
                Health::Missing
            };
            (ids[n].as_str(), paths[n].as_str(), health)
        })
        .collect();
    let w = wanted(vec![ids.iter().map(|id| Entry::Held(id.clone())).collect()]);
    let got = plan(&w, &have(&tracks));
    assert_eq!(gone(&got), NONE);
    assert_eq!(got.downloads, []);
}

#[test]
fn a_missing_file_with_a_new_suffix() {
    let mut new = track("a", "1");
    new.suffix = "m4a".to_string();
    let path = track_path(&new);
    let w = wanted(vec![vec![Entry::Track(new.clone())]]);
    let h = have(&[("a", "Music/old/a.mp3", Health::Missing)]);
    assert_eq!(
        plan(&w, &h).downloads,
        [Download {
            track: new,
            rel_path: path,
            replaces: None,
        }]
    );
}
