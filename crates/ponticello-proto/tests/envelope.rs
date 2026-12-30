use ponticello_proto::envelope::{failed, ok};
use ponticello_proto::wire::{Playlist, PlaylistInfo, Song};
use serde_json::{json, Value};

fn frame() -> Value {
    json!({"subsonic-response": {
        "status": "ok",
        "version": "1.16.1",
        "type": "ponticello",
        "serverVersion": "0.1.0",
        "openSubsonic": true
    }})
}

fn song(rev: Option<&str>) -> Song {
    Song {
        id: "a".into(),
        is_dir: false,
        title: "b".into(),
        artist: "c".into(),
        album: "d".into(),
        display_album_artist: "e".into(),
        track: 1,
        disc_number: 2,
        duration: 3,
        size: 4,
        suffix: "mp3".into(),
        content_type: "audio/mpeg".into(),
        ponticello_rev: rev.map(String::from),
    }
}

#[test]
fn ok_without_a_payload_is_the_bare_frame() {
    assert_eq!(ok(None, Value::Null), frame());
}

#[test]
fn ok_puts_the_payload_under_its_key() {
    let v = ok(Some("playlist"), json!({"id": "x"}));
    assert_eq!(
        v.pointer("/subsonic-response/playlist/id"),
        Some(&json!("x"))
    );
    assert_eq!(v.pointer("/subsonic-response/status"), Some(&json!("ok")));
}

#[test]
fn failed_has_code_and_message() {
    let v = failed(44, "wrong API key");
    assert_eq!(
        v.pointer("/subsonic-response/status"),
        Some(&json!("failed"))
    );
    assert_eq!(v.pointer("/subsonic-response/error/code"), Some(&json!(44)));
    assert_eq!(
        v.pointer("/subsonic-response/error/message"),
        Some(&json!("wrong API key"))
    );
    assert_eq!(
        v.pointer("/subsonic-response/openSubsonic"),
        Some(&json!(true))
    );
}

#[test]
fn song_uses_camel_case_and_leaves_out_none() {
    let v = serde_json::to_value(song(None)).unwrap();
    for key in ["isDir", "discNumber", "contentType", "displayAlbumArtist"] {
        assert!(v.get(key).is_some(), "missing {key}");
    }
    assert!(v.get("ponticelloRev").is_none());
}

#[test]
fn playlist_is_flat() {
    let p = Playlist {
        info: PlaylistInfo {
            id: "pl-1".into(),
            name: "Main".into(),
            song_count: 0,
            duration: 0,
            created: "2026-12-26T21:05:56Z".into(),
            changed: "2026-12-26T21:05:56Z".into(),
        },
        entry: vec![],
        ponticello: None,
    };
    let v = serde_json::to_value(p).unwrap();
    assert_eq!(v.get("name"), Some(&json!("Main")));
    assert!(v.get("entry").is_some());
    assert!(v.get("info").is_none());
}

#[test]
fn song_reads_with_only_id_and_title() {
    let s: Song = serde_json::from_str(r#"{"id":"a","title":"b"}"#).unwrap();
    assert_eq!(s.size, 0);
    assert_eq!(s.album, "");
}
