use ponticello_bridge::pairing::{new_key, urls, Pairing};

#[test]
fn a_key_is_64_hex() {
    let key = new_key().expect("a key");
    assert_eq!(key.len(), 64);
    assert!(key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn two_keys_differ() {
    assert_ne!(new_key().expect("a key"), new_key().expect("a key"));
}

#[test]
fn urls_are_https_in_order() {
    let names = vec!["mac.local".to_string(), "10.0.0.5".to_string()];
    assert_eq!(
        urls(&names, 4747),
        vec![
            "https://mac.local:4747".to_string(),
            "https://10.0.0.5:4747".to_string(),
        ]
    );
}

#[test]
fn an_ipv6_address_gets_brackets() {
    let names = vec!["fd00::1".to_string()];
    assert_eq!(
        urls(&names, 4747),
        vec!["https://[fd00::1]:4747".to_string()]
    );
}

#[test]
fn json_round_trip() {
    let pairing = Pairing {
        version: 1,
        instance: "abcdef12".to_string(),
        urls: vec!["https://mac.local:4747".to_string()],
        ca_pem: "-----BEGIN CERTIFICATE-----".to_string(),
        api_key: "00".repeat(32),
        playlists: vec!["pl-abcdef12-0123456789ABCDEF".to_string()],
    };
    let text = serde_json::to_string(&pairing).expect("writes");
    let back: Pairing = serde_json::from_str(&text).expect("reads");
    assert_eq!(back, pairing);
}
