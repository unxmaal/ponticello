pub enum Range {
    Whole,
    From(u64),
    Bad,
}

// Only an open end ("N-") is served; any other form is answered whole.
pub fn parse_range(header: Option<&str>, if_range: Option<&str>, rev: &str, size: u64) -> Range {
    let Some(header) = header else {
        return Range::Whole;
    };
    let Some(spec) = header.strip_prefix("bytes=") else {
        return Range::Whole;
    };
    let Some(start) = spec.strip_suffix('-') else {
        return Range::Whole;
    };
    if start.is_empty() || !start.bytes().all(|b| b.is_ascii_digit()) {
        return Range::Whole;
    }
    if if_range.is_some_and(|tag| tag != format!("\"{rev}\"")) {
        return Range::Whole;
    }
    let Ok(from) = start.parse::<u64>() else {
        return Range::Whole;
    };
    if from >= size {
        Range::Bad
    } else {
        Range::From(from)
    }
}
