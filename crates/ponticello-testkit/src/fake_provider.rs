use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use ponticello_proto::fingerprint::{fingerprint, SongPrint};
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::wire::{Playlist, PlaylistInfo};
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;

#[derive(Default)]
struct State {
    content: Vec<Playlist>,
    next: Option<Vec<Playlist>>,
    listed_since_then: bool,
    files: BTreeMap<String, Vec<u8>>,
    log: Vec<String>,
    failing: BTreeMap<String, usize>,
    cut: BTreeSet<String>,
    listens: Vec<Listen>,
    failing_listens: usize,
    refused: BTreeSet<String>,
    no_prints: bool,
}

pub struct FakeProvider {
    state: Mutex<State>,
}

fn source(what: &str) -> SyncError {
    SyncError::Source(what.to_string())
}

fn storage(error: std::io::Error) -> SyncError {
    SyncError::Storage(error.to_string())
}

impl FakeProvider {
    pub fn new(content: Vec<Playlist>, files: BTreeMap<String, Vec<u8>>) -> FakeProvider {
        FakeProvider {
            state: Mutex::new(State {
                content,
                files,
                ..State::default()
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn logged(&self, call: String) -> MutexGuard<'_, State> {
        let mut state = self.state();
        state.log.push(call);
        state
    }

    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    pub fn then(&self, content: Vec<Playlist>) {
        let mut state = self.state();
        state.next = Some(content);
        state.listed_since_then = false;
    }

    pub fn fail_download(&self, id: &str, times: usize) {
        self.state().failing.insert(id.to_string(), times);
    }

    pub fn cut_download(&self, id: &str) {
        self.state().cut.insert(id.to_string());
    }

    /// As a source from before there were fingerprints.
    pub fn without_fingerprints(&self) {
        self.state().no_prints = true;
    }

    pub fn listens(&self) -> Vec<Listen> {
        self.state().listens.clone()
    }

    pub fn fail_listens(&self, times: usize) {
        self.state().failing_listens = times;
    }

    pub fn refuse_listen(&self, id: &str) {
        self.state().refused.insert(id.to_string());
    }
}

impl Provider for FakeProvider {
    fn ping(&self) -> Result<(), SyncError> {
        drop(self.logged("ping".to_string()));
        Ok(())
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        let mut state = self.logged("playlists".to_string());
        if state.listed_since_then {
            if let Some(next) = state.next.take() {
                state.content = next;
            }
        }
        state.listed_since_then = true;
        Ok(state.content.iter().map(|p| p.info.clone()).collect())
    }

    fn playlist(&self, id: &str) -> Result<Playlist, SyncError> {
        let state = self.logged(format!("playlist {id}"));
        let found = state.content.iter().find(|p| p.info.id == id);
        found.cloned().ok_or_else(|| source("no such playlist"))
    }

    fn fingerprints(&self, ids: &[&str]) -> Result<Vec<SongPrint>, SyncError> {
        let state = self.logged(format!("fingerprints {}", ids.len()));
        if state.no_prints {
            return Err(source("unknown method"));
        }
        let songs = state.content.iter().flat_map(|list| &list.entry);
        let revs: BTreeMap<&str, &Option<String>> =
            songs.map(|s| (s.id.as_str(), &s.ponticello_rev)).collect();
        let print = |id: &&str| {
            let bytes = state.files.get(*id)?;
            Some(SongPrint {
                id: (*id).to_owned(),
                rev: (*revs.get(id)?).clone()?,
                fingerprint: fingerprint(&mut Cursor::new(bytes), bytes.len() as u64).ok()?,
            })
        };
        Ok(ids.iter().filter_map(print).collect())
    }

    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        let (bytes, cut) = {
            let mut state = self.logged(format!("download {}", track.id));
            if let Some(left) = state.failing.get_mut(&track.id) {
                if *left > 0 {
                    *left -= 1;
                    return Err(source("download failed"));
                }
            }
            let bytes = state.files.get(&track.id).cloned();
            (
                bytes.ok_or_else(|| source("no such song"))?,
                state.cut.contains(&track.id),
            )
        };
        // The lock is free here, so progress may call back into the fake.
        let go_on = || match cancel.load(Ordering::SeqCst) {
            true => Err(SyncError::Cancelled),
            false => Ok(()),
        };
        go_on()?;
        let (first, rest) = bytes.split_at(bytes.len() / 2);
        let mut file = File::create(part).map_err(storage)?;
        file.write_all(first).map_err(storage)?;
        progress(first.len() as u64);
        go_on()?;
        if cut {
            return Err(source("download cut"));
        }
        file.write_all(rest).map_err(storage)?;
        progress(bytes.len() as u64);
        Ok(())
    }

    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError> {
        let mut state = self.logged(format!("listens {}", listens.len()));
        if state.failing_listens > 0 {
            state.failing_listens -= 1;
            return Err(source("listens failed"));
        }
        let mut receipt = Receipt {
            stored: Vec::new(),
            refused: Vec::new(),
        };
        for listen in listens {
            if state.refused.contains(&listen.id) {
                receipt.refused.push(listen.id.clone());
            } else {
                receipt.stored.push(listen.id.clone());
                state.listens.push(listen.clone());
            }
        }
        Ok(receipt)
    }
}
