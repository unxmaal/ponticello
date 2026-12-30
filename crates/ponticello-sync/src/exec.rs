use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_proto::hex::sha256_hex;

use crate::files::{cut, fingerprint, inside, write_atomic};
use crate::model::{Download, Event, HavePlaylist, HaveTrack, Plan, Sink, SyncError};
use crate::provider::Provider;
use crate::state::{Intent, State};

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

// FAT ignores case
fn same_file(a: &str, b: &str) -> bool {
    a.to_uppercase() == b.to_uppercase()
}

// A missing card is never made: it would fill the storage underneath.
fn card(root: &Path) -> Result<(), SyncError> {
    if !fs::metadata(root).map_err(storage(root))?.is_dir() {
        return Err(SyncError::Storage(format!("{root:?}: not a folder")));
    }
    Ok(())
}

// A new name is safe from a power cut only when its folder is on the card too.
fn sync(path: &Path) -> Result<(), SyncError> {
    let opened = File::open(path).and_then(|file| file.sync_all());
    opened.map_err(storage(path))
}

fn sync_folder(path: &Path) -> Result<(), SyncError> {
    path.parent().map_or(Ok(()), sync)
}

// One level at a time, so that a card pulled during a sync is not made again.
fn folders(root: &Path, rel: &str) -> Result<(), SyncError> {
    let mut path = root.to_path_buf();
    let mut parts: Vec<&str> = rel.split('/').collect();
    parts.pop();
    for part in parts {
        path.push(part);
        cut!("folder.create.before");
        match fs::create_dir(&path) {
            Ok(()) => {
                cut!("folder.create.after");
                sync_folder(&path)?
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(storage(&path)(error)),
        }
    }
    Ok(())
}

/// The fingerprint of what is at `path`, if anything is.
fn found(path: &Path) -> Result<Option<String>, SyncError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        other => other.map_err(storage(path))?,
    };
    let (_, hash) = fingerprint(path).map_err(storage(path))?;
    Ok(Some(hash))
}

// Playing or next. `next` is asked twice: a line between two asks can move a song either way.
fn plays(sink: &dyn Sink, rel: &str) -> bool {
    let is = |held: Option<String>| held.is_some_and(|held| same_file(&held, rel));
    is(sink.next()) || is(sink.playing()) || is(sink.next())
}

enum Placed {
    Done,
    Kept,
    // the file that plays, left as it is
    Left(String),
}

