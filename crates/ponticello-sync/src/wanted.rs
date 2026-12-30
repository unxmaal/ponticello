use std::collections::BTreeMap;

use ponticello_proto::hex::sha256_hex;
use ponticello_proto::wire::{Playlist, Song};

use crate::model::{Entry, SyncError, TrackInfo, Wanted, WantedPlaylist};
use crate::provider::Provider;

pub fn fetch(provider: &dyn Provider, ids: &[String]) -> Result<Wanted, SyncError> {
    if ids.is_empty() {
        return Err(source("no playlists to fetch"));
    }
    for _ in 0..2 {
        let pages = pages(provider, ids)?;
        if same_generation(&pages) {
            return wanted(&pages);
        }
    }
    Err(SyncError::SourceMoved)
}

fn source(message: impl Into<String>) -> SyncError {
    SyncError::Source(message.into())
}

fn pages(provider: &dyn Provider, ids: &[String]) -> Result<Vec<Playlist>, SyncError> {
    let listed = provider.playlists()?;
    let mut pages = Vec::new();
    for id in ids {
        if !listed.iter().any(|info| &info.id == id) {
            return Err(source(format!("the source does not list {id}")));
        }
        let page = provider.playlist(id)?;
        if &page.info.id != id {
            return Err(source(format!("asked for {id}, got {}", page.info.id)));
        }
        // A reply that lost its entries must not read as an empty playlist.
        if page.info.song_count as usize != page.entry.len() {
            return Err(source(format!("{id} is missing songs")));
        }
        pages.push(page);
    }
    Ok(pages)
}

fn generation(page: &Playlist) -> Option<&str> {
    page.ponticello.as_ref().map(|s| s.generation.as_str())
}

fn same_generation(pages: &[Playlist]) -> bool {
    pages
        .windows(2)
        .all(|two| generation(&two[0]) == generation(&two[1]))
}

fn wanted(pages: &[Playlist]) -> Result<Wanted, SyncError> {
    let generation = match pages.first().and_then(generation) {
        Some(generation) => generation.to_owned(),
        None => sha256_hex(&serde_json::to_vec(pages).map_err(|e| source(e.to_string()))?),
    };
    let mut playlists = Vec::new();
    for page in pages {
        playlists.push(WantedPlaylist {
            id: page.info.id.clone(),
            name: page.info.name.clone(),
            entries: entries(page)?,
        });
    }
    let snapshots = || pages.iter().map(|page| page.ponticello.as_ref());
    Ok(Wanted {
        generation,
        // Without a snapshot nothing says what is held, so it may not remove anything.
        stale: snapshots().any(|s| s.is_none_or(|s| s.stale)),
        unapplied: snapshots()
            .flatten()
            .map(|s| s.unapplied)
            .max()
            .unwrap_or(0),
        playlists,
    })
}

// Positions count every member: held and skipped ones say where the songs are not.
fn entries(page: &Playlist) -> Result<Vec<Entry>, SyncError> {
    let bad = || source(format!("{} has impossible positions", page.info.id));
    let mut gaps = BTreeMap::new();
    if let Some(snapshot) = &page.ponticello {
        let held = snapshot.held.iter().map(|a| (a, Some(&a.id)));
        let skipped = snapshot.skipped.iter().map(|a| (a, None));
        for (absent, keep) in held.chain(skipped) {
            if gaps.insert(absent.position as usize, keep).is_some() {
                return Err(bad());
            }
        }
    }
    let total = page.entry.len() + gaps.len();
    if gaps.keys().any(|&position| position >= total) {
        return Err(bad());
    }
    let mut songs = page.entry.iter();
    let mut entries = Vec::new();
    for position in 0..total {
        match gaps.get(&position) {
            Some(Some(id)) => entries.push(Entry::Held((*id).clone())),
            Some(None) => {}
            None => {
                let song = songs.next().ok_or_else(bad)?;
                entries.push(Entry::Track(track(song)?));
            }
        }
    }
    Ok(entries)
}

fn track(song: &Song) -> Result<TrackInfo, SyncError> {
    if song.size == 0 {
        return Err(source(format!("{} has size 0", song.id)));
    }
    Ok(TrackInfo {
        id: song.id.clone(),
        rev: match &song.ponticello_rev {
            Some(rev) => rev.clone(),
            None => format!("size-{}", song.size),
        },
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        album_artist: song.display_album_artist.clone(),
        track: song.track,
        disc: song.disc_number,
        seconds: song.duration,
        size: song.size,
        suffix: song.suffix.clone(),
    })
}
