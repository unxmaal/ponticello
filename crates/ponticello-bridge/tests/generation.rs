use ponticello_bridge::config::RootConfig;
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::snapshot::{build, Snapshot, SnapshotError};
use ponticello_bridge::volumes::Volumes;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const NOW: i64 = 1_798_318_800;

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

struct Music {
    dir: TempDir,
    root: PathBuf,
}

impl Music {
    fn new() -> Music {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("Music");
        fs::create_dir(&root).expect("root");
        Music { dir, root }
    }

    fn file(&self, name: &str) -> String {
        write(&self.root.join(name), b"1234567")
    }

    fn outside(&self, name: &str) -> String {
        write(&self.dir.path().join(name), b"1234567")
    }

    fn try_build(&self, raw: &[RawPlaylist], now: i64) -> Result<Snapshot, SnapshotError> {
        let config = RootConfig {
            path: self.root.clone(),
            volume_uuid: UUID.to_string(),
        };
        let roots = Roots::new(vec![config], Box::new(Fake));
        build(raw, &roots, "0a1b2c3d", now)
    }

    fn generation(&self, raw: &[RawPlaylist]) -> String {
        self.try_build(raw, NOW).expect("snapshot").generation
    }

    // (held, of) when the library looks broken, None when there is a snapshot
    fn broken(&self, raw: &[RawPlaylist]) -> Option<(usize, usize)> {
        match self.try_build(raw, NOW) {
            Ok(_) => None,
            Err(SnapshotError::LooksBroken { held, of }) => Some((held, of)),
            Err(other) => panic!("{other:?}"),
        }
    }

    // `good` tracks with a file and then `held` tracks without a location
    fn some_held(&self, good: u32, held: u32) -> Vec<RawTrack> {
        let path = self.file("good.mp3");
        (0..good + held)
            .map(|n| track(n, (n < good).then_some(path.as_str())))
            .collect()
    }
}

fn write(path: &Path, bytes: &[u8]) -> String {
    fs::write(path, bytes).expect("file");
    path.to_str().expect("utf-8").to_string()
}

fn track(n: u32, location: Option<&str>) -> RawTrack {
    RawTrack {
        pid: format!("{n:016X}"),
        name: format!("Song {n}"),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        album_artist: "Band".to_string(),
        track: 4,
        disc: 1,
        seconds: 100.0,
        size: 7,
        kind: "MPEG audio file".to_string(),
        class: "fileTrack".to_string(),
        location: location.map(str::to_string),
    }
}

fn playlist(name: &str, tracks: Vec<RawTrack>) -> RawPlaylist {
    RawPlaylist {
        pid: "AAAAAAAAAAAAAAAA".to_string(),
        name: name.to_string(),
        tracks,
    }
}

#[test]
fn same_content_same_generation() {
    let music = Music::new();
    let path = music.file("a.mp3");
    let raw = [playlist("Y2", vec![track(1, Some(&path))])];
    let first = music.try_build(&raw, NOW).expect("first");
    let second = music.try_build(&raw, NOW + 3600).expect("second");
    assert_eq!(first.generation.len(), 16);
    assert_eq!(first.generation, second.generation);
}

#[test]
fn a_new_order_changes_it() {
    let music = Music::new();
    let a = track(1, Some(&music.file("a.mp3")));
    let b = track(2, Some(&music.file("b.mp3")));
    let before = music.generation(&[playlist("Y2", vec![a.clone(), b.clone()])]);
    let after = music.generation(&[playlist("Y2", vec![b, a])]);
    assert_ne!(before, after);
}

#[test]
fn a_new_file_changes_it() {
    let music = Music::new();
    let path = music.file("a.mp3");
    let raw = [playlist("Y2", vec![track(1, Some(&path))])];
    let before = music.generation(&raw);
    write(Path::new(&path), b"12345678");
    assert_ne!(before, music.generation(&raw));
}

#[test]
fn a_track_becoming_held_changes_it() {
    let music = Music::new();
    let path = music.file("a.mp3");
    let before = music.generation(&[playlist("Y2", vec![track(1, Some(&path))])]);
    let after = music.generation(&[playlist("Y2", vec![track(1, None)])]);
    assert_ne!(before, after);
    // another held track, with the same songs, is a change too
    assert_ne!(
        after,
        music.generation(&[playlist("Y2", vec![track(2, None)])])
    );
}

#[test]
fn a_new_name_changes_it() {
    let music = Music::new();
    let path = music.file("a.mp3");
    let before = music.generation(&[playlist("Y2", vec![track(1, Some(&path))])]);
    let after = music.generation(&[playlist("Y3", vec![track(1, Some(&path))])]);
    assert_ne!(before, after);
}

#[test]
fn five_of_forty_held_looks_broken() {
    let music = Music::new();
    let tracks = music.some_held(35, 5);
    assert_eq!(
        music.broken(&[playlist("Y2", tracks.clone())]),
        Some((5, 40))
    );
    // the held ones again in a second playlist count once
    let mut again = playlist("Again", tracks[35..].to_vec());
    again.pid = "BBBBBBBBBBBBBBBB".to_string();
    assert_eq!(
        music.broken(&[playlist("Y2", tracks), again]),
        Some((5, 40))
    );
}

#[test]
fn a_library_that_moved_looks_broken() {
    let music = Music::new();
    let tracks = (0..10)
        .map(|n| track(n, Some(&music.outside(&format!("{n}.mp3")))))
        .collect();
    assert_eq!(music.broken(&[playlist("Y2", tracks)]), Some((10, 10)));
}

#[test]
fn four_of_four_held_is_allowed() {
    let music = Music::new();
    let tracks = music.some_held(0, 4);
    assert_eq!(music.broken(&[playlist("Y2", tracks)]), None);
}

#[test]
fn five_of_fifty_held_is_allowed() {
    let music = Music::new();
    let tracks = music.some_held(45, 5);
    assert_eq!(music.broken(&[playlist("Y2", tracks)]), None);
}

#[test]
fn cloud_tracks_do_not_count() {
    let music = Music::new();
    let mut tracks = music.some_held(35, 5);
    tracks.extend((100..1100).map(|n| {
        let mut cloud = track(n, None);
        cloud.class = "sharedTrack".to_string();
        cloud
    }));
    assert_eq!(music.broken(&[playlist("Y2", tracks)]), Some((5, 40)));
}
