use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackInfo {
    pub id: String,
    pub rev: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: u32,
    pub disc: u32,
    pub seconds: u32,
    pub size: u64,
    pub suffix: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Track(TrackInfo),
    Held(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WantedPlaylist {
    pub id: String,
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub generation: String,
    pub stale: bool,
    pub unapplied: u32,
    pub playlists: Vec<WantedPlaylist>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Health {
    Good,
    Missing,
    Changed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HaveTrack {
    pub rel_path: String,
    pub rev: String,
    pub size: u64,
    pub fingerprint: String,
    pub title: String,
    pub artist: String,
    pub seconds: u32,
    pub health: Health,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HavePlaylist {
    pub rel_path: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Have {
    pub tracks: BTreeMap<String, HaveTrack>,
    pub playlists: BTreeMap<String, HavePlaylist>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub track: TrackInfo,
    pub rel_path: String,
    pub replaces: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    pub id: String,
    pub rel_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistWrite {
    pub id: String,
    pub rel_path: String,
    pub text: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub downloads: Vec<Download>,
    pub removals: Vec<Removal>,
    pub forget: Vec<String>,
    pub kept_changed: Vec<String>,
    pub playlists: Vec<PlaylistWrite>,
    pub playlist_removals: Vec<Removal>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub free_bytes: u64,
    pub reserve_bytes: u64,
    pub budget_bytes: Option<u64>,
    pub removals_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    NoSpace { needed: u64, free: u64 },
    OverBudget { needed: u64, budget: u64 },
    ManyRemovals { count: usize, of: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum SyncError {
    Source(String),
    Unreachable(String),
    RefusedKey,
    WrongSource,
    SourceMoved,
    Refused(Refusal),
    Storage(String),
    State(String),
    Busy,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Checking,
    // Songs on the card without a record, compared so far.
    Comparing {
        done: usize,
        of: usize,
    },
    Planned {
        downloads: usize,
        bytes: u64,
        removals: usize,
    },
    Downloading {
        done: usize,
        of: usize,
        bytes: u64,
    },
    Finishing,
    Photos {
        done: usize,
        of: usize,
    },
}

pub trait Sink {
    fn event(&self, event: Event);
    // The file, relative to the root, that must not be touched now.
    fn playing(&self) -> Option<String> {
        None
    }
    // The file opened to come after it, which must not be touched either.
    fn next(&self) -> Option<String> {
        None
    }
}
