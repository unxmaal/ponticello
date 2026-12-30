use ponticello_bridge::auth::check;
use ponticello_proto::hex::sha256_hex;
use std::collections::HashMap;

fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn right_hash() -> String {
    sha256_hex(b"secret")
}

#[test]
fn the_right_key_passes() {
    assert!(check(&params(&[("apiKey", "secret")]), &right_hash()).is_ok());
}

#[test]
fn a_wrong_key_is_44() {
    let err = check(&params(&[("apiKey", "nope")]), &right_hash()).expect_err("fails");
    assert_eq!(err.code, 44);
}

#[test]
fn no_key_is_10() {
    let err = check(&params(&[]), &right_hash()).expect_err("fails");
    assert_eq!(err.code, 10);
}

#[test]
fn user_and_password_is_42() {
    let err = check(&params(&[("u", "user"), ("p", "secret")]), &right_hash()).expect_err("fails");
    assert_eq!(err.code, 42);
}

#[test]
fn user_and_token_is_42() {
    let p = params(&[("u", "user"), ("t", "abc"), ("s", "def")]);
    let err = check(&p, &right_hash()).expect_err("fails");
    assert_eq!(err.code, 42);
}

#[test]
fn key_and_user_is_43() {
    let p = params(&[("apiKey", "secret"), ("u", "user")]);
    let err = check(&p, &right_hash()).expect_err("fails");
    assert_eq!(err.code, 43);
}

#[test]
fn an_empty_key_is_44() {
    let err = check(&params(&[("apiKey", "")]), &right_hash()).expect_err("fails");
    assert_eq!(err.code, 44);
}

#[test]
fn messages_do_not_repeat_the_key() {
    let err = check(&params(&[("apiKey", "hunter2")]), &right_hash()).expect_err("fails");
    assert!(!err.message.contains("hunter2"));
}
