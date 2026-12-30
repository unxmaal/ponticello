use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::adopt::adopt;
use crate::exec::{download_unless, remove_unless, write_playlists};
use crate::files::inside;
use crate::history::History;
use crate::inventory::take_unless;
use crate::model::{Event, Policy, Sink, SyncError};
use crate::plan::{judge, plan, playlist_writes};
use crate::provider::Provider;
use crate::recover::recover;
use crate::state::State;
use crate::wanted::fetch;

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub added: usize,
    pub removed: usize,
    pub playlists: usize,
    pub kept: Vec<String>,
    // left alone because they play
    pub deferred: Vec<String>,
    pub stale: bool,
    pub listens_sent: usize,
    pub listens_refused: usize,
    pub listens_unapplied: u32,
    pub listens_failed: bool,
}

pub struct Job<'a> {
    pub root: &'a Path,
    pub state_file: &'a Path,
    pub instance: &'a str,
    pub playlists: &'a [String],
    pub policy: Policy,
    pub history: Option<&'a Path>,
}

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

// The lock is held until the file is closed, also by a crash.
fn lock(root: &Path) -> Result<File, SyncError> {
    let folder = root.join(".ponticello");
    // Never `create_dir_all`: a missing card must stay missing.
    match fs::create_dir(&folder) {
        Ok(()) => File::open(root)
            .and_then(|root| root.sync_all())
            .map_err(storage(root))?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(storage(&folder)(error)),
    }
    let path = inside(root, ".ponticello/lock")?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(storage(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(SyncError::Busy),
        Err(TryLockError::Error(error)) => Err(storage(&path)(error)),
    }
}

// Only for after a sync that ended well: until then a part is for resuming.
fn clear_parts(root: &Path) -> Result<(), SyncError> {
    let folder = inside(root, ".ponticello/part")?;
    let entries = match fs::read_dir(&folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries.map_err(storage(&folder))?,
    };
    for entry in entries {
        let entry = entry.map_err(storage(&folder))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let part = name.ends_with(".part") || name.ends_with(".part.rev");
        if part && entry.file_type().map_err(storage(&folder))?.is_file() {
            fs::remove_file(entry.path()).map_err(storage(&entry.path()))?;
        }
    }
    Ok(())
}

fn go_on(cancel: &AtomicBool) -> Result<(), SyncError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(SyncError::Cancelled);
    }
    Ok(())
}

// A listen is marked only when the receipt names it, so none is lost.
fn send_listens(
    history: &Path,
    provider: &dyn Provider,
    sent: &mut usize,
    refused: &mut usize,
) -> Result<(), SyncError> {
    let mut history = History::open(history)?;
    loop {
        let batch = history.unsent(25)?;
        if batch.is_empty() {
            return Ok(());
        }
        let receipt = provider.send_listens(&batch)?;
        let asked = batch.len();
        let answered: Vec<String> = batch
            .into_iter()
            .map(|listen| listen.id)
            .filter(|id| receipt.stored.contains(id) || receipt.refused.contains(id))
            .collect();
        history.mark_sent(&answered)?;
        let stored = answered
            .iter()
            .filter(|id| receipt.stored.contains(id))
            .count();
        *sent += stored;
        *refused += answered.len() - stored;
        if answered.len() < asked {
            let left = asked - answered.len();
            return Err(SyncError::Source(format!("{left} listens left unanswered")));
        }
    }
}

pub fn run(
    job: &Job,
    provider: &dyn Provider,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<Report, SyncError> {
    let root = job.root;
    let _lock = lock(root)?;
    sink.event(Event::Checking);
    let mut state = State::open(job.state_file, job.instance)?;
    recover(root, &mut state)?;
    provider.ping()?;
    go_on(cancel)?;
    let (mut listens_sent, mut listens_refused) = (0, 0);
    // The music comes anyway, unless nothing after this could work.
    let listens_failed = match job.history {
        Some(history) => {
            match send_listens(history, provider, &mut listens_sent, &mut listens_refused) {
                Err(
                    end
                    @ (SyncError::Unreachable(_) | SyncError::RefusedKey | SyncError::Cancelled),
                ) => return Err(end),
                sent => sent.is_err(),
            }
        }
        None => false,
    };
    go_on(cancel)?;
    let wanted = fetch(provider, job.playlists)?;
    go_on(cancel)?;
    adopt(root, &mut state, provider, &wanted, cancel, sink)?;
    let have = take_unless(root, &state, cancel)?;
    let mut plan = plan(&wanted, &have);
    judge(&plan, &have, &job.policy).map_err(SyncError::Refused)?;
    sink.event(Event::Planned {
        downloads: plan.downloads.len(),
        bytes: plan.downloads.iter().map(|d| d.track.size).sum(),
        removals: plan.removals.len(),
    });
    let (unplaced, mut deferred) =
        download_unless(root, &mut state, provider, &plan, cancel, sink)?;
    if !unplaced.is_empty() || !deferred.is_empty() {
        plan.playlists = playlist_writes(&wanted, &have, &plan.downloads, &unplaced, &deferred);
    }
    let unwritten = write_playlists(root, &mut state, &plan)?;
    sink.event(Event::Finishing);
    let again = fetch(provider, job.playlists)?;
    if again.generation != wanted.generation {
        return Err(SyncError::SourceMoved);
    }
    go_on(cancel)?;
    let added = plan.downloads.len() - unplaced.len() - deferred.len();
    let playlists = plan.playlists.len() - unwritten.len();
    let mut kept = unplaced;
    kept.extend(unwritten);
    let mut removed = 0;
    // A source that went stale cannot say that it did not change.
    let stale = wanted.stale || again.stale;
    if !stale {
        let (edited, playing) = remove_unless(root, &mut state, &plan, sink)?;
        removed = plan
            .removals
            .iter()
            .filter(|removal| !edited.contains(&removal.rel_path))
            .filter(|removal| !playing.contains(&removal.rel_path))
            .count();
        kept.extend(edited);
        deferred.extend(playing);
        clear_parts(root)?;
    }
    // Songs the plan would not touch because the user changed them.
    let changed = plan
        .kept_changed
        .iter()
        .filter_map(|id| have.tracks.get(id));
    kept.extend(changed.map(|track| track.rel_path.clone()));
    Ok(Report {
        added,
        removed,
        playlists,
        kept,
        deferred,
        stale,
        listens_sent,
        listens_refused,
        listens_unapplied: wanted.unapplied,
        listens_failed,
    })
}
