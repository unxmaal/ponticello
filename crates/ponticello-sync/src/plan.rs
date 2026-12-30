use std::collections::{BTreeMap, BTreeSet};

use ponticello_proto::hex::sha256_hex;

use crate::m3u::{render, Line};
use crate::model::{
    Download, Entry, Have, Health, Plan, PlaylistWrite, Policy, Refusal, Removal, Wanted,
};
use crate::names::{playlist_path, track_path};

pub fn plan(wanted: &Wanted, have: &Have) -> Plan {
    let entries = || wanted.playlists.iter().flat_map(|p| &p.entries);
    // held anywhere, or named anywhere with the rev we have: keep that file
    let keep: BTreeSet<&str> = entries()
        .filter_map(|entry| match entry {
            Entry::Held(id) => Some(id.as_str()),
            Entry::Track(t) => {
                let old = have.tracks.get(&t.id)?;
                (old.rev == t.rev).then_some(t.id.as_str())
            }
        })
        .collect();
    let mut owners: BTreeMap<String, usize> = BTreeMap::new();
    for h in have.tracks.values() {
        *owners.entry(h.rel_path.to_uppercase()).or_default() += 1;
    }
    let mut seen = BTreeSet::new();
    let mut downloads = Vec::new();
    let mut kept_changed = Vec::new();
    for entry in entries() {
        let Entry::Track(track) = entry else { continue };
        if !seen.insert(track.id.as_str()) {
            continue;
        }
        let new_path = track_path(track);
        let (rel_path, replaces) = match have.tracks.get(&track.id) {
            None => (new_path, None),
            Some(old) => match old.health {
                Health::Changed => {
                    kept_changed.push(track.id.clone());
                    continue;
                }
                Health::Missing if same_suffix(&old.rel_path, &new_path) => {
                    (old.rel_path.clone(), None)
                }
                Health::Missing => (new_path, None),
                Health::Good => {
                    let shared = || owners.get(&old.rel_path.to_uppercase()) != Some(&1);
                    if keep.contains(track.id.as_str()) || shared() {
                        continue;
                    }
                    if same_file(&old.rel_path, &new_path) {
                        (old.rel_path.clone(), None)
                    } else {
                        (new_path, Some(old.rel_path.clone()))
                    }
                }
            },
        };
        downloads.push(Download {
            track: track.clone(),
            rel_path,
            replaces,
        });
    }
    let named: BTreeSet<&str> = entries()
        .map(|entry| match entry {
            Entry::Held(id) => id.as_str(),
            Entry::Track(t) => t.id.as_str(),
        })
        .collect();
    let written: BTreeSet<String> = downloads
        .iter()
        .map(|d: &Download| d.rel_path.to_uppercase())
        .collect();
    let mut removals = Vec::new();
    let mut forget = Vec::new();
    for (id, old) in &have.tracks {
        if wanted.stale || named.contains(id.as_str()) {
            continue;
        }
        match old.health {
            Health::Changed => kept_changed.push(id.clone()),
            Health::Missing => forget.push(id.clone()),
            // keep a file that another record names or a download will write
            Health::Good => {
                let path = old.rel_path.to_uppercase();
                if owners.get(&path) == Some(&1) && !written.contains(&path) {
                    removals.push(Removal {
                        id: id.clone(),
                        rel_path: old.rel_path.clone(),
                    });
                }
            }
        }
    }
    let playlists = playlist_writes(wanted, have, &downloads, &[], &[]);
    let listed: BTreeSet<&str> = wanted.playlists.iter().map(|p| p.id.as_str()).collect();
    let playlist_removals = have
        .playlists
        .iter()
        .filter(|(id, _)| !wanted.stale && !listed.contains(id.as_str()))
        .map(|(id, old)| Removal {
            id: id.clone(),
            rel_path: old.rel_path.clone(),
        })
        .collect();
    Plan {
        downloads,
        removals,
        forget,
        kept_changed,
        playlists,
        playlist_removals,
    }
}

