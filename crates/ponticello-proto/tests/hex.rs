use ponticello_proto::hex::{hex, sha256_hex};

#[test]
fn hex_is_lower_case_and_padded() {
    assert_eq!(hex(&[0, 10, 255]), "000aff");
}

#[test]
fn hex_of_nothing_is_empty() {
    assert_eq!(hex(&[]), "");
}

#[test]
fn sha256_matches_a_known_value() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
