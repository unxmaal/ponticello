use std::collections::BTreeMap;

use ponticello_sync::model::{
    Download, Entry, Have, HaveTrack, Health, Plan, TrackInfo, Wanted, WantedPlaylist,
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

fn have(tracks: &[(&str, &str, &str, Health)]) -> Have {
    Have {
        tracks: tracks
            .iter()
            .map(|(id, rev, rel_path, health)| {
                let had = HaveTrack {
                    rel_path: rel_path.to_string(),
                    rev: rev.to_string(),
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

fn download(id: &str, rev: &str, rel_path: &str, replaces: Option<&str>) -> Download {
    Download {
        track: track(id, rev),
        rel_path: rel_path.to_string(),
        replaces: replaces.map(str::to_string),
    }
}

fn fresh(id: &str) -> Download {
    download(id, "1", &track_path(&track(id, "1")), None)
}

fn ids(plan: &Plan) -> Vec<&str> {
    plan.downloads.iter().map(|d| d.track.id.as_str()).collect()
}

#[test]
fn nothing_here_downloads_everything() {
    let w = wanted(vec![vec![song("a", "1"), song("b", "1")]]);
    let got = plan(&w, &have(&[]));
    assert_eq!(got.downloads, [fresh("a"), fresh("b")]);
    assert!(got.kept_changed.is_empty());
}

#[test]
fn everything_here_downloads_nothing() {
    let w = wanted(vec![vec![song("a", "1"), song("b", "1")]]);
    let h = have(&[
        ("a", "1", "Music/a.mp3", Health::Good),
        ("b", "1", "Music/b.mp3", Health::Good),
    ]);
    assert_eq!(plan(&w, &h).downloads, []);
    // two revs for one track, one of them ours: leave the file
    let torn = wanted(vec![vec![song("a", "2")], vec![song("a", "1")]]);
    assert_eq!(plan(&torn, &h).downloads, []);
}

#[test]
fn a_track_in_two_playlists_once() {
    let w = wanted(vec![vec![song("a", "1")], vec![song("a", "1")]]);
    assert_eq!(plan(&w, &have(&[])).downloads, [fresh("a")]);
}

#[test]
fn a_repeat_in_one_playlist_once() {
    let w = wanted(vec![vec![song("a", "1"), song("a", "1")]]);
    assert_eq!(plan(&w, &have(&[])).downloads, [fresh("a")]);
}

#[test]
fn a_missing_file_comes_again() {
    let w = wanted(vec![vec![song("a", "1")]]);
    for rev in ["1", "0"] {
        let h = have(&[("a", rev, "Music/old/a.mp3", Health::Missing)]);
        assert_eq!(
            plan(&w, &h).downloads,
            [download("a", "1", "Music/old/a.mp3", None)]
        );
    }
}

#[test]
fn a_new_rev_replaces() {
    let w = wanted(vec![vec![song("a", "2")]]);
    let path = track_path(&track("a", "2"));

    let moved = have(&[("a", "1", "Music/old/a.mp3", Health::Good)]);
    assert_eq!(
        plan(&w, &moved).downloads,
        [download("a", "2", &path, Some("Music/old/a.mp3"))]
    );

    let same = have(&[("a", "1", &path, Health::Good)]);
    assert_eq!(plan(&w, &same).downloads, [download("a", "2", &path, None)]);

    // two records naming one file: neither delete nor overwrite it
    let shared = have(&[
        ("a", "1", "Music/old/a.mp3", Health::Good),
        ("b", "1", "Music/OLD/a.mp3", Health::Changed),
    ]);
    assert_eq!(plan(&w, &shared).downloads, []);
}

#[test]
fn a_changed_file_is_left_alone() {
    let w = wanted(vec![
        vec![song("a", "2"), song("b", "1")],
        vec![song("a", "2")],
    ]);
    let h = have(&[
        ("a", "1", "Music/a.mp3", Health::Changed),
        ("b", "1", "Music/b.mp3", Health::Changed),
    ]);
    let got = plan(&w, &h);
    assert_eq!(got.downloads, []);
    assert_eq!(got.kept_changed, ["a", "b"]);
}

#[test]
fn a_held_track_is_not_downloaded() {
    let held = || Entry::Held("a".to_string());
    let w = wanted(vec![vec![held()]]);
    assert_eq!(plan(&w, &have(&[])).downloads, []);
    // held in one list and new in another: keep the file we have
    let torn = wanted(vec![vec![song("a", "2")], vec![held()]]);
    let h = have(&[("a", "1", "Music/a.mp3", Health::Good)]);
    assert_eq!(plan(&torn, &h).downloads, []);
}

#[test]
fn order_is_that_of_the_playlist() {
    let w = wanted(vec![
        vec![song("c", "1"), song("a", "1")],
        vec![song("d", "1"), song("c", "1"), song("b", "1")],
    ]);
    assert_eq!(ids(&plan(&w, &have(&[]))), ["c", "a", "d", "b"]);
}

#[test]
fn a_new_title_alone_does_nothing() {
    let mut renamed = track("a", "1");
    renamed.title = "Another".to_string();
    let w = wanted(vec![vec![Entry::Track(renamed)]]);
    let h = have(&[("a", "1", &track_path(&track("a", "1")), Health::Good)]);
    assert_eq!(plan(&w, &h).downloads, []);
}

#[test]
fn a_change_of_case_keeps_the_path() {
    let mut new = track("a", "2");
    new.artist = "Über".to_string();
    let path = track_path(&new);
    let recorded = path.replace("Über", "über").replace("Song", "SONG");
    assert_ne!(recorded, path);
    let w = wanted(vec![vec![Entry::Track(new.clone())]]);
    let h = have(&[("a", "1", &recorded, Health::Good)]);
    assert_eq!(
        plan(&w, &h).downloads,
        [Download {
            track: new,
            rel_path: recorded,
            replaces: None,
        }]
    );
}
