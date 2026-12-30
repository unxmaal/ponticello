use std::collections::BTreeSet;

use unicode_normalization::UnicodeNormalization;

use ponticello_proto::hex::sha256_hex;

use crate::model::TrackInfo;

pub fn clean(part: &str, max_bytes: usize) -> String {
    let replaced: String = part
        .nfc()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut cut = String::new();
    for c in replaced.chars() {
        if cut.len() + c.len_utf8() > max_bytes {
            break;
        }
        cut.push(c);
    }
    let trimmed = cut.trim_matches(|c| c == ' ' || c == '.');
    if trimmed.is_empty() {
        return "Unknown".to_string();
    }
    match trimmed.find('.') {
        Some(i) if is_reserved(&trimmed[..i]) => format!("{}_{}", &trimmed[..i], &trimmed[i..]),
        None if is_reserved(trimmed) => format!("{trimmed}_"),
        _ => trimmed.to_string(),
    }
}

fn is_reserved(stem: &str) -> bool {
    let up = stem.to_ascii_uppercase();
    let bytes = up.as_bytes();
    matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (bytes.len() == 4
            && (up.starts_with("COM") || up.starts_with("LPT"))
            && matches!(bytes[3], b'1'..=b'9'))
}

pub fn track_path(track: &TrackInfo) -> String {
    let short = &sha256_hex(track.id.as_bytes())[..8];
    let artist = if track.album_artist.is_empty() {
        &track.artist
    } else {
        &track.album_artist
    };
    let suffix: String = track
        .suffix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(5)
        .collect();
    let suffix = if suffix.is_empty() {
        "bin".to_string()
    } else {
        suffix
    };
    let number = match (track.track, track.disc) {
        (0, _) => String::new(),
        (n, d) if d >= 2 => format!("{d}-{n:02} "),
        (n, _) => format!("{n:02} "),
    };
    let tail = format!(" ~{short}.{suffix}");
    let budget = 120usize.saturating_sub(number.len() + tail.len());
    let title = clean(&track.title, budget);
    format!(
        "Music/{}/{}/{number}{title}{tail}",
        clean(artist, 80),
        clean(&track.album, 80)
    )
}

pub fn playlist_path(id: &str, name: &str, taken: &BTreeSet<String>) -> String {
    const EXT: &str = ".m3u8";
    let plain = clean(name, 120 - EXT.len());
    let path = format!("Playlists/{plain}{EXT}");
    if !taken
        .iter()
        .any(|t| t.to_lowercase() == path.to_lowercase())
    {
        return path;
    }
    let short = &sha256_hex(id.as_bytes())[..8];
    let base = clean(name, 120 - EXT.len() - " ~".len() - short.len());
    format!("Playlists/{base} ~{short}{EXT}")
}
