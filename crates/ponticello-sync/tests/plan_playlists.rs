use std::collections::BTreeMap;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::model::{
    Entry, Have, HavePlaylist, HaveTrack, Health, Plan, Removal, TrackInfo, Wanted, WantedPlaylist,
};
use ponticello_sync::names::track_path;
use ponticello_sync::plan::plan;

fn track(id: &str) -> TrackInfo {
    TrackInfo {
        id: id.to_string(),
        rev: "1".to_string(),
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

fn song(id: &str) -> Entry {
    Entry::Track(track(id))
}

fn held(id: &str) -> Entry {
    Entry::Held(id.to_string())
}

// playlists get the ids pl-0, pl-1, ...
fn wanted(playlists: Vec<(&str, Vec<Entry>)>) -> Wanted {
    Wanted {
        generation: "g".to_string(),
        stale: false,
        unapplied: 0,
        playlists: playlists
            .into_iter()
            .enumerate()
            .map(|(n, (name, entries))| WantedPlaylist {
                id: format!("pl-{n}"),
                name: name.to_string(),
                entries,
            })
            .collect(),
    }
}

fn recorded(rel_path: &str, health: Health) -> HaveTrack {
    HaveTrack {
        rel_path: rel_path.to_string(),
        rev: "1".to_string(),
        size: 10,
        fingerprint: "f".to_string(),
        title: "Old title".to_string(),
        artist: "Old artist".to_string(),
        seconds: 90,
        health,
    }
}

fn have(tracks: &[(&str, &str, Health)], playlists: &[(&str, &str, &str)]) -> Have {
    Have {
        tracks: tracks
            .iter()
            .map(|(id, path, health)| (id.to_string(), recorded(path, health.clone())))
            .collect(),
        playlists: playlists
            .iter()
            .map(|(id, rel_path, hash)| {
                let had = HavePlaylist {
                    rel_path: rel_path.to_string(),
                    hash: hash.to_string(),
                };
                (id.to_string(), had)
            })
            .collect::<BTreeMap<_, _>>(),
    }
}

fn line(id: &str, path: &str) -> String {
    format!("#EXTINF:100,Artist - Song {id}\n../{path}\n")
}

fn texts(plan: &Plan) -> Vec<String> {
    plan.playlists.iter().map(|p| p.text.clone()).collect()
}

fn paths(plan: &Plan) -> Vec<String> {
    plan.playlists.iter().map(|p| p.rel_path.clone()).collect()
}

#[test]
fn a_new_playlist_is_written() {
    let had = have(&[("b", "Music/old/b.mp3", Health::Good)], &[]);
    let entries = vec![song("a"), song("b"), song("a")];
    let got = plan(&wanted(vec![("Mix", entries)]), &had);
    let a = line("a", &track_path(&track("a")));
    let b = line("b", "Music/old/b.mp3");
    let text = format!("#EXTM3U\n{a}{b}{a}");
    assert_eq!(texts(&got), vec![text.clone()]);
    assert_eq!(paths(&got), vec!["Playlists/Mix.m3u8"]);
    assert_eq!(got.playlists[0].id, "pl-0");
    assert_eq!(got.playlists[0].hash, sha256_hex(text.as_bytes()));
}

#[test]
fn an_unchanged_one_is_not_written() {
    let text = format!("#EXTM3U\n{}", line("a", "Music/old/a.mp3"));
    let hash = sha256_hex(text.as_bytes());
    let had = have(
        &[("a", "Music/old/a.mp3", Health::Good)],
        &[("pl-0", "Playlists/Mix.m3u8", &hash)],
    );
    let got = plan(&wanted(vec![("Mix", vec![song("a")])]), &had);
    assert_eq!(got.playlists, vec![]);
    assert_eq!(got.playlist_removals, vec![]);
}

#[test]
fn a_held_track_we_have_stays_in_the_list() {
    let had = have(&[("h", "Music/old/h.mp3", Health::Good)], &[]);
    let entries = vec![song("a"), held("h"), song("b")];
    let got = plan(&wanted(vec![("Mix", entries)]), &had);
    let text = format!(
        "#EXTM3U\n{}#EXTINF:90,Old artist - Old title\n../Music/old/h.mp3\n{}",
        line("a", &track_path(&track("a"))),
        line("b", &track_path(&track("b")))
    );
    assert_eq!(texts(&got), vec![text]);
}

#[test]
fn a_held_track_we_do_not_have_is_left_out() {
    let got = plan(
        &wanted(vec![("Mix", vec![held("h"), song("a")])]),
        &have(&[], &[]),
    );
    let text = format!("#EXTM3U\n{}", line("a", &track_path(&track("a"))));
    assert_eq!(texts(&got), vec![text]);
}

#[test]
fn a_kept_changed_track_uses_its_recorded_path() {
    let had = have(&[("a", "Music/mine/a.mp3", Health::Changed)], &[]);
    let got = plan(&wanted(vec![("Mix", vec![song("a")])]), &had);
    let text = format!("#EXTM3U\n{}", line("a", "Music/mine/a.mp3"));
    assert_eq!(texts(&got), vec![text]);
}

#[test]
fn a_playlist_no_longer_wanted_goes() {
    let had = have(&[], &[("pl-gone", "Playlists/Mix.m3u8", "x")]);
    let mut wants = wanted(vec![("Mix", vec![])]);
    let got = plan(&wants, &had);
    let gone = Removal {
        id: "pl-gone".to_string(),
        rel_path: "Playlists/Mix.m3u8".to_string(),
    };
    assert_eq!(got.playlist_removals, vec![gone]);
    // the leaving file's name is still taken
    assert_eq!(paths(&got).len(), 1);
    assert_ne!(paths(&got)[0], "Playlists/Mix.m3u8");
    wants.stale = true;
    assert_eq!(plan(&wants, &had).playlist_removals, vec![]);
}

#[test]
fn a_renamed_playlist_keeps_its_file() {
    let had = have(&[], &[("pl-0", "Playlists/Old name.m3u8", "x")]);
    let got = plan(&wanted(vec![("New name", vec![song("a")])]), &had);
    assert_eq!(paths(&got), vec!["Playlists/Old name.m3u8"]);
    assert_eq!(got.playlist_removals, vec![]);
}

#[test]
fn two_playlists_of_one_name_get_two_files() {
    let got = plan(
        &wanted(vec![("Mix", vec![]), ("Mix", vec![])]),
        &have(&[], &[]),
    );
    assert_eq!(paths(&got).len(), 2);
    assert_ne!(paths(&got)[0], paths(&got)[1]);
}
