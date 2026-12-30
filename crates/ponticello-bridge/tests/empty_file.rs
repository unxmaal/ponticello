use ponticello_bridge::config::RootConfig;
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::snapshot::build;
use ponticello_bridge::volumes::Volumes;
use std::fs;
use std::path::Path;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

fn track(n: u32, location: &str) -> RawTrack {
    RawTrack {
        pid: format!("{n:016X}"),
        name: format!("Song {n}"),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        album_artist: "Band".to_string(),
        track: 1,
        disc: 1,
        seconds: 1.0,
        size: 7,
        kind: "MPEG audio file".to_string(),
        class: "fileTrack".to_string(),
        location: Some(location.to_string()),
    }
}

#[test]
fn an_empty_file_is_held() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("Music");
    fs::create_dir(&root).expect("root");
    let full = root.join("one.mp3");
    let empty = root.join("two.mp3");
    fs::write(&full, b"1234567").expect("file");
    fs::write(&empty, b"").expect("empty file");

    let roots = Roots::new(
        vec![RootConfig {
            path: root.clone(),
            volume_uuid: UUID.to_string(),
        }],
        Box::new(Fake),
    );
    let raw = [RawPlaylist {
        pid: "AAAAAAAAAAAAAAAA".to_string(),
        name: "Y2 Sync".to_string(),
        tracks: vec![
            track(1, full.to_str().expect("utf-8")),
            track(2, empty.to_str().expect("utf-8")),
        ],
    }];
    let snapshot = build(&raw, &roots, INSTANCE, NOW).expect("snapshot");

    let playlist = &snapshot.playlists[0];
    assert_eq!(playlist.entry.len(), 1);
    assert_eq!(playlist.entry[0].title, "Song 1");
    let (held, skipped) = snapshot.absent.values().next().expect("absent");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].reason, "empty");
    assert_eq!(held[0].position, 1);
    assert!(skipped.is_empty());
}
