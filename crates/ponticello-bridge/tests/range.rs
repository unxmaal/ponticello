use ponticello_bridge::range::{parse_range, Range};

const REV: &str = "100-7";
const SIZE: u64 = 100;

#[test]
fn no_header_is_whole() {
    assert!(matches!(parse_range(None, None, REV, SIZE), Range::Whole));
}

#[test]
fn from_an_offset() {
    assert!(matches!(
        parse_range(Some("bytes=40-"), None, REV, SIZE),
        Range::From(40)
    ));
}

#[test]
fn from_zero() {
    assert!(matches!(
        parse_range(Some("bytes=0-"), None, REV, SIZE),
        Range::From(0)
    ));
}

#[test]
fn at_or_past_the_end_is_bad() {
    assert!(matches!(
        parse_range(Some("bytes=100-"), None, REV, SIZE),
        Range::Bad
    ));
}

#[test]
fn other_forms_are_whole() {
    for header in [
        "bytes=0-10",
        "bytes=-5",
        "bytes=1-,5-",
        "lines=1-",
        "bytes=x-",
    ] {
        assert!(
            matches!(parse_range(Some(header), None, REV, SIZE), Range::Whole),
            "{header}"
        );
    }
}

#[test]
fn if_range_must_match() {
    assert!(matches!(
        parse_range(Some("bytes=40-"), Some("\"100-7\""), REV, SIZE),
        Range::From(40)
    ));
    assert!(matches!(
        parse_range(Some("bytes=40-"), Some("\"100-8\""), REV, SIZE),
        Range::Whole
    ));
}

#[test]
fn a_huge_number_is_whole() {
    assert!(matches!(
        parse_range(Some("bytes=99999999999999999999999-"), None, REV, SIZE),
        Range::Whole
    ));
}
