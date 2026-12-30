use ponticello_proto::ids::{make_id, parse_id, IdKind};

const INSTANCE: &str = "0a1b2c3d";
const PID: &str = "A1B2C3D4E5F60717";

#[test]
fn track_and_playlist_ids_have_their_own_prefix() {
    assert_eq!(
        make_id(IdKind::Track, INSTANCE, PID),
        "tr-0a1b2c3d-A1B2C3D4E5F60717"
    );
    assert_eq!(
        make_id(IdKind::Playlist, INSTANCE, PID),
        "pl-0a1b2c3d-A1B2C3D4E5F60717"
    );
}

#[test]
fn pid_is_written_in_upper_case() {
    assert_eq!(
        make_id(IdKind::Track, INSTANCE, "a1b2c3d4e5f60717"),
        "tr-0a1b2c3d-A1B2C3D4E5F60717"
    );
}

#[test]
fn parse_gives_the_pid_back() {
    let id = make_id(IdKind::Track, INSTANCE, PID);
    assert_eq!(
        parse_id(IdKind::Track, INSTANCE, &id),
        Some("A1B2C3D4E5F60717".to_string())
    );
}

#[test]
fn parse_refuses_the_wrong_kind() {
    let id = make_id(IdKind::Playlist, INSTANCE, PID);
    assert_eq!(parse_id(IdKind::Track, INSTANCE, &id), None);
}

#[test]
fn parse_refuses_another_instance() {
    let id = make_id(IdKind::Track, INSTANCE, PID);
    assert_eq!(parse_id(IdKind::Track, "ffffffff", &id), None);
}

#[test]
fn parse_refuses_anything_but_16_hex_digits() {
    for pid in [
        "",
        "A1B2C3D4E5F6071",
        "A1B2C3D4E5F607170",
        "A1B2C3D4E5F6071G",
        "../../../etc/pas",
    ] {
        let id = format!("tr-{INSTANCE}-{pid}");
        assert_eq!(parse_id(IdKind::Track, INSTANCE, &id), None, "pid {pid:?}");
    }
}
