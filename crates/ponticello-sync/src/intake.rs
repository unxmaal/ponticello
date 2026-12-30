use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use ponticello_proto::hex::sha256_hex;
use ponticello_proto::listen::{End, Listen};
use serde::Deserialize;

use crate::history::History;
use crate::model::SyncError;
use crate::state::{Intent, State};

#[derive(Deserialize)]
struct Line {
    id: String,
    path: String,
    duration_ms: u64,
    left_at_ms: u64,
    end: End,
    started: Option<i64>,
    ended: Option<i64>,
    boot: Option<String>,
    started_ms: Option<u64>,
    ended_ms: Option<u64>,
}

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

// Track IDs by path, upper case because FAT ignores it.
fn known(state: &State) -> Result<BTreeMap<String, String>, SyncError> {
    let mut known = BTreeMap::new();
    // A cut sync leaves a new song only here. Read first: one that finishes now is then in both.
    for (_, intent) in state.intents()? {
        if let Intent::Commit {
            track, rel_path, ..
        } = intent
        {
            known.insert(rel_path.to_uppercase(), track.id);
        }
    }
    for (id, have) in state.tracks()? {
        known.insert(have.rel_path.to_uppercase(), id);
    }
    // Read last: a song that goes meanwhile is then in the past or was seen above.
    for (path, id) in state.past()? {
        known.entry(path.to_uppercase()).or_insert(id);
    }
    Ok(known)
}

fn held(history: &History) -> Result<usize, SyncError> {
    Ok(history.all()?.len() + history.undated()?)
}

// The Mac takes only 32 lower-case hex digits.
fn good_id(id: String) -> String {
    let hex = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    if id.len() == 32 && id.bytes().all(hex) {
        return id;
    }
    let mut made = sha256_hex(id.as_bytes());
    made.truncate(32);
    made
}

fn store(line: Line, track: &str, history: &mut History) -> Result<(), SyncError> {
    let mut listen = Listen {
        id: good_id(line.id),
        track: track.to_owned(),
        started: 0,
        ended: 0,
        duration_ms: line.duration_ms,
        left_at_ms: line.left_at_ms,
        end: line.end,
    };
    if let (Some(started), Some(ended)) = (line.started, line.ended) {
        listen.started = started;
        listen.ended = ended;
        history.add(&listen)?;
    } else if let (Some(boot), Some(started), Some(ended)) =
        (line.boot, line.started_ms, line.ended_ms)
    {
        history.add_undated(&listen, &boot, started, ended)?;
    }
    Ok(())
}

/// Moves the listens of `file` into the history and removes it. Returns how many are new.
pub fn take_in(file: &Path, state: &State, history: &mut History) -> Result<usize, SyncError> {
    let bytes = match fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
        bytes => bytes.map_err(storage(file))?,
    };
    let known = known(state)?;
    let before = held(history)?;
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        // A line without its end is torn; one that does not read is left out for good.
        let Some(line) = line.strip_suffix(b"\n") else {
            continue;
        };
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            continue;
        };
        if let Some(track) = known.get(&line.path.to_uppercase()) {
            store(line, track, history)?;
        }
    }
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(storage(file)(error)),
        _ => {}
    }
    Ok(held(history)?.saturating_sub(before))
}
