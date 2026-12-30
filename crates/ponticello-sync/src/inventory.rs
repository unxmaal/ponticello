use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::files::inside;
use crate::model::{Have, HaveTrack, Health, SyncError};
use crate::state::State;

pub fn take(root: &Path, state: &State) -> Result<Have, SyncError> {
    take_unless(root, state, &AtomicBool::new(false))
}

pub(crate) fn take_unless(
    root: &Path,
    state: &State,
    cancel: &AtomicBool,
) -> Result<Have, SyncError> {
    card(root)?;
    let mut tracks = state.tracks()?;
    for track in tracks.values_mut() {
        if cancel.load(Ordering::SeqCst) {
            return Err(SyncError::Cancelled);
        }
        track.health = health(&inside(root, &track.rel_path)?, track)?;
    }
    // a card pulled halfway makes the later files look missing
    let mut playlists = state.playlists()?;
    for playlist in playlists.values_mut() {
        if !present(&inside(root, &playlist.rel_path)?)? {
            playlist.hash.clear();
        }
    }
    card(root)?;
    Ok(Have { tracks, playlists })
}

// a file that is gone is not an error; a file that cannot be looked at is
fn present(path: &Path) -> Result<bool, SyncError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        found => found.map(|_| true).map_err(|error| unreadable(path, error)),
    }
}

fn unreadable(path: &Path, error: std::io::Error) -> SyncError {
    SyncError::Storage(format!("{path:?}: {error}"))
}

fn card(root: &Path) -> Result<(), SyncError> {
    fs::read_dir(root)
        .and_then(|mut entries| entries.next().transpose())
        .map(drop)
        .map_err(|error| unreadable(root, error))
}

fn health(path: &Path, had: &HaveTrack) -> Result<Health, SyncError> {
    let found = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Health::Missing),
        found => found.map_err(|error| unreadable(path, error))?,
    };
    // Never read here: an edit of the same size is caught by the fingerprint before a change.
    Ok(if found.is_file() && found.len() == had.size {
        Health::Good
    } else {
        Health::Changed
    })
}
