pub enum IdKind {
    Track,
    Playlist,
}

fn prefix(kind: IdKind) -> &'static str {
    match kind {
        IdKind::Track => "tr",
        IdKind::Playlist => "pl",
    }
}

pub fn make_id(kind: IdKind, instance: &str, pid: &str) -> String {
    format!("{}-{instance}-{}", prefix(kind), pid.to_ascii_uppercase())
}

pub fn parse_id(kind: IdKind, instance: &str, id: &str) -> Option<String> {
    let rest = id.strip_prefix(&format!("{}-{instance}-", prefix(kind)))?;
    if rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(rest.to_ascii_uppercase())
    } else {
        None
    }
}
