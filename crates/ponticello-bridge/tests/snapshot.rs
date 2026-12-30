use ponticello_bridge::config::RootConfig;
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::snapshot::{build, Snapshot, SnapshotError};
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::wire::{Absent, Song};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";
const NOW: i64 = 1_798_318_800;
const LIST: &str = "AAAAAAAAAAAAAAAA";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

fn roots_at(path: &Path) -> Roots {
    let config = RootConfig {
        path: path.to_path_buf(),
        volume_uuid: UUID.to_string(),
    };
    Roots::new(vec![config], Box::new(Fake))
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
        write(&self.root.join(name))
    }

    fn outside(&self, name: &str) -> String {
        write(&self.dir.path().join(name))
    }

    fn build(&self, raw: &[RawPlaylist]) -> Snapshot {
        build(raw, &roots_at(&self.root), INSTANCE, NOW).expect("snapshot")
    }
}

fn write(path: &Path) -> String {
    fs::write(path, b"1234567").expect("file");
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
        disc: 2,
        seconds: 1.6,
        size: 999,
        kind: "MPEG audio file".to_string(),
        class: "fileTrack".to_string(),
        location: location.map(str::to_string),
    }
}

fn playlist(pid: &str, tracks: Vec<RawTrack>) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_string(),
        name: "Y2 Sync".to_string(),
        tracks,
    }
}

fn id(n: u32) -> String {
    format!("tr-{INSTANCE}-{n:016X}")
}

fn list_id() -> String {
    format!("pl-{INSTANCE}-{LIST}")
}

fn absent(n: u32, reason: &str, position: u32) -> Absent {
    Absent {
        id: id(n),
        title: format!("Song {n}"),
        reason: reason.to_string(),
        position,
    }
}

fn entry_ids(snapshot: &Snapshot) -> Vec<String> {
    let entries = &snapshot.playlists[0].entry;
    entries.iter().map(|song| song.id.clone()).collect()
}

#[test]
fn a_good_track_becomes_a_song() {
    let music = Music::new();
    let path = music.file("one.mp3");
    let rev = roots_at(&music.root)
        .open(Path::new(&path))
        .expect("opens")
        .rev();
    let snapshot = music.build(&[playlist(LIST, vec![track(1, Some(&path))])]);
    assert_eq!(
        snapshot.playlists[0].entry,
        vec![Song {
            id: id(1),
            is_dir: false,
            title: "Song 1".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            display_album_artist: "Band".to_string(),
            track: 4,
            disc_number: 2,
            duration: 2,
            size: 7,
            suffix: "mp3".to_string(),
            content_type: "audio/mpeg".to_string(),
            ponticello_rev: Some(rev),
        }]
    );
    assert_eq!(snapshot.paths.get(&id(1)), Some(&PathBuf::from(&path)));
}

#[test]
fn order_and_repeats_are_kept() {
    let music = Music::new();
    let a = music.file("a.mp3");
    let b = music.file("b.mp3");
    let c = music.file("c.mp3");
    let members = vec![
        track(1, Some(&a)),
        track(2, Some(&b)),
        track(1, Some(&a)),
        track(3, Some(&c)),
    ];
    let snapshot = music.build(&[playlist(LIST, members)]);
    assert_eq!(entry_ids(&snapshot), vec![id(1), id(2), id(1), id(3)]);
}

#[test]
fn each_reason() {
    let music = Music::new();
    let mut cloud = track(1, None);
    cloud.class = "sharedTrack".to_string();
    let drm = music.outside("three.m4p");
    let unsupported = music.outside("four.aac");
    let outside = music.outside("five.mp3");
    let missing = music.root.join("six.mp3");
    let good = music.file("seven.mp3");
    let members = vec![
        cloud,
        track(2, None),
        track(3, Some(&drm)),
        track(4, Some(&unsupported)),
        track(5, Some(&outside)),
        track(6, missing.to_str()),
        track(7, Some(&good)),
    ];
    let snapshot = music.build(&[playlist(LIST, members)]);
    let (held, skipped) = &snapshot.absent[&list_id()];
    assert_eq!(
        held,
        &vec![
            absent(2, "noLocation", 1),
            absent(5, "outsideRoots", 4),
            absent(6, "unreadable", 5)
        ]
    );
    assert_eq!(
        skipped,
        &vec![
            absent(1, "notAFile", 0),
            absent(3, "drm", 2),
            absent(4, "unsupported", 3),
        ]
    );
    assert_eq!(entry_ids(&snapshot), vec![id(7)]);
    assert_eq!(snapshot.paths.keys().collect::<Vec<_>>(), vec![&id(7)]);
}

