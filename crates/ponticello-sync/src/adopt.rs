use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_proto::fingerprint::MAX_FINGERPRINTS;

use crate::files::{fingerprint, inside};
use crate::model::{Entry, Event, Sink, SyncError, TrackInfo, Wanted};
use crate::names::track_path;
use crate::provider::Provider;
use crate::state::State;

/// Records the songs that are on the card already, byte for byte as far as a download would be
/// compared. Nothing on the card is written; whatever stays unrecorded is downloaded as ever.
pub(crate) fn adopt(
    root: &Path,
    state: &mut State,
    provider: &dyn Provider,
    wanted: &Wanted,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<(), SyncError> {
    let had = state.tracks()?;
    // FAT ignores case
    let owned: BTreeSet<String> = had.values().map(|h| h.rel_path.to_uppercase()).collect();
    let mut seen = BTreeSet::new();
    let mut found: Vec<(&TrackInfo, String)> = Vec::new();
    for entry in wanted.playlists.iter().flat_map(|list| &list.entries) {
        let Entry::Track(track) = entry else { continue };
        if had.contains_key(&track.id) || !seen.insert(track.id.as_str()) {
            continue;
        }
        let rel_path = track_path(track);
        // What cannot be looked at here is met again, and told, by the download.
        let there = inside(root, &rel_path).is_ok_and(|path| {
            fs::symlink_metadata(path).is_ok_and(|now| now.is_file() && now.len() == track.size)
        });
        if there && !owned.contains(&rel_path.to_uppercase()) {
            found.push((track, rel_path));
        }
    }
    let mut done = 0;
    for some in found.chunks(MAX_FINGERPRINTS) {
        sink.event(Event::Comparing {
            done,
            of: found.len(),
        });
        if cancel.load(Ordering::SeqCst) {
            return Err(SyncError::Cancelled);
        }
        let ids: Vec<&str> = some.iter().map(|(track, _)| track.id.as_str()).collect();
        let prints = match provider.fingerprints(&ids) {
            // an older source
            Err(SyncError::Source(_)) => return Ok(()),
            prints => prints?,
        };
        let mut same = Vec::new();
        for (track, rel_path) in some {
            if cancel.load(Ordering::SeqCst) {
                return Err(SyncError::Cancelled);
            }
            let Some(print) = prints.iter().find(|print| print.id == track.id) else {
                continue;
            };
            let Ok((size, now)) = fingerprint(&inside(root, rel_path)?) else {
                continue;
            };
            if print.rev == track.rev && size == track.size && now == print.fingerprint {
                same.push((*track, rel_path.as_str(), now));
            }
        }
        state.adopt(&same)?;
        done += some.len();
    }
    Ok(())
}
