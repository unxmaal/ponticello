use std::path::Path;

use ponticello_sync::model::{HavePlaylist, HaveTrack, Health, SyncError, TrackInfo};
use ponticello_sync::state::{Intent, State};

const INSTANCE: &str = "0123abcd";

fn open(dir: &Path) -> State {
    State::open(&dir.join("state.db"), INSTANCE).unwrap()
}

fn info(id: &str) -> TrackInfo {
    TrackInfo {
        id: id.into(),
        rev: "10-20".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: "Album Artist".into(),
        track: 3,
        disc: 2,
        seconds: 215,
        size: 4096,
        suffix: "mp3".into(),
    }
}

fn commit(id: &str, rel_path: &str) -> Intent {
    Intent::Commit {
        track: info(id),
        rel_path: rel_path.into(),
        fingerprint: "f00d".into(),
        replaces: None,
    }
}

fn remove(id: &str, rel_path: &str) -> Intent {
    Intent::Remove {
        id: id.into(),
        rel_path: rel_path.into(),
    }
}

fn done(state: &mut State, intent: &Intent) {
    let n = state.begin(intent).unwrap();
    state.finish(n).unwrap();
}

fn have(rel_path: &str) -> HaveTrack {
    HaveTrack {
        rel_path: rel_path.into(),
        rev: "10-20".into(),
        size: 4096,
        fingerprint: "f00d".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        seconds: 215,
        health: Health::Good,
    }
}

#[test]
fn a_begun_commit_is_not_a_track_yet() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let intent = commit("tr-a", "Music/a.mp3");
    let n = state.begin(&intent).unwrap();
    assert!(state.tracks().unwrap().is_empty());
    assert_eq!(state.intents().unwrap(), vec![(n, intent)]);
}

#[test]
fn finishing_a_commit_records_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    done(&mut state, &commit("tr-a", "Music/a.mp3"));
    let tracks: Vec<_> = state.tracks().unwrap().into_iter().collect();
    assert_eq!(tracks, vec![("tr-a".to_string(), have("Music/a.mp3"))]);
    assert!(state.intents().unwrap().is_empty());
}

#[test]
fn finishing_a_remove_forgets_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    done(&mut state, &commit("tr-a", "Music/a.mp3"));
    done(&mut state, &remove("tr-a", "Music/a.mp3"));
    assert!(state.tracks().unwrap().is_empty());
    assert!(state.intents().unwrap().is_empty());
}

#[test]
fn abandon_changes_no_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    done(&mut state, &commit("tr-a", "Music/a.mp3"));
    let before = state.tracks().unwrap();
    let kept = commit("tr-b", "Music/b.mp3");
    let kept_n = state.begin(&kept).unwrap();
    let n = state.begin(&remove("tr-a", "Music/a.mp3")).unwrap();
    state.abandon(n).unwrap();
    assert_eq!(state.tracks().unwrap(), before);
    assert_eq!(state.intents().unwrap(), vec![(kept_n, kept)]);
}

#[test]
fn an_intent_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = Intent::Commit {
        track: info("tr-a"),
        rel_path: "Music/new.mp3".into(),
        fingerprint: "f00d".into(),
        replaces: Some("Music/old.mp3".into()),
    };
    let second = remove("tr-b", "Music/b.mp3");
    let (a, b) = {
        let mut state = open(dir.path());
        (state.begin(&first).unwrap(), state.begin(&second).unwrap())
    };
    let state = open(dir.path());
    assert_eq!(state.intents().unwrap(), vec![(a, first), (b, second)]);
}

#[test]
fn a_replaced_track_keeps_one_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    done(&mut state, &commit("tr-a", "Music/old.mp3"));
    done(&mut state, &commit("tr-a", "Music/new.mp3"));
    let tracks: Vec<_> = state.tracks().unwrap().into_iter().collect();
    assert_eq!(tracks, vec![("tr-a".to_string(), have("Music/new.mp3"))]);
}

#[test]
fn finish_of_an_unknown_intent_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    assert!(matches!(state.finish(7), Err(SyncError::State(_))));
}

#[test]
fn playlists_are_put_and_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    let mut playlist = HavePlaylist {
        rel_path: "Playlists/x.m3u8".into(),
        hash: "one".into(),
    };
    state.put_playlist("pl-x", &playlist).unwrap();
    assert_eq!(state.playlists().unwrap()["pl-x"], playlist);
    playlist.hash = "two".into();
    state.put_playlist("pl-x", &playlist).unwrap();
    assert_eq!(state.playlists().unwrap().len(), 1);
    assert_eq!(state.playlists().unwrap()["pl-x"], playlist);
    state.drop_playlist("pl-x").unwrap();
    assert!(state.playlists().unwrap().is_empty());
}

#[test]
fn forget_takes_only_that_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = open(dir.path());
    done(&mut state, &commit("tr-a", "Music/a.mp3"));
    done(&mut state, &commit("tr-b", "Music/b.mp3"));
    state.forget("tr-a").unwrap();
    let ids: Vec<_> = state.tracks().unwrap().into_keys().collect();
    assert_eq!(ids, vec!["tr-b".to_string()]);
}
