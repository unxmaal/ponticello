use crate::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_rules::facts::TrackFacts;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Columns {
    pid: Vec<String>,
    name: Vec<String>,
    artist: Vec<String>,
    album: Vec<String>,
    album_artist: Vec<String>,
    track: Vec<u32>,
    disc: Vec<u32>,
    seconds: Vec<Option<f64>>,
    size: Vec<Option<u64>>,
    kind: Vec<String>,
    class: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wire {
    pid: String,
    name: String,
    tracks: Columns,
    files: BTreeMap<String, Option<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FactColumns {
    pid: Vec<String>,
    name: Vec<String>,
    artist: Vec<String>,
    album: Vec<String>,
    album_artist: Vec<String>,
    genre: Vec<String>,
    kind: Vec<String>,
    year: Vec<Option<u32>>,
    seconds: Vec<Option<f64>>,
    size: Vec<Option<u64>>,
    rating: Vec<Option<u32>>,
    plays: Vec<Option<u32>>,
    skips: Vec<Option<u32>>,
    last_play: Vec<Option<i64>>,
    last_skip: Vec<Option<i64>>,
    added: Vec<Option<i64>>,
    favorite: Vec<bool>,
    checked: Vec<bool>,
}

pub fn parse_list(json: &str) -> Result<Vec<(String, String)>, LibraryError> {
    serde_json::from_str(json).map_err(|e| LibraryError::Failed(e.to_string()))
}

pub fn parse_playlist(json: &str) -> Result<RawPlaylist, LibraryError> {
    let wire: Wire = serde_json::from_str(json).map_err(|e| LibraryError::Failed(e.to_string()))?;
    let c = wire.tracks;
    let n = c.pid.len();
    let lengths = [
        c.name.len(),
        c.artist.len(),
        c.album.len(),
        c.album_artist.len(),
        c.track.len(),
        c.disc.len(),
        c.seconds.len(),
        c.size.len(),
        c.kind.len(),
        c.class.len(),
    ];
    if lengths.iter().any(|&len| len != n) {
        return Err(LibraryError::Failed(
            "playlist columns differ in length".to_string(),
        ));
    }
    let tracks = (0..n)
        .map(|i| RawTrack {
            pid: c.pid[i].clone(),
            name: c.name[i].clone(),
            artist: c.artist[i].clone(),
            album: c.album[i].clone(),
            album_artist: c.album_artist[i].clone(),
            track: c.track[i],
            disc: c.disc[i],
            seconds: c.seconds[i].unwrap_or_default(),
            size: c.size[i].unwrap_or_default(),
            kind: c.kind[i].clone(),
            class: c.class[i].clone(),
            location: wire.files.get(&c.pid[i]).cloned().flatten(),
        })
        .collect();
    Ok(RawPlaylist {
        pid: wire.pid,
        name: wire.name,
        tracks,
    })
}

pub fn parse_facts(
    json: &str,
    id: &dyn Fn(&str) -> String,
) -> Result<Vec<TrackFacts>, LibraryError> {
    let c: FactColumns =
        serde_json::from_str(json).map_err(|e| LibraryError::Failed(e.to_string()))?;
    let n = c.pid.len();
    let lengths = [
        c.name.len(),
        c.artist.len(),
        c.album.len(),
        c.album_artist.len(),
        c.genre.len(),
        c.kind.len(),
        c.year.len(),
        c.seconds.len(),
        c.size.len(),
        c.rating.len(),
        c.plays.len(),
        c.skips.len(),
        c.last_play.len(),
        c.last_skip.len(),
        c.added.len(),
        c.favorite.len(),
        c.checked.len(),
    ];
    if lengths.iter().any(|&len| len != n) {
        return Err(LibraryError::Failed(
            "library columns differ in length".to_string(),
        ));
    }
    let tracks = (0..n)
        .map(|i| TrackFacts {
            id: id(&c.pid[i]),
            title: c.name[i].clone(),
            artist: c.artist[i].clone(),
            album: c.album[i].clone(),
            album_artist: c.album_artist[i].clone(),
            genre: c.genre[i].clone(),
            kind: c.kind[i].clone(),
            year: c.year[i].unwrap_or_default(),
            seconds: c.seconds[i].unwrap_or_default().round() as u32,
            size: c.size[i].unwrap_or_default(),
            rating: c.rating[i].unwrap_or_default(),
            plays: c.plays[i].unwrap_or_default(),
            skips: c.skips[i].unwrap_or_default(),
            last_play: c.last_play[i],
            last_skip: c.last_skip[i],
            added: c.added[i],
            favorite: c.favorite[i],
            checked: c.checked[i],
        })
        .collect();
    Ok(tracks)
}

pub fn error_from_stderr(stderr: &str, pid: &str) -> LibraryError {
    if stderr.contains("PONTICELLO_NOT_RUNNING") {
        LibraryError::NotRunning
    } else if stderr.contains("(-1743)") {
        LibraryError::NotAllowed
    } else if stderr.contains("(-1712)") {
        LibraryError::Timeout
    } else if stderr.contains("(-1728)") {
        LibraryError::PlaylistMissing(pid.to_string())
    } else {
        LibraryError::Failed(stderr.trim().to_string())
    }
}
