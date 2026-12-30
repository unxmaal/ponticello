use std::collections::BTreeSet;

use ponticello_proto::hex::sha256_hex;
use ponticello_sync::names::playlist_path;

const ID: &str = "pl-0123abcd-AAAAAAAAAAAAAAAA";

fn taken(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

fn mark() -> String {
    sha256_hex(ID.as_bytes())[..8].to_string()
}

#[test]
fn usual_shape() {
    assert_eq!(
        playlist_path(ID, "Y2 Sync", &BTreeSet::new()),
        "Playlists/Y2 Sync.m3u8"
    );
}

#[test]
fn a_taken_name_gets_a_mark() {
    let t = taken(&["Playlists/Y2 Sync.m3u8"]);
    assert_eq!(
        playlist_path(ID, "Y2 Sync", &t),
        format!("Playlists/Y2 Sync ~{}.m3u8", mark())
    );
}

#[test]
fn taken_ignores_case() {
    let t = taken(&["playlists/y2 SYNC.m3u8"]);
    assert_eq!(
        playlist_path(ID, "Y2 Sync", &t),
        format!("Playlists/Y2 Sync ~{}.m3u8", mark())
    );
}

#[test]
fn a_slash_is_cleaned() {
    assert_eq!(
        playlist_path(ID, "a/b", &BTreeSet::new()),
        "Playlists/a_b.m3u8"
    );
}

#[test]
fn a_long_name_is_cut() {
    let long = "a".repeat(300);
    let plain = playlist_path(ID, &long, &BTreeSet::new());
    let name = plain.strip_prefix("Playlists/").expect("folder");
    assert!(name.ends_with(".m3u8"));
    assert!(name.len() <= 120, "got {} bytes", name.len());

    let t = taken(&[&plain]);
    let marked = playlist_path(ID, &long, &t);
    let name = marked.strip_prefix("Playlists/").expect("folder");
    assert!(name.ends_with(&format!(" ~{}.m3u8", mark())));
    assert!(name.len() <= 120, "got {} bytes", name.len());
}
