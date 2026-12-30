use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_testkit::fake_provider::FakeProvider;

const BYTES: &[u8] = b"0123456789";

fn provider() -> FakeProvider {
    let mut files = BTreeMap::new();
    files.insert("tr-a".to_string(), BYTES.to_vec());
    FakeProvider::new(Vec::new(), files)
}

fn track() -> TrackInfo {
    TrackInfo {
        id: "tr-a".into(),
        rev: "10-20".into(),
        title: "Title".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 60,
        size: BYTES.len() as u64,
        suffix: "mp3".into(),
    }
}

#[test]
fn cancel_already_set_gives_cancelled_and_no_part_file() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let cancel = AtomicBool::new(true);

    let result = provider().download(&track(), &part, &cancel, &mut |_| {});

    assert_eq!(result, Err(SyncError::Cancelled));
    assert!(!part.exists());
}

#[test]
fn cancel_set_by_progress_gives_cancelled_with_first_half_only() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let cancel = AtomicBool::new(false);

    let result = provider().download(&track(), &part, &cancel, &mut |_| {
        cancel.store(true, Ordering::SeqCst);
    });

    assert_eq!(result, Err(SyncError::Cancelled));
    assert_eq!(std::fs::read(&part).unwrap(), &BYTES[..BYTES.len() / 2]);
}