#[allow(clippy::too_many_arguments)]
fn one(
    root: &Path,
    state: &mut State,
    provider: &dyn Provider,
    download: &Download,
    had: Option<&HaveTrack>,
    cancel: &AtomicBool,
    sink: &dyn Sink,
    progress: &mut dyn FnMut(u64),
) -> Result<Placed, SyncError> {
    let track = &download.track;
    let rel_path = &download.rel_path;
    let path = inside(root, rel_path)?;
    let replaced = match &download.replaces {
        Some(old) => Some((old, inside(root, old)?)),
        None => None,
    };
    // What the record says this track has at a path.
    let recorded = |rel: &str| {
        had.filter(|have| same_file(&have.rel_path, rel))
            .map(|have| have.fingerprint.as_str())
    };
    // The recorded file of this track, when this download would replace or delete it.
    let old = had.map(|have| have.rel_path.as_str()).filter(|old| {
        let replaces = download.replaces.as_deref();
        same_file(old, rel_path) || replaces.is_some_and(|gone| same_file(gone, old))
    });
    let playing = || {
        let Some(old) = old.filter(|old| plays(sink, old)) else {
            return Ok(None);
        };
        let there = found(&inside(root, old)?)?.is_some();
        Ok::<_, SyncError>(there.then(|| old.to_owned()))
    };
    let mut short = sha256_hex(track.id.as_bytes());
    short.truncate(8);
    let part_rel = format!(".ponticello/part/{short}.part");
    let part = inside(root, &part_rel)?;
    folders(root, &part_rel)?;
    // A file that is not ours and not this size cannot be the song: do not fetch it.
    if let Some(now) = found(&path)? {
        let size = fs::metadata(&path).map_err(storage(&path))?.len();
        if recorded(rel_path) != Some(now.as_str()) && size != track.size {
            return Ok(Placed::Kept);
        }
    }
    if let Some(old) = playing()? {
        return Ok(Placed::Left(old));
    }
    // A part that is left behind after an error here is for resuming.
    provider.download(track, &part, cancel, progress)?;
    sync(&part)?;
    let (size, new) = fingerprint(&part).map_err(storage(&part))?;
    let discard = || {
        cut!("part.discard.before");
        fs::remove_file(&part).map_err(storage(&part))?;
        cut!("part.discard.after");
        Ok::<_, SyncError>(())
    };
    if size != track.size {
        discard()?;
        let why = format!("{}: {size} bytes, not {}", track.id, track.size);
        return Err(SyncError::Source(why));
    }
    let there = found(&path)?;
    let ours = there.is_some() && there.as_deref() == recorded(rel_path);
    let adopt = !ours && there.as_ref() == Some(&new);
    if there.is_some() && !ours && !adopt {
        discard()?;
        return Ok(Placed::Kept);
    }
    folders(root, rel_path)?;
    let intent = state.begin(&Intent::Commit {
        track: track.clone(),
        rel_path: rel_path.clone(),
        fingerprint: new,
        replaces: download.replaces.clone(),
    })?;
    if let Some(old) = playing()? {
        state.abandon(intent)?;
        discard()?;
        return Ok(Placed::Left(old));
    }
    if adopt {
        discard()?;
    } else {
        cut!("part.rename.before");
        fs::rename(&part, &path).map_err(storage(&path))?;
        cut!("part.rename.after");
    }
    sync_folder(&path)?;
    sync_folder(&part)?;
    let mut emptied = None;
    if let Some((old, old_path)) = replaced {
        let unedited = || Ok::<_, SyncError>(found(&old_path)?.as_deref() == recorded(old));
        if !same_file(old, rel_path) && recorded(old).is_some() && unedited()? {
            if plays(sink, old) {
                // The new one goes again, so that the card is as the record says.
                if !adopt {
                    delete(&path)?;
                    prune(root, rel_path)?;
                }
                state.abandon(intent)?;
                return Ok(Placed::Left(old.clone()));
            }
            cut!("replace.delete-old.before");
            delete(&old_path)?;
            cut!("replace.delete-old.after");
            emptied = Some(old);
        }
    }
    if let Some(old) = emptied {
        prune(root, old)?;
    }
    state.finish(intent)?;
    Ok(Placed::Done)
}

pub fn download_all(
    root: &Path,
    state: &mut State,
    provider: &dyn Provider,
    plan: &Plan,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<Vec<String>, SyncError> {
    let (mut kept, left) = download_unless(root, state, provider, plan, cancel, sink)?;
    kept.extend(left);
    Ok(kept)
}

// As `download_all`, with the files left because they play apart from the other kept ones.
pub(crate) fn download_unless(
    root: &Path,
    state: &mut State,
    provider: &dyn Provider,
    plan: &Plan,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<(Vec<String>, Vec<String>), SyncError> {
    card(root)?;
    // A download changes only its own track's record, so one reading serves them all.
    let had = state.tracks()?;
    let of = plan.downloads.len();
    let mut bytes = 0;
    let mut kept = Vec::new();
    let mut left = Vec::new();
    for (done, download) in plan.downloads.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(SyncError::Cancelled);
        }
        let mut progress = |now| {
            sink.event(Event::Downloading {
                done,
                of,
                bytes: bytes + now,
            })
        };
        let had = had.get(&download.track.id);
        match one(
            root,
            state,
            provider,
            download,
            had,
            cancel,
            sink,
            &mut progress,
        )? {
            Placed::Done => {}
            Placed::Kept => kept.push(download.rel_path.clone()),
            Placed::Left(path) => left.push(path),
        }
        bytes += download.track.size;
        sink.event(Event::Downloading {
            done: done + 1,
            of,
            bytes,
        });
    }
    Ok((kept, left))
}

/// The hash of the playlist file at `path`, if there is one.
fn text_hash(path: &Path) -> Result<Option<String>, SyncError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(sha256_hex(&bytes))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(storage(path)(error)),
    }
}

