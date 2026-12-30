use std::path::Path;
use std::sync::atomic::AtomicBool;

use ponticello_proto::fingerprint::SongPrint;
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::photos::Photos;
use ponticello_proto::stars::{Star, Stars};
use ponticello_proto::wire::{Playlist, PlaylistInfo};

use crate::model::{SyncError, TrackInfo};

pub trait Provider {
    fn ping(&self) -> Result<(), SyncError>;
    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError>;
    fn playlist(&self, id: &str) -> Result<Playlist, SyncError>;
    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError>;
    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError>;
    /// Of at most `MAX_FINGERPRINTS` songs; one the source cannot read is left out.
    fn fingerprints(&self, _ids: &[&str]) -> Result<Vec<SongPrint>, SyncError> {
        Err(SyncError::Source(
            "this source has no fingerprints".to_owned(),
        ))
    }
    fn stars(&self, _player: &[Star]) -> Result<Stars, SyncError> {
        Err(SyncError::Source("this source has no stars".to_owned()))
    }
    fn photos(&self) -> Result<Photos, SyncError> {
        Err(SyncError::Source("this source has no photos".to_owned()))
    }
}
