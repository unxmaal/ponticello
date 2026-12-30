use ponticello_rules::matches::{in_the_last, number, text};
use ponticello_rules::rule::{NumberOp, TextOp, Unit};

const NOW: i64 = 1_000_000_000;

#[test]
fn text_ignores_case() {
    assert!(text(&TextOp::Is, "ROCK", "rock"));
    assert!(!text(&TextOp::IsNot, "ROCK", "rock"));
    assert!(text(&TextOp::Contains, "ROCK", "rock"));
    assert!(!text(&TextOp::DoesNotContain, "ROCK", "rock"));
    assert!(text(&TextOp::StartsWith, "ROCK", "rock"));
    assert!(text(&TextOp::EndsWith, "ROCK", "rock"));
}

#[test]
fn an_empty_text_contains_nothing() {
    assert!(!text(&TextOp::Contains, "", "x"));
    assert!(text(&TextOp::DoesNotContain, "", "x"));
}

#[test]
fn numbers_compare() {
    assert!(number(&NumberOp::Is, 80, 80));
    assert!(!number(&NumberOp::IsNot, 80, 80));
    assert!(!number(&NumberOp::Greater, 80, 80));
    assert!(!number(&NumberOp::Less, 80, 80));
    assert!(!number(&NumberOp::Is, 80, 60));
    assert!(number(&NumberOp::IsNot, 80, 60));
    assert!(number(&NumberOp::Greater, 80, 60));
    assert!(!number(&NumberOp::Less, 80, 60));
}

#[test]
fn inside_the_window() {
    assert!(in_the_last(Some(NOW - 86_400), 1, &Unit::Days, NOW));
    assert!(!in_the_last(Some(NOW - 86_401), 1, &Unit::Days, NOW));
}

#[test]
fn weeks_and_months() {
    assert!(in_the_last(Some(NOW - 604_800), 1, &Unit::Weeks, NOW));
    assert!(in_the_last(Some(NOW - 2_628_000), 1, &Unit::Months, NOW));
    assert!(!in_the_last(Some(NOW - 2_628_001), 1, &Unit::Months, NOW));
}

#[test]
fn never_is_not_in_the_last() {
    assert!(!in_the_last(None, 1, &Unit::Months, NOW));
}

#[test]
fn the_future_counts_as_recent() {
    assert!(in_the_last(Some(NOW + 1000), 1, &Unit::Days, NOW));
}

#[test]
fn a_huge_count_does_not_overflow() {
    assert!(in_the_last(Some(0), u32::MAX, &Unit::Months, NOW));
}