pub fn write_playlists(
    root: &Path,
    state: &mut State,
    plan: &Plan,
) -> Result<Vec<String>, SyncError> {
    card(root)?;
    let had = state.playlists()?;
    let mut kept = Vec::new();
    for write in &plan.playlists {
        let rel_path = &write.rel_path;
        let path = inside(root, rel_path)?;
        let there = text_hash(&path)?;
        // The new text may be there already, written just before a cut.
        if there.as_ref() == Some(&write.hash) {
            let have = HavePlaylist {
                rel_path: rel_path.clone(),
                hash: write.hash.clone(),
            };
            state.put_playlist(&write.id, &have)?;
        } else {
            let recorded = had
                .get(&write.id)
                .filter(|have| same_file(&have.rel_path, rel_path))
                .map(|have| &have.hash);
            if there.is_some() && there.as_ref() != recorded {
                kept.push(rel_path.clone());
                continue;
            }
            folders(root, rel_path)?;
            let intent = state.begin(&Intent::WritePlaylist {
                id: write.id.clone(),
                rel_path: rel_path.clone(),
                hash: write.hash.clone(),
            })?;
            write_atomic(&path, write.text.as_bytes()).map_err(storage(&path))?;
            state.finish(intent)?;
        }
    }
    Ok(kept)
}

fn delete(path: &Path) -> Result<(), SyncError> {
    fs::remove_file(path).map_err(storage(path))?;
    sync_folder(path)
}

// The folders left empty by `rel`, up to but not the first one (`Music`).
pub(crate) fn prune(root: &Path, rel: &str) -> Result<(), SyncError> {
    let parts: Vec<&str> = rel.split('/').collect();
    for depth in (2..parts.len()).rev() {
        let folder = root.join(parts[..depth].join("/"));
        cut!("folder.prune.before");
        match fs::remove_dir(&folder) {
            Ok(()) => {
                cut!("folder.prune.after");
                sync_folder(&folder)?
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => break,
            Err(error) => return Err(storage(&folder)(error)),
        }
    }
    Ok(())
}

struct Nothing;

impl Sink for Nothing {
    fn event(&self, _event: Event) {}
}

pub fn remove_all(root: &Path, state: &mut State, plan: &Plan) -> Result<Vec<String>, SyncError> {
    Ok(remove_unless(root, state, plan, &Nothing)?.0)
}

// The second list is the songs left because they play.
pub(crate) fn remove_unless(
    root: &Path,
    state: &mut State,
    plan: &Plan,
    sink: &dyn Sink,
) -> Result<(Vec<String>, Vec<String>), SyncError> {
    card(root)?;
    for id in &plan.forget {
        state.forget(id)?;
    }
    let had = state.tracks()?;
    let mut kept = Vec::new();
    let mut left = Vec::new();
    for removal in &plan.removals {
        let rel_path = &removal.rel_path;
        let Some(have) = had
            .get(&removal.id)
            .filter(|have| same_file(&have.rel_path, rel_path))
        else {
            continue;
        };
        let path = inside(root, rel_path)?;
        let there = found(&path)?;
        if there.as_ref().is_some_and(|now| *now != have.fingerprint) {
            kept.push(rel_path.clone());
            continue;
        }
        // On a card that was pulled, every file looks deleted.
        card(root)?;
        let intent = state.begin(&Intent::Remove {
            id: removal.id.clone(),
            rel_path: rel_path.clone(),
        })?;
        if there.is_some() {
            if plays(sink, rel_path) {
                state.abandon(intent)?;
                left.push(rel_path.clone());
                continue;
            }
            cut!("remove.delete.before");
            delete(&path)?;
            cut!("remove.delete.after");
        }
        prune(root, rel_path)?;
        state.finish(intent)?;
    }
    let had = state.playlists()?;
    for removal in &plan.playlist_removals {
        let rel_path = &removal.rel_path;
        let Some(have) = had
            .get(&removal.id)
            .filter(|have| same_file(&have.rel_path, rel_path))
        else {
            continue;
        };
        let path = inside(root, rel_path)?;
        let there = text_hash(&path)?;
        if there.as_ref().is_some_and(|now| *now != have.hash) {
            kept.push(rel_path.clone());
            continue;
        }
        card(root)?;
        if there.is_some() {
            cut!("unlist.delete.before");
            delete(&path)?;
            cut!("unlist.delete.after");
        }
        state.drop_playlist(&removal.id)?;
    }
    Ok((kept, left))
}
