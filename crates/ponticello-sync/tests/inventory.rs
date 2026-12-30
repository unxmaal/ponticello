use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use ponticello_sync::files::fingerprint;
use ponticello_sync::inventory::take;
use ponticello_sync::model::{HavePlaylist, HaveTrack, Health, SyncError, TrackInfo};
use ponticello_sync::state::{Intent, State};

const SONG: &str = "Music/Artist/Album/01 Song.mp3";

fn info(id: &str, size: u64) -> TrackInfo {
    TrackInfo {
        id: id.into(),
        rev: "10-20".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 215,
        size,
        suffix: "mp3".into(),
    }
}

// a card with one recorded song
fn card(dir: &Path) -> State {
    let file = dir.join("card").join(SONG);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"the song").unwrap();
    let mut state = State::open(&dir.join("state.db"), "0123abcd").unwrap();
    let (size, hash) = fingerprint(&file).unwrap();
    let n = state
        .begin(&Intent::Commit {
            track: info("tr-a", size),
            rel_path: SONG.into(),
            fingerprint: hash,
            replaces: None,
        })
        .unwrap();
    state.finish(n).unwrap();
    state
}

fn health(dir: &Path, state: &State) -> Health {
    let have = take(&dir.join("card"), state).unwrap();
    have.tracks["tr-a"].health.clone()
}

fn refused(root: &Path, state: &State) -> bool {
    matches!(take(root, state), Err(SyncError::Storage(_)))
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

#[test]
fn an_unchanged_file_is_good() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    let have = take(&dir.path().join("card"), &state).unwrap();
    let want = HaveTrack {
        health: Health::Good,
        ..state.tracks().unwrap()["tr-a"].clone()
    };
    assert_eq!(have.tracks["tr-a"], want);
}

#[test]
fn a_missing_file_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    fs::remove_file(dir.path().join("card").join(SONG)).unwrap();
    assert_eq!(health(dir.path(), &state), Health::Missing);
    fs::remove_dir_all(dir.path().join("card/Music")).unwrap();
    assert_eq!(health(dir.path(), &state), Health::Missing);
}

#[test]
fn an_edited_file_is_changed() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    fs::write(dir.path().join("card").join(SONG), b"the song, edited").unwrap();
    assert_eq!(health(dir.path(), &state), Health::Changed);
}

#[test]
fn a_folder_in_its_place_is_changed() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    let file = dir.path().join("card").join(SONG);
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(health(dir.path(), &state), Health::Changed);
}

#[test]
fn an_unreadable_card_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    let root = dir.path().join("card");
    assert!(refused(&dir.path().join("no card"), &state));
    // the folder, then the song's folder
    for path in [root.clone(), root.join("Music/Artist/Album")] {
        let before = fs::metadata(&path).unwrap().permissions().mode();
        mode(&path, 0);
        let got = refused(&root, &state);
        mode(&path, before);
        assert!(got, "{path:?}");
    }
    // a card with nothing recorded must still be there
    let empty = State::open(&dir.path().join("new.db"), "0123abcd").unwrap();
    assert!(refused(&dir.path().join("no card"), &empty));
}

#[test]
fn files_of_others_are_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let state = card(dir.path());
    fs::write(dir.path().join("card/Music/mine.mp3"), b"mine").unwrap();
    let have = take(&dir.path().join("card"), &state).unwrap();
    let ids: Vec<_> = have.tracks.into_keys().collect();
    assert_eq!(ids, ["tr-a"]);
}

#[test]
fn playlists_come_from_the_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = card(dir.path());
    fs::create_dir_all(dir.path().join("card/Playlists")).unwrap();
    fs::write(dir.path().join("card/Playlists/x.m3u8"), b"list").unwrap();
    let playlist = HavePlaylist {
        rel_path: "Playlists/x.m3u8".into(),
        hash: "one".into(),
    };
    state.put_playlist("pl-x", &playlist).unwrap();
    let have = take(&dir.path().join("card"), &state).unwrap();
    let playlists: Vec<_> = have.playlists.into_iter().collect();
    assert_eq!(playlists, [("pl-x".to_string(), playlist)]);
}
