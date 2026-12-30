use std::fs;
use std::os::unix::fs::symlink;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::files::{fingerprint, inside, write_atomic};
use ponticello_sync::model::SyncError;

fn print(bytes: &[u8]) -> (u64, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, bytes).unwrap();
    fingerprint(&path).unwrap()
}

fn changed(len: usize, at: usize) -> bool {
    let before = vec![0u8; len];
    let mut after = before.clone();
    after[at] = 1;
    print(&before).1 != print(&after).1
}

#[test]
fn write_makes_folders_and_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b/c.txt");
    write_atomic(&path, b"first").unwrap();
    write_atomic(&path, b"second").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second");
    let names: Vec<_> = fs::read_dir(dir.path().join("a/b"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, vec!["c.txt"]);
}

#[test]
fn a_small_file_is_hashed_whole() {
    let mut whole = 3u64.to_le_bytes().to_vec();
    whole.extend_from_slice(b"abc");
    assert_eq!(print(b"abc"), (3, sha256_hex(&whole)));
}

#[test]
fn a_change_in_the_first_part_shows() {
    assert!(changed(300_000, 65_535));
}

#[test]
fn a_change_in_the_last_part_shows() {
    assert!(changed(300_000, 300_000 - 65_536));
}

#[test]
fn a_change_in_size_shows() {
    let (size, hash) = print(&vec![0u8; 300_000]);
    let (longer_size, longer_hash) = print(&vec![0u8; 300_001]);
    assert_eq!((size, longer_size), (300_000, 300_001));
    assert_ne!(hash, longer_hash);
}

#[test]
fn exactly_131072_bytes_is_hashed_whole() {
    assert!(changed(131_072, 65_536));
}

#[test]
fn inside_accepts_a_plain_path() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        inside(dir.path(), "Music/a.mp3").unwrap(),
        dir.path().join("Music/a.mp3")
    );
}

#[test]
fn inside_refuses_escapes() {
    let dir = tempfile::tempdir().unwrap();
    for rel in ["../a", "/etc/passwd", "a/../../b", "", "a/./b"] {
        assert!(
            matches!(inside(dir.path(), rel), Err(SyncError::Storage(_))),
            "{rel:?}"
        );
    }
}

#[test]
fn inside_refuses_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    symlink(other.path(), dir.path().join("Music")).unwrap();
    assert!(matches!(
        inside(dir.path(), "Music/a.mp3"),
        Err(SyncError::Storage(_))
    ));
}