pub(crate) fn playlist_writes(
    wanted: &Wanted,
    have: &Have,
    downloads: &[Download],
    kept: &[String],
    left: &[String],
) -> Vec<PlaylistWrite> {
    // where each download's song will be; a kept one has only its old file, if that.
    // One left because it plays is still at its old file, which is ours.
    let coming: BTreeMap<&str, Option<&str>> = downloads
        .iter()
        .map(|d| {
            let old = have.tracks.get(&d.track.id);
            let path = if let Some(old) = old.filter(|o| left.contains(&o.rel_path)) {
                Some(old.rel_path.as_str())
            } else if kept.contains(&d.rel_path) {
                old.filter(|o| o.health == Health::Good && !same_file(&o.rel_path, &d.rel_path))
                    .map(|o| o.rel_path.as_str())
            } else {
                Some(d.rel_path.as_str())
            };
            (d.track.id.as_str(), path)
        })
        .collect();
    let line = |entry: &Entry| {
        let (id, seconds, artist, title) = match entry {
            Entry::Track(t) => (&t.id, t.seconds, &t.artist, &t.title),
            Entry::Held(id) => {
                let old = have.tracks.get(id)?;
                if old.health == Health::Missing && !coming.contains_key(id.as_str()) {
                    return None;
                }
                (id, old.seconds, &old.artist, &old.title)
            }
        };
        let rel_path = match coming.get(id.as_str()) {
            Some(path) => (*path)?.to_string(),
            None => have.tracks.get(id)?.rel_path.clone(),
        };
        Some(Line {
            seconds,
            artist: artist.clone(),
            title: title.clone(),
            rel_path,
        })
    };
    let mut taken: BTreeSet<String> = have
        .playlists
        .values()
        .map(|p| p.rel_path.clone())
        .collect();
    let mut writes = Vec::new();
    for playlist in &wanted.playlists {
        let old = have.playlists.get(&playlist.id);
        let rel_path = match old {
            Some(old) => old.rel_path.clone(),
            None => playlist_path(&playlist.id, &playlist.name, &taken),
        };
        taken.insert(rel_path.clone());
        let lines: Vec<Line> = playlist.entries.iter().filter_map(&line).collect();
        let text = render(&lines);
        let hash = sha256_hex(text.as_bytes());
        if old.is_none_or(|old| old.hash != hash) {
            writes.push(PlaylistWrite {
                id: playlist.id.clone(),
                rel_path,
                text,
                hash,
            });
        }
    }
    writes
}

fn same_suffix(a: &str, b: &str) -> bool {
    let suffix = |path: &str| path.rsplit('.').next().map(str::to_uppercase);
    suffix(a) == suffix(b)
}

// FAT ignores case
fn same_file(a: &str, b: &str) -> bool {
    a.to_uppercase() == b.to_uppercase()
}

pub fn judge(plan: &Plan, have: &Have, policy: &Policy) -> Result<(), Refusal> {
    let download_bytes = plan
        .downloads
        .iter()
        .fold(0u64, |sum, d| sum.saturating_add(d.track.size));
    let needed = download_bytes.saturating_add(policy.reserve_bytes);
    if needed > policy.free_bytes {
        return Err(Refusal::NoSpace {
            needed,
            free: policy.free_bytes,
        });
    }
    if let Some(budget) = policy.budget_bytes {
        let leaving: BTreeSet<&str> = plan
            .removals
            .iter()
            .map(|r| r.id.as_str())
            .chain(plan.forget.iter().map(String::as_str))
            .chain(plan.downloads.iter().map(|d| d.track.id.as_str()))
            .collect();
        let kept = have
            .tracks
            .iter()
            .filter(|(id, _)| !leaving.contains(id.as_str()))
            .fold(0u64, |sum, (_, t)| sum.saturating_add(t.size));
        let needed = kept.saturating_add(download_bytes);
        if needed > budget {
            return Err(Refusal::OverBudget { needed, budget });
        }
    }
    let count = plan.removals.len();
    let of = have.tracks.len();
    if !policy.removals_confirmed && count > 20 && count.saturating_mul(4) > of {
        return Err(Refusal::ManyRemovals { count, of });
    }
    Ok(())
}
