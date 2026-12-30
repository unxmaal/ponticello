use ponticello_bridge::config::RootConfig;
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::snapshot::build;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::wire::Absent;
use std::fs;
use std::path::Path;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const INSTANCE: &str = "0a1b2c3d";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

#[test]
fn a_song_outside_the_roots_is_held() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("Music");
    fs::create_dir(&root).expect("root");
    let beside = dir.path().join("one.mp3");
    fs::write(&beside, b"1234567").expect("file");
    let config = RootConfig {
        path: root,
        volume_uuid: UUID.to_string(),
    };
    let roots = Roots::new(vec![config], Box::new(Fake));
    let raw = [RawPlaylist {
        pid: "AAAAAAAAAAAAAAAA".to_string(),
        name: "Y2 Sync".to_string(),
        tracks: vec![RawTrack {
            pid: "1111111111111111".to_string(),
            name: "One".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            album_artist: "Band".to_string(),
            track: 1,
            disc: 1,
            seconds: 1.0,
            size: 7,
            kind: "MPEG audio file".to_string(),
            class: "fileTrack".to_string(),
            location: beside.to_str().map(str::to_string),
        }],
    }];
    let snapshot = build(&raw, &roots, INSTANCE, 1_798_318_800).expect("snapshot");
    let (held, skipped) = &snapshot.absent[&format!("pl-{INSTANCE}-AAAAAAAAAAAAAAAA")];
    assert_eq!(
        held,
        &vec![Absent {
            id: format!("tr-{INSTANCE}-1111111111111111"),
            title: "One".to_string(),
            reason: "outsideRoots".to_string(),
            position: 0,
        }]
    );
    assert_eq!(skipped, &Vec::<Absent>::new());
}
