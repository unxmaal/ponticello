use ponticello_bridge::config::parse_config;
use std::path::PathBuf;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn file(instance: &str, listen: &str, playlists: &str, key: &str, root: &str) -> String {
    format!(
        r#"instance = "{instance}"
listen = "{listen}"
names = ["mac.local"]
playlists = {playlists}
api_key_sha256 = "{key}"

[[roots]]
path = "{root}"
volume_uuid = "ABCD-1234"
"#
    )
}

fn good() -> String {
    file(
        "0a1b2c3d",
        "10.0.0.5:4747",
        r#"["AAAAAAAAAAAAAAAA"]"#,
        KEY,
        "/Volumes/MUSIC/Music",
    )
}

#[test]
fn a_full_file_parses() {
    let text = r#"instance = "0a1b2c3d"
listen = "10.0.0.5:4747"
names = ["mac.local", "10.0.0.5"]
playlists = ["AAAAAAAAAAAAAAAA", "BBBBBBBBBBBBBBBB"]
api_key_sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
launch_music = true
write_history = true

[[roots]]
path = "/Volumes/MUSIC/Music"
volume_uuid = "ABCD-1234"

[[roots]]
path = "/Volumes/MUSIC/Music/albums"
volume_uuid = "EF01-2345"
"#;
    let c = parse_config(text).expect("parses");
    assert_eq!(c.instance, "0a1b2c3d");
    assert_eq!(c.listen, "10.0.0.5:4747");
    assert_eq!(c.names, vec!["mac.local", "10.0.0.5"]);
    assert_eq!(c.playlists, vec!["AAAAAAAAAAAAAAAA", "BBBBBBBBBBBBBBBB"]);
    assert_eq!(c.api_key_sha256, KEY);
    assert!(c.launch_music);
    assert!(c.write_history);
    assert_eq!(c.roots.len(), 2);
    assert_eq!(c.roots[0].path, PathBuf::from("/Volumes/MUSIC/Music"));
    assert_eq!(c.roots[0].volume_uuid, "ABCD-1234");
    assert_eq!(
        c.roots[1].path,
        PathBuf::from("/Volumes/MUSIC/Music/albums")
    );
    assert_eq!(c.roots[1].volume_uuid, "EF01-2345");
}

#[test]
fn launch_music_defaults_to_false() {
    let c = parse_config(&good()).expect("parses");
    assert!(!c.launch_music);
}

#[test]
fn write_history_defaults_to_false() {
    let c = parse_config(&good()).expect("parses");
    assert!(!c.write_history);
}

#[test]
fn unknown_field_is_refused() {
    let text = format!("rot = 1\n{}", good());
    let err = parse_config(&text).unwrap_err();
    assert!(err.contains("rot"), "{err}");
}

#[test]
fn listen_must_be_one_address() {
    for listen in ["0.0.0.0:4747", "[::]:4747", "mac.local:4747", "10.0.0.5"] {
        let text = file(
            "0a1b2c3d",
            listen,
            r#"["AAAAAAAAAAAAAAAA"]"#,
            KEY,
            "/Volumes/MUSIC/Music",
        );
        assert!(parse_config(&text).is_err(), "{listen} must be refused");
    }
    for listen in ["10.0.0.5:4747", "127.0.0.1:0"] {
        let text = file(
            "0a1b2c3d",
            listen,
            r#"["AAAAAAAAAAAAAAAA"]"#,
            KEY,
            "/Volumes/MUSIC/Music",
        );
        assert!(parse_config(&text).is_ok(), "{listen} must be accepted");
    }
}

#[test]
fn instance_must_be_8_hex() {
    for instance in ["0A1B2C3D", "123", ""] {
        let text = file(
            instance,
            "10.0.0.5:4747",
            r#"["AAAAAAAAAAAAAAAA"]"#,
            KEY,
            "/Volumes/MUSIC/Music",
        );
        assert!(parse_config(&text).is_err(), "{instance:?} must be refused");
    }
}

#[test]
fn a_root_must_be_absolute() {
    let text = file(
        "0a1b2c3d",
        "10.0.0.5:4747",
        r#"["AAAAAAAAAAAAAAAA"]"#,
        KEY,
        "Music",
    );
    assert!(parse_config(&text).is_err());
}

#[test]
fn root_slash_is_refused() {
    let text = file(
        "0a1b2c3d",
        "10.0.0.5:4747",
        r#"["AAAAAAAAAAAAAAAA"]"#,
        KEY,
        "/",
    );
    assert!(parse_config(&text).is_err());
}

#[test]
fn no_playlists_is_refused() {
    let text = file(
        "0a1b2c3d",
        "10.0.0.5:4747",
        "[]",
        KEY,
        "/Volumes/MUSIC/Music",
    );
    assert!(parse_config(&text).is_err());
}

#[test]
fn key_hash_must_be_64_hex() {
    let key = "a".repeat(63);
    let text = file(
        "0a1b2c3d",
        "10.0.0.5:4747",
        r#"["AAAAAAAAAAAAAAAA"]"#,
        &key,
        "/Volumes/MUSIC/Music",
    );
    assert!(parse_config(&text).is_err());
}
