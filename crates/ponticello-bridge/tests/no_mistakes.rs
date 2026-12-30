use ponticello_bridge::config::{parse_config, Config, RootConfig};
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::snapshot::{build, SnapshotError};
use ponticello_bridge::volumes::Volumes;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const UUID: &str = "11111111-2222-3333-4444-555555555555";
const OTHER: &str = "99999999-8888-7777-6666-555555555555";
const ROOT_TABLE: &str =
    "\n[[roots]]\npath = \"/Volumes/MUSIC/Music\"\nvolume_uuid = \"ABCD-1234\"\n";

fn parse(playlists: &str, above: &str, tables: &str) -> Result<Config, String> {
    parse_config(&format!(
        r#"instance = "0a1b2c3d"
listen = "10.0.0.5:4747"
names = ["mac.local"]
playlists = ["{playlists}"]
api_key_sha256 = "{KEY}"
{above}
{tables}"#
    ))
}

#[test]
fn no_roots_is_refused() {
    assert!(parse("AAAAAAAAAAAAAAAA", "roots = []", "").is_err());
}

#[test]
fn a_playlist_must_be_a_pid() {
    assert!(parse("Main", "", ROOT_TABLE).is_err());
    assert!(parse("AAAAAAAAAAAAAAA", "", ROOT_TABLE).is_err());
    assert!(parse("aaaaaaaaaaaaaaaa", "", ROOT_TABLE).is_err());
    assert!(parse("0123456789ABCDEF", "", ROOT_TABLE).is_ok());
}

struct Pulled {
    calls: AtomicUsize,
}

impl Volumes for Pulled {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        let first = self.calls.fetch_add(1, Ordering::SeqCst) == 0;
        Ok(if first { UUID } else { OTHER }.to_string())
    }
}

#[test]
fn a_drive_lost_on_the_way_is_an_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("one.mp3");
    fs::write(&file, b"1234567").expect("file");
    let root = RootConfig {
        path: dir.path().to_path_buf(),
        volume_uuid: UUID.to_string(),
    };
    let volumes = Pulled {
        calls: AtomicUsize::new(0),
    };
    let roots = Roots::new(vec![root], Box::new(volumes));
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
            location: file.to_str().map(str::to_string),
        }],
    }];
    let result = build(&raw, &roots, "0a1b2c3d", 1_798_318_800);
    assert!(matches!(
        result,
        Err(SnapshotError::Drive(RootError::WrongVolume(_)))
    ));
}
