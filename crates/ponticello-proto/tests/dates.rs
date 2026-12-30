use ponticello_proto::dates::iso;

#[test]
fn zero_is_1970() {
    assert_eq!(iso(0), "1970-01-01T00:00:00Z");
}

#[test]
fn a_known_second() {
    assert_eq!(iso(1798318800), "2026-12-26T21:00:00Z");
}

#[test]
fn out_of_range_does_not_panic() {
    assert_eq!(iso(i64::MAX), "1970-01-01T00:00:00Z");
}
