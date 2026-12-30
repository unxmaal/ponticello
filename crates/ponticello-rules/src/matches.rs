use crate::rule::{NumberOp, TextOp, Unit};

pub fn text(op: &TextOp, have: &str, want: &str) -> bool {
    let have = have.to_lowercase();
    let want = want.to_lowercase();
    match op {
        TextOp::Is => have == want,
        TextOp::IsNot => have != want,
        TextOp::Contains => have.contains(&want),
        TextOp::DoesNotContain => !have.contains(&want),
        TextOp::StartsWith => have.starts_with(&want),
        TextOp::EndsWith => have.ends_with(&want),
    }
}

pub fn number(op: &NumberOp, have: u64, want: u64) -> bool {
    match op {
        NumberOp::Is => have == want,
        NumberOp::IsNot => have != want,
        NumberOp::Greater => have > want,
        NumberOp::Less => have < want,
    }
}

pub fn in_the_last(at: Option<i64>, count: u32, unit: &Unit, now: i64) -> bool {
    let Some(at) = at else {
        return false;
    };
    let seconds = match unit {
        Unit::Days => 86_400,
        Unit::Weeks => 604_800,
        Unit::Months => 2_628_000,
    };
    let window = i64::from(count).saturating_mul(seconds);
    at >= now.saturating_sub(window)
}
