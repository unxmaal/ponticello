use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;

use ponticello_proto::hex::sha256_hex;

use crate::exec::prune;
use crate::files::{cut, fingerprint, inside};
use crate::model::SyncError;
use crate::state::{Intent, State};

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

fn card(root: &Path) -> Result<(), SyncError> {
    if !fs::metadata(root).map_err(storage(root))?.is_dir() {
        return Err(SyncError::Storage(format!("{root:?}: not a folder")));
    }
    Ok(())
}

fn present(path: &Path) -> Result<bool, SyncError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(storage(path)(error)),
    }
}

fn holds(path: &Path, wanted: &str) -> Result<bool, SyncError> {
    Ok(present(path)? && fingerprint(path).map_err(storage(path))?.1 == wanted)
}

// What a sync left in memory must be on the card before the record says so.
fn sync_folder(path: &Path) -> Result<(), SyncError> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    match File::open(folder).and_then(|folder| folder.sync_all()) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(storage(folder)(error)),
        _ => Ok(()),
    }
}

pub fn recover(root: &Path, state: &mut State) -> Result<(), SyncError> {
    card(root)?;
    for (n, intent) in state.intents()? {
        let done = match &intent {
            Intent::Commit {
                track,
                rel_path,
                fingerprint,
                replaces,
            } => {
                let path = inside(root, rel_path)?;
                let mut short = sha256_hex(track.id.as_bytes());
                short.truncate(8);
                let part = inside(root, &format!(".ponticello/part/{short}.part"))?;
                // A part still there means no rename, even if the old version has this fingerprint.
                let renamed = !present(&part)? && holds(&path, fingerprint)?;
                // FAT ignores case
                let old = replaces
                    .as_ref()
                    .filter(|old| old.to_uppercase() != rel_path.to_uppercase());
                if let (true, Some(old)) = (renamed, old) {
                    let old_path = inside(root, old)?;
                    let had = state.tracks()?;
                    let recorded = had
                        .get(&track.id)
                        .filter(|have| have.rel_path.to_uppercase() == old.to_uppercase());
                    if let Some(have) = recorded {
                        if holds(&old_path, &have.fingerprint)? {
                            cut!("recover.delete-old.before");
                            fs::remove_file(&old_path).map_err(storage(&old_path))?;
                            cut!("recover.delete-old.after");
                            sync_folder(&old_path)?;
                        }
                    }
                    prune(root, old)?;
                }
                if renamed {
                    sync_folder(&path)?;
                }
                renamed
            }
            Intent::Remove { id: _, rel_path } => {
                let path = inside(root, rel_path)?;
                let gone = !present(&path)?;
                if gone {
                    sync_folder(&path)?;
                    prune(root, rel_path)?;
                }
                gone
            }
            Intent::WritePlaylist {
                id: _,
                rel_path,
                hash,
            } => {
                let path = inside(root, rel_path)?;
                let written = present(&path)?
                    && sha256_hex(&fs::read(&path).map_err(storage(&path))?) == *hash;
                if written {
                    sync_folder(&path)?;
                }
                written
            }
        };
        // On a card that was pulled, every file looks missing.
        card(root)?;
        cut!("recover.record.before");
        if done {
            state.finish(n)?;
        } else {
            state.abandon(n)?;
        }
        cut!("recover.record.after");
    }
    Ok(())
}
