use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::AtomicBool;

use ponticello_proto::listen::{End, Listen};
use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_testkit::fake_provider::FakeProvider;

const BYTES: &[u8] = b"0123456789";

fn playlist(name: &str, generation: &str, song: &str) -> Playlist {
    Playlist {
        info: PlaylistInfo {
            id: "pl-x".into(),
            name: name.into(),
            song_count: 1,
            duration: 3,
            created: "2026-01-01T00:00:00Z".into(),
            changed: "2026-01-02T00:00:00Z".into(),
        },
        entry: vec![Song {
            id: song.into(),
            is_dir: false,
            title: "Title".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            display_album_artist: "Artist".into(),
            track: 1,
            disc_number: 1,
            duration: 3,
            size: 10,
            suffix: "mp3".into(),
            content_type: "audio/mpeg".into(),
            ponticello_rev: Some("10-1".into()),
        }],
        ponticello: Some(SnapshotInfo {
            generation: generation.into(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 0,
        }),
    }
}

fn old() -> Playlist {
    playlist("Old", "g1", "tr-y")
}

fn provider() -> FakeProvider {
    FakeProvider::new(
        vec![old()],
        BTreeMap::from([("tr-y".to_string(), BYTES.to_vec())]),
    )
}

fn track() -> TrackInfo {
    TrackInfo {
        id: "tr-y".into(),
        rev: "10-1".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: "Artist".into(),
        track: 1,
        disc: 1,
        seconds: 3,
        size: 10,
        suffix: "mp3".into(),
    }
}

// The result, what the part file holds, and the last progress.
fn download(fake: &FakeProvider) -> (Result<(), SyncError>, Vec<u8>, Option<u64>) {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("part");
    let mut seen = None;
    let result = fake.download(&track(), &part, &AtomicBool::new(false), &mut |n| {
        seen = Some(n)
    });
    (result, fs::read(&part).unwrap_or_default(), seen)
}

fn listen(id: &str) -> Listen {
    Listen {
        id: id.into(),
        track: "tr-y".into(),
        started: 100,
        ended: 103,
        duration_ms: 3000,
        left_at_ms: 3000,
        end: End::Finished,
    }
}

#[test]
fn it_serves_what_it_was_given() {
    let fake = provider();
    assert_eq!(fake.playlists().unwrap(), vec![old().info]);
    assert_eq!(fake.playlist("pl-x").unwrap(), old());
    let (result, bytes, progress) = download(&fake);
    assert_eq!(result, Ok(()));
    assert_eq!(bytes, BYTES);
    assert_eq!(progress, Some(10));
}

#[test]
fn it_logs_calls() {
    let fake = provider();
    fake.ping().unwrap();
    fake.playlists().unwrap();
    fake.playlist("pl-x").unwrap();
    download(&fake).0.unwrap();
    assert_eq!(
        fake.log(),
        ["ping", "playlists", "playlist pl-x", "download tr-y"]
    );
}

#[test]
fn a_download_can_fail_once() {
    let fake = provider();
    fake.fail_download("tr-y", 1);
    assert!(matches!(download(&fake).0, Err(SyncError::Source(_))));
    let (result, bytes, _) = download(&fake);
    assert_eq!(result, Ok(()));
    assert_eq!(bytes, BYTES);
}

#[test]
fn a_download_can_stop_halfway() {
    let fake = provider();
    fake.cut_download("tr-y");
    let (result, bytes, progress) = download(&fake);
    assert!(matches!(result, Err(SyncError::Source(_))));
    assert_eq!(bytes, b"01234");
    assert_eq!(progress, Some(5));
}

#[test]
fn the_playlist_can_change_between_calls() {
    let fake = provider();
    let new = playlist("New", "g2", "tr-z");
    fake.then(vec![new.clone()]);
    assert_eq!(fake.playlists().unwrap(), vec![old().info]);
    assert_eq!(fake.playlist("pl-x").unwrap(), old());
    assert_eq!(fake.playlist("pl-x").unwrap(), old());
    assert_eq!(fake.playlists().unwrap(), vec![new.info.clone()]);
    assert_eq!(fake.playlist("pl-x").unwrap(), new);
    assert_eq!(fake.playlists().unwrap(), vec![new.info.clone()]);
}

#[test]
fn it_takes_listens() {
    let fake = provider();
    let two = [listen("l1"), listen("l2")];
    let receipt = fake.send_listens(&two).unwrap();
    assert_eq!(receipt.stored, ["l1", "l2"]);
    assert!(receipt.refused.is_empty());
    assert_eq!(fake.listens(), two);
    assert_eq!(fake.log(), ["listens 2"]);

    fake.fail_listens(1);
    let third = [listen("l3")];
    assert!(matches!(
        fake.send_listens(&third),
        Err(SyncError::Source(_))
    ));
    assert_eq!(fake.listens(), two);
    assert_eq!(fake.send_listens(&third).unwrap().stored, ["l3"]);

    fake.refuse_listen("l4");
    let receipt = fake.send_listens(&[listen("l4"), listen("l5")]).unwrap();
    assert_eq!(receipt.stored, ["l5"]);
    assert_eq!(receipt.refused, ["l4"]);
    assert_eq!(
        fake.listens(),
        [listen("l1"), listen("l2"), listen("l3"), listen("l5")]
    );
}
