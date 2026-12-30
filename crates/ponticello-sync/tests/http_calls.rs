use std::fmt::Debug;

use ponticello_proto::envelope;
use ponticello_proto::wire::{Playlist, PlaylistInfo, Song};
use ponticello_sync::http::Http;
use ponticello_sync::model::SyncError;
use ponticello_sync::provider::Provider;
use ponticello_testkit::fault_server::{FaultServer, Reply};
use serde_json::{json, Value};

const KEY: &str = "5ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e70";

fn setup() -> (FaultServer, Http) {
    let server = FaultServer::start().unwrap();
    let http = Http::plain(&server.url(), KEY).unwrap();
    (server, http)
}

fn reply(status: u16, body: Vec<u8>) -> Reply {
    Reply::new(status)
        .header("Content-Length", &body.len().to_string())
        .body(body)
}

fn json_reply(value: &Value) -> Reply {
    reply(200, serde_json::to_vec(value).unwrap())
}

fn source<T: Debug>(result: Result<T, SyncError>) -> String {
    match result {
        Err(SyncError::Source(message)) => message,
        other => panic!("not a Source error: {other:?}"),
    }
}

fn info() -> PlaylistInfo {
    PlaylistInfo {
        id: "pl-x".to_owned(),
        name: "Y2 Sync".to_owned(),
        song_count: 1,
        duration: 61,
        created: "2026-12-26T21:05:56Z".to_owned(),
        changed: "2026-12-27T01:02:03Z".to_owned(),
    }
}

fn playlist() -> Playlist {
    let song = Song {
        id: "tr-y".to_owned(),
        is_dir: false,
        title: "One".to_owned(),
        artist: "A".to_owned(),
        album: "X".to_owned(),
        display_album_artist: "B".to_owned(),
        track: 2,
        disc_number: 1,
        duration: 61,
        size: 12345,
        suffix: "mp3".to_owned(),
        content_type: "audio/mpeg".to_owned(),
        ponticello_rev: Some("12345-7".to_owned()),
    };
    Playlist {
        info: info(),
        entry: vec![song],
        ponticello: None,
    }
}

fn playlist_reply() -> Value {
    envelope::ok(Some("playlist"), serde_json::to_value(playlist()).unwrap())
}

// A good playlist reply, padded past the limit, so only its size is wrong.
fn huge_reply() -> Reply {
    let mut body = serde_json::to_vec(&playlist_reply()).unwrap();
    body.resize(32 * 1024 * 1024 + 1, b' ');
    reply(200, body)
}

#[test]
fn the_key_is_in_the_body_not_the_url() {
    let (server, http) = setup();
    server.push(json_reply(&envelope::ok(None, Value::Null)));
    http.ping().unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/rest/ping");
    assert!(!requests[0].path.contains('?'));
    let body = String::from_utf8(requests[0].body.clone()).unwrap();
    let fields: Vec<&str> = body.split('&').collect();
    let key = format!("apiKey={KEY}");
    for field in [key.as_str(), "f=json", "v=1.16.1", "c=ponticello"] {
        assert!(fields.contains(&field), "no {field}");
    }
}

#[test]
fn an_error_reply_is_an_error() {
    let (server, http) = setup();
    server.push(json_reply(&envelope::failed(44, "Wrong API key")));
    let got = http.ping();
    assert!(matches!(got, Err(SyncError::RefusedKey)), "{got:?}");
}

#[test]
fn html_is_an_error() {
    let (server, http) = setup();
    server.push(reply(200, b"<html>".to_vec()));
    source(http.ping());
}

#[test]
fn a_redirect_is_not_followed() {
    let (server, http) = setup();
    server.push(reply(302, Vec::new()).header("Location", "/elsewhere"));
    server.push(json_reply(&envelope::ok(None, Value::Null)));
    source(http.ping());
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn status_500_is_an_error() {
    let (server, http) = setup();
    // The body is a good reply, so only the status is wrong.
    let body = serde_json::to_vec(&envelope::ok(None, Value::Null)).unwrap();
    server.push(reply(500, body));
    source(http.ping());
}

#[test]
fn a_huge_reply_is_refused() {
    let (server, http) = setup();
    server.push(huge_reply());
    source(http.playlist("pl-x"));
}

#[test]
fn playlists_and_playlist_parse() {
    let (server, http) = setup();
    server.push(json_reply(&envelope::ok(
        Some("playlists"),
        json!({ "playlist": [info()] }),
    )));
    server.push(json_reply(&playlist_reply()));
    assert_eq!(http.playlists().unwrap(), vec![info()]);
    assert_eq!(http.playlist("pl-x").unwrap(), playlist());
    let requests = server.requests();
    assert_eq!(requests[0].path, "/rest/getPlaylists");
    assert_eq!(requests[1].path, "/rest/getPlaylist");
    let body = String::from_utf8(requests[1].body.clone()).unwrap();
    assert!(body.split('&').any(|field| field == "id=pl-x"));
}

#[test]
fn errors_do_not_show_the_key() {
    let (server, http) = setup();
    let echo = format!("<html>{KEY}");
    let mut wrong_type = playlist_reply();
    wrong_type["subsonic-response"]["playlist"]["songCount"] = json!(KEY);

    server.push(json_reply(&envelope::failed(44, &format!("bad key {KEY}"))));
    server.push(reply(200, echo.clone().into_bytes()));
    server.push(reply(302, Vec::new()).header("Location", &format!("/x?apiKey={KEY}")));
    server.push(reply(500, echo.into_bytes()));
    server.push(json_reply(&wrong_type));
    server.push(huge_reply());

    let got = http.ping();
    assert!(matches!(got, Err(SyncError::RefusedKey)), "{got:?}");
    let messages = [
        source(http.ping()),
        source(http.ping()),
        source(http.ping()),
        source(http.playlist("pl-x")),
        source(http.playlist("pl-x")),
    ];
    for message in messages {
        assert!(!message.contains(KEY), "{message}");
    }
}
