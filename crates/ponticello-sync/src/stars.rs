use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use ponticello_proto::stars::{Star, Stars};
use serde::{Deserialize, Serialize};

use crate::files::write_atomic;
use crate::model::SyncError;
use crate::provider::Provider;
use crate::state::{Intent, State};

type ByTrack = BTreeMap<String, Star>;

#[derive(Deserialize)]
struct Entry {
    path: String,
    rating: u32,
    mac: Option<u32>,
}

#[derive(Serialize)]
struct Line<'a> {
    path: &'a str,
    rating: u32,
    mac: u32,
    was: Option<u32>,
}

#[derive(Default)]
struct Paths {
    // Upper case because FAT ignores it: path to track ID.
    present: BTreeMap<String, String>,
    past: BTreeMap<String, String>,
    // Track ID to the path its song has now.
    card: BTreeMap<String, String>,
}

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

// Read in the order of `known` in intake.rs.
fn paths(state: &State) -> Result<Paths, SyncError> {
    let mut paths = Paths::default();
    for (_, intent) in state.intents()? {
        if let Intent::Commit {
            track, rel_path, ..
        } = intent
        {
            paths
                .present
                .insert(rel_path.to_uppercase(), track.id.clone());
            paths.card.insert(track.id, rel_path);
        }
    }
    for (id, have) in state.tracks()? {
        paths
            .present
            .insert(have.rel_path.to_uppercase(), id.clone());
        paths.card.insert(id, have.rel_path);
    }
    for (path, id) in state.past()? {
        paths.past.insert(path.to_uppercase(), id);
    }
    Ok(paths)
}

// The player's entries by track ID: under the present path, and under a past one only.
fn entries(file: &Path, paths: &Paths) -> Result<(ByTrack, ByTrack), SyncError> {
    let bytes = match fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        bytes => bytes.map_err(storage(file))?,
    };
    let mut present = BTreeMap::new();
    let mut past = BTreeMap::new();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        let Some(line) = line.strip_suffix(b"\n") else {
            continue;
        };
        let Ok(entry) = serde_json::from_slice::<Entry>(line) else {
            continue;
        };
        let path = entry.path.to_uppercase();
        let (found, into) = match paths.present.get(&path) {
            Some(id) => (Some(id), &mut present),
            None => (paths.past.get(&path), &mut past),
        };
        if let Some(id) = found {
            into.entry(id.clone()).or_insert_with(|| Star {
                track: id.clone(),
                rating: entry.rating,
                mac: entry.mac.unwrap_or(0),
            });
        }
    }
    past.retain(|id, _| !present.contains_key(id));
    Ok((present, past))
}

pub fn exchange(
    file: &Path,
    out: &Path,
    state: &State,
    provider: &dyn Provider,
) -> Result<Stars, SyncError> {
    let paths = paths(state)?;
    let (present, past) = entries(file, &paths)?;
    let player: Vec<Star> = present.values().chain(past.values()).cloned().collect();
    let stars = provider.stars(&player)?;
    let mut lines = BTreeMap::new();
    // Under its new path the player has nothing yet, so these carry the old entry over.
    for (id, old) in &past {
        lines.insert(id, (old.rating, old.mac, None));
    }
    for given in &stars.given {
        let was = present.get(&given.track).map(|star| star.rating);
        lines.insert(&given.track, (given.rating, given.rating, was));
    }
    let mut text = Vec::new();
    for (id, (rating, mac, was)) in lines {
        let Some(path) = paths.card.get(id) else {
            continue;
        };
        let line = Line {
            path,
            rating,
            mac,
            was,
        };
        serde_json::to_writer(&mut text, &line).map_err(|e| SyncError::Storage(e.to_string()))?;
        text.push(b'\n');
    }
    write_atomic(out, &text).map_err(storage(out))?;
    Ok(stars)
}
