use crate::library::{RawPlaylist, RawTrack};
use crate::roots::{RootError, Roots};
use ponticello_proto::dates::iso;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::wire::{Absent, Playlist, PlaylistInfo, Song};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub instance: String,
    pub generation: String,
    pub as_of: i64,
    pub playlists: Vec<Playlist>,
    pub absent: BTreeMap<String, (Vec<Absent>, Vec<Absent>)>,
    pub paths: BTreeMap<String, PathBuf>,
}

#[derive(Debug)]
pub enum SnapshotError {
    Drive(RootError),
    LooksBroken { held: usize, of: usize },
}

pub fn build(
    raw: &[RawPlaylist],
    roots: &Roots,
    instance: &str,
    now: i64,
) -> Result<Snapshot, SnapshotError> {
    roots.verify().map_err(SnapshotError::Drive)?;
    let mut playlists = Vec::new();
    let mut absent = BTreeMap::new();
    let mut paths = BTreeMap::new();
    // by pid: a track in several playlists counts once
    let mut files = BTreeSet::new();
    let mut in_doubt = BTreeSet::new();
    for list in raw {
        let id = make_id(IdKind::Playlist, instance, &list.pid);
        let mut entry = Vec::new();
        let mut held = Vec::new();
        let mut skipped = Vec::new();
        for (position, track) in (0u32..).zip(&list.tracks) {
            let track_id = make_id(IdKind::Track, instance, &track.pid);
            let gone = |reason: &str| Absent {
                id: track_id.clone(),
                title: track.name.clone(),
                reason: reason.to_string(),
                position,
            };
            if track.class == "fileTrack" {
                files.insert(track.pid.as_str());
            }
            match member(track, roots) {
                Member::Held(reason) => {
                    in_doubt.insert(track.pid.as_str());
                    held.push(gone(reason));
                }
                Member::Skipped(reason) => skipped.push(gone(reason)),
                Member::Entry(mut song, path) => {
                    paths.insert(track_id.clone(), path);
                    song.id = track_id;
                    entry.push(*song);
                }
            }
        }
        absent.insert(id.clone(), (held, skipped));
        playlists.push(Playlist {
            info: PlaylistInfo {
                id,
                name: list.name.clone(),
                song_count: entry.len() as u32,
                duration: entry.iter().map(|song| song.duration).sum(),
                created: iso(now),
                changed: iso(now),
            },
            entry,
            ponticello: None,
        });
    }
    // A drive lost on the way leaves tracks in doubt, so there is no snapshot.
    roots.verify().map_err(SnapshotError::Drive)?;
    let (held, of) = (in_doubt.len(), files.len());
    if held >= 5 && held * 10 > of {
        return Err(SnapshotError::LooksBroken { held, of });
    }
    Ok(Snapshot {
        instance: instance.to_string(),
        generation: generation(&playlists, &absent),
        as_of: now,
        playlists,
        absent,
        paths,
    })
}

// Skipped lets the player remove its copy; held makes it keep it.
enum Member {
    Entry(Box<Song>, PathBuf),
    Held(&'static str),
    Skipped(&'static str),
}

fn member(track: &RawTrack, roots: &Roots) -> Member {
    if track.class != "fileTrack" {
        return Member::Skipped("notAFile");
    }
    let Some(location) = &track.location else {
        return Member::Held("noLocation");
    };
    let path = PathBuf::from(location);
    let suffix = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let content_type = match suffix.as_str() {
        "m4p" => return Member::Skipped("drm"),
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "ogg" | "opus" => "audio/ogg",
        _ => return Member::Skipped("unsupported"),
    };
    let opened = match roots.open(&path) {
        Ok(opened) => opened,
        Err(RootError::Outside) => return Member::Held("outsideRoots"),
        Err(_) => return Member::Held("unreadable"),
    };
    // The player refuses size 0; a copy that left it empty is in doubt.
    if opened.size == 0 {
        return Member::Held("empty");
    }
    let song = Song {
        id: String::new(),
        is_dir: false,
        title: track.name.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        display_album_artist: track.album_artist.clone(),
        track: track.track,
        disc_number: track.disc,
        duration: track.seconds.round() as u32,
        size: opened.size,
        suffix,
        content_type: content_type.to_string(),
        ponticello_rev: Some(opened.rev()),
    };
    Member::Entry(Box::new(song), path)
}

pub fn generation(
    playlists: &[Playlist],
    absent: &BTreeMap<String, (Vec<Absent>, Vec<Absent>)>,
) -> String {
    let mut timeless = playlists.to_vec();
    for playlist in &mut timeless {
        playlist.info.created.clear();
        playlist.info.changed.clear();
    }
    let mut hash = sha256_hex(serde_json::json!([timeless, absent]).to_string().as_bytes());
    hash.truncate(16);
    hash
}
