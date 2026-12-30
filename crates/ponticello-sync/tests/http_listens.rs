use std::fmt::Debug;

use ponticello_proto::envelope;
use ponticello_proto::listen::{End, Listen, Receipt};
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

fn reply(value: &Value) -> Reply {
    let body = serde_json::to_vec(value).unwrap();
    Reply::new(200)
        .header("Content-Length", &body.len().to_string())
        .body(body)
}

fn receipt() -> Receipt {
    Receipt {
        stored: vec!["a".repeat(32), "b".repeat(32)],
        refused: vec!["c".repeat(32)],
    }
}

fn receipt_reply() -> Reply {
    reply(&envelope::ok(
        Some("listens"),
        serde_json::to_value(receipt()).unwrap(),
    ))
}

fn listens(count: usize) -> Vec<Listen> {
    (0..count)
        .map(|n| Listen {
            id: format!("{n:032x}"),
            track: "tr-0123abcd-1111111111111111".to_owned(),
            started: 1_800_000_000,
            ended: 1_800_000_061,
            duration_ms: 61_000,
            left_at_ms: 15_000,
            end: End::Next,
        })
        .collect()
}

fn source<T: Debug>(result: Result<T, SyncError>) -> String {
    match result {
        Err(SyncError::Source(message)) => message,
        other => panic!("not a Source error: {other:?}"),
    }
}

// The value of one field of an urlencoded form.
fn field(body: &[u8], name: &str) -> String {
    let body = std::str::from_utf8(body).unwrap();
    let start = format!("{name}=");
    let raw = body
        .split('&')
        .find_map(|field| field.strip_prefix(&start))
        .unwrap();
    let mut bytes = raw.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            other => other,
        });
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn they_go_in_the_body() {
    let (server, http) = setup();
    server.push(receipt_reply());
    let sent = listens(25);
    http.send_listens(&sent).unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/rest/ponticelloListens");
    assert!(!requests[0].path.contains('?'));
    let got: Vec<Listen> = serde_json::from_str(&field(&requests[0].body, "listens")).unwrap();
    assert_eq!(got, sent);
    assert_eq!(field(&requests[0].body, "apiKey"), KEY);
}

#[test]
fn the_receipt_is_read() {
    let (server, http) = setup();
    server.push(receipt_reply());
    assert_eq!(http.send_listens(&listens(3)).unwrap(), receipt());
}

#[test]
fn an_error_frame_is_an_error() {
    let (server, http) = setup();
    server.push(reply(&envelope::failed(0, &format!("no room, key {KEY}"))));
    let message = source(http.send_listens(&listens(1)));
    assert!(message.contains("no room"), "{message}");
    assert!(!message.contains(KEY), "{message}");
}

#[test]
fn a_break_is_an_error_not_a_receipt() {
    let (server, http) = setup();
    let value = envelope::ok(Some("listens"), json!(receipt()));
    let body = serde_json::to_vec(&value).unwrap();
    // Every byte of the reply arrives but the length promised more.
    let promised = body.len() + 10;
    server.push(
        Reply::new(200)
            .header("Content-Length", &promised.to_string())
            .body(body),
    );
    let got = http.send_listens(&listens(1));
    assert!(matches!(got, Err(SyncError::Unreachable(_))), "{got:?}");
}

#[test]
fn twenty_six_are_refused() {
    let (server, http) = setup();
    server.push(receipt_reply());
    source(http.send_listens(&listens(26)));
    assert!(server.requests().is_empty());
}