#[test]
fn positions_count_every_member() {
    let music = Music::new();
    let a = music.file("a.mp3");
    let b = music.file("b.mp3");
    let drm = music.file("c.m4p");
    let members = vec![
        track(1, Some(&a)),
        track(2, None),
        track(3, Some(&b)),
        track(4, Some(&drm)),
    ];
    let snapshot = music.build(&[playlist(LIST, members)]);
    let (held, skipped) = &snapshot.absent[&list_id()];
    assert_eq!(held, &vec![absent(2, "noLocation", 1)]);
    assert_eq!(skipped, &vec![absent(4, "drm", 3)]);
}

#[test]
fn suffix_case_does_not_matter() {
    let music = Music::new();
    let path = music.file("ONE.MP3");
    let snapshot = music.build(&[playlist(LIST, vec![track(1, Some(&path))])]);
    assert_eq!(entry_ids(&snapshot), vec![id(1)]);
    assert_eq!(snapshot.playlists[0].entry[0].suffix, "mp3");
}

#[test]
fn two_playlists_share_one_path() {
    let music = Music::new();
    let path = music.file("one.mp3");
    let snapshot = music.build(&[
        playlist(LIST, vec![track(1, Some(&path))]),
        playlist("BBBBBBBBBBBBBBBB", vec![track(1, Some(&path))]),
    ]);
    assert_eq!(snapshot.playlists.len(), 2);
    assert_eq!(snapshot.paths.len(), 1);
    assert_eq!(snapshot.paths.get(&id(1)), Some(&PathBuf::from(&path)));
}

#[test]
fn an_empty_playlist_is_fine() {
    let music = Music::new();
    let snapshot = music.build(&[playlist(LIST, Vec::new())]);
    assert_eq!(snapshot.instance, INSTANCE);
    assert_eq!(snapshot.generation.len(), 16);
    assert_eq!(snapshot.as_of, NOW);
    assert_eq!(snapshot.playlists.len(), 1);
    let only = &snapshot.playlists[0];
    assert_eq!(only.info.id, list_id());
    assert_eq!(only.info.name, "Y2 Sync");
    assert_eq!(only.info.created, "2026-12-26T21:00:00Z");
    assert_eq!(only.info.changed, "2026-12-26T21:00:00Z");
    assert!(only.entry.is_empty());
    assert_eq!(only.ponticello, None);
}

#[test]
fn unmounted_drive_is_an_error() {
    let music = Music::new();
    let gone = music.dir.path().join("gone");
    let raw = [playlist(LIST, vec![track(1, None)])];
    match build(&raw, &roots_at(&gone), INSTANCE, NOW) {
        Err(SnapshotError::Drive(error)) => assert_eq!(error, RootError::NotMounted(gone)),
        other => panic!("expected a drive error, got {other:?}"),
    }
}

#[test]
fn counts_and_duration_add_up() {
    let music = Music::new();
    let a = music.file("a.mp3");
    let b = music.file("b.mp3");
    let mut long = track(3, Some(&b));
    long.seconds = 2.5;
    let mut unseen = track(2, None);
    unseen.seconds = 100.0;
    let members = vec![track(1, Some(&a)), unseen, long];
    let snapshot = music.build(&[playlist(LIST, members)]);
    assert_eq!(snapshot.playlists[0].info.song_count, 2);
    assert_eq!(snapshot.playlists[0].info.duration, 5);
}
