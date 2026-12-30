use ponticello_bridge::snapshot::Snapshot;
use ponticello_bridge::store::{load, save};
use ponticello_proto::wire::{Absent, Playlist, PlaylistInfo, Song};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const INSTANCE: &str = "0a1b2c3d";

fn snapshot() -> Snapshot {
    let list = "pl-0a1b2c3d-AAAAAAAAAAAAAAAA".to_string();
    let track = "tr-0a1b2c3d-1111111111111111".to_string();
    let held = Absent {
        id: "tr-0a1b2c3d-2222222222222222".to_string(),
        title: "Two".to_string(),
        reason: "noLocation".to_string(),
        position: 1,
    };
    let skipped = Absent {
        id: "tr-0a1b2c3d-3333333333333333".to_string(),
        title: "Three".to_string(),
        reason: "drm".to_string(),
        position: 2,
    };
    let song = Song {
        id: track.clone(),
        is_dir: false,
        title: "One".to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        display_album_artist: "Band".to_string(),
        track: 4,
        disc_number: 2,
        duration: 3,
        size: 7,
        suffix: "mp3".to_string(),
        content_type: "audio/mpeg".to_string(),
        ponticello_rev: Some("7-1700000000".to_string()),
    };
    Snapshot {
        instance: INSTANCE.to_string(),
        generation: "abcd".to_string(),
        as_of: 1_798_318_800,
        playlists: vec![Playlist {
            info: PlaylistInfo {
                id: list.clone(),
                name: "Y2 Sync".to_string(),
                song_count: 1,
                duration: 3,
                created: "2026-12-26T21:00:00Z".to_string(),
                changed: "2026-12-26T21:00:00Z".to_string(),
            },
            entry: vec![song],
            ponticello: None,
        }],
        absent: BTreeMap::from([(list, (vec![held], vec![skipped]))]),
        paths: BTreeMap::from([(track, PathBuf::from("/Volumes/MUSIC/Music/one.mp3"))]),
    }
}

fn saved() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("snapshot.json");
    save(&path, &snapshot()).expect("saves");
    (dir, path)
}

#[test]
fn what_is_saved_is_loaded() {
    let (_dir, path) = saved();
    assert_eq!(load(&path, INSTANCE), Some(snapshot()));
}

#[test]
fn no_file_is_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert_eq!(load(&dir.path().join("snapshot.json"), INSTANCE), None);
}

#[test]
fn a_cut_file_is_none() {
    let (_dir, path) = saved();
    let bytes = fs::read(&path).expect("reads");
    fs::write(&path, &bytes[..bytes.len() / 2]).expect("cuts");
    assert_eq!(load(&path, INSTANCE), None);
}

#[test]
fn another_instance_is_none() {
    let (_dir, path) = saved();
    assert_eq!(load(&path, "ffffffff"), None);
}

#[test]
fn the_file_is_private() {
    let (_dir, path) = saved();
    let mode = fs::metadata(&path).expect("metadata").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn nothing_else_is_left() {
    let (dir, path) = saved();
    save(&path, &snapshot()).expect("saves again");
    assert_eq!(fs::read_dir(dir.path()).expect("folder").count(), 1);
}
