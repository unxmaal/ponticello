use ponticello_proto::envelope::{failed, ok, open, ReplyError};
use ponticello_proto::wire::Song;
use serde_json::{json, Value};

fn bytes(value: Value) -> Vec<u8> {
    serde_json::to_vec(&value).expect("json writes")
}

#[test]
fn opens_a_payload() {
    let body = bytes(ok(Some("song"), json!({"id": "a", "title": "b"})));
    let song: Song = open(&body, Some("song")).ok().expect("opens");
    assert_eq!(song.id, "a");
}

#[test]
fn error_reply_is_an_api_error() {
    let body = bytes(failed(70, "gone"));
    match open::<Song>(&body, Some("song")) {
        Err(ReplyError::Api(e)) => {
            assert_eq!(e.code, 70);
            assert_eq!(e.message, "gone");
        }
        _ => panic!("expected an API error"),
    }
}

#[test]
fn missing_key_is_malformed() {
    let body = bytes(ok(Some("song"), json!({"id": "a", "title": "b"})));
    assert!(matches!(
        open::<Song>(&body, Some("playlist")),
        Err(ReplyError::Malformed(_))
    ));
}

#[test]
fn not_json_is_malformed() {
    assert!(matches!(
        open::<Song>(b"<html>", Some("song")),
        Err(ReplyError::Malformed(_))
    ));
}

#[test]
fn no_frame_is_malformed() {
    assert!(matches!(
        open::<Song>(b"{}", Some("song")),
        Err(ReplyError::Malformed(_))
    ));
}

#[test]
fn failed_without_an_error_is_malformed() {
    let body = bytes(json!({"subsonic-response": {"status": "failed"}}));
    assert!(matches!(
        open::<Song>(&body, Some("song")),
        Err(ReplyError::Malformed(_))
    ));
}

#[test]
fn no_key_opens_as_unit() {
    let body = bytes(ok(None, Value::Null));
    open::<()>(&body, None).ok().expect("opens");
}
