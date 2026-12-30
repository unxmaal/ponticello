use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_proto::photos::{photo_path, Photo, Photos};
use unicode_normalization::UnicodeNormalization;

use crate::files::inside;
use crate::model::{Event, Refusal, Sink, SyncError, TrackInfo};
use crate::names::clean;
use crate::provider::Provider;

const ASK_AGAIN: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct PhotoReport {
    pub added: usize,
    pub removed: usize,
    pub failed: usize,
}

struct Item<'a> {
    // under the folder
    rel: String,
    album: &'a str,
    photo: &'a Photo,
}

// The items in the order of the reply, and the keys of their paths.
type Wanted<'a> = (Vec<Item<'a>>, BTreeSet<String>);

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |error| SyncError::Storage(format!("{path:?}: {error}"))
}

fn go_on(cancel: &AtomicBool) -> Result<(), SyncError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(SyncError::Cancelled);
    }
    Ok(())
}

// FAT ignores case, and a file system may give a name back decomposed.
fn key(rel: &str) -> String {
    rel.nfc().collect::<String>().to_uppercase()
}

fn part_name(name: &str) -> Option<&str> {
    name.strip_suffix(".part.rev")
        .or_else(|| name.strip_suffix(".part"))
}

fn hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// ` ~` and 8 hex digits before `.jpg`, `.jpg.part` or the rev a download keeps beside its part.
fn short_id(name: &str) -> Option<&str> {
    let stem = part_name(name).unwrap_or(name).strip_suffix(".jpg")?;
    let (_, short) = stem.rsplit_once(" ~")?;
    (!name.starts_with('.') && hex(short, 8)).then_some(short)
}

// The first 8 digits of each failed id; what is not an id is ignored.
fn held(failed: &[String]) -> BTreeSet<&str> {
    failed.iter().filter_map(|id| failed_short(id)).collect()
}

fn failed_short(id: &str) -> Option<&str> {
    let (instance, digits) = id.strip_prefix("ph-")?.split_once('-')?;
    (!instance.is_empty() && hex(digits, 16)).then(|| digits.get(..8))?
}

// "" or "dddd-dd-dd dddddd"
fn dated(taken: &str) -> bool {
    let form = b"dddd-dd-dd dddddd";
    taken.is_empty()
        || taken.len() == form.len()
            && taken.bytes().zip(form).all(|(c, &f)| match f {
                b'd' => c.is_ascii_digit(),
                _ => c == f,
            })
}

fn ask(provider: &dyn Provider, cancel: &AtomicBool) -> Result<Photos, SyncError> {
    go_on(cancel)?;
    let mut reply = provider.photos()?;
    for _ in 0..ASK_AGAIN {
        if reply.pending == 0 {
            break;
        }
        go_on(cancel)?;
        let before = reply.pending;
        reply = provider.photos()?;
        if reply.pending >= before {
            break;
        }
    }
    Ok(reply)
}

fn names(photos: &Photos) -> Result<Wanted<'_>, SyncError> {
    let (mut items, mut keys) = (Vec::new(), BTreeSet::new());
    for album in &photos.albums {
        for photo in &album.photos {
            let refused = || SyncError::Source(format!("photo {:?}: strange name", photo.id));
            if !dated(&photo.taken) {
                return Err(refused());
            }
            let rel = photo_path(&album.name, photo, &clean);
            // The id is part of the name and comes from the source.
            if !matches!(rel.split('/').collect::<Vec<_>>()[..], [_, name] if short_id(name).is_some())
            {
                return Err(refused());
            }
            if keys.insert(key(&rel)) {
                items.push(Item {
                    rel,
                    album: &album.name,
                    photo,
                });
            }
        }
    }
    Ok((items, keys))
}

// Our files in the folder and in its album folders. Any link met is an error.
fn scan(folder: &Path, under: &str, found: &mut Vec<String>) -> Result<(), SyncError> {
    let at = folder.join(under);
    for entry in fs::read_dir(&at).map_err(storage(&at))? {
        let entry = entry.map_err(storage(&at))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        let kind = entry.file_type().map_err(storage(&path))?;
        if kind.is_symlink() {
            return Err(SyncError::Storage(format!("{path:?}: a link")));
        }
        let rel = match under {
            "" => name.to_owned(),
            under => format!("{under}/{name}"),
        };
        if kind.is_file() && short_id(name).is_some() {
            found.push(rel);
        } else if kind.is_dir() && under.is_empty() && !name.starts_with('.') {
            scan(folder, &rel, found)?;
        }
    }
    Ok(())
}

fn delete(path: &Path) -> Result<(), SyncError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(storage(path)(error)),
        _ => Ok(()),
    }
}

// The pictures that left, old parts, and the album folders that this empties.
fn remove(
    folder: &Path,
    found: &[String],
    wanted: &BTreeSet<String>,
    held: &BTreeSet<&str>,
) -> Result<usize, SyncError> {
    let mut removed = 0;
    let mut emptied = BTreeSet::new();
    for rel in found {
        let part = part_name(rel).is_some();
        let failed = short_id(rel).is_some_and(|short| held.contains(short));
        if failed || !part && wanted.contains(&key(rel)) {
            continue;
        }
        delete(&inside(folder, rel)?)?;
        removed += usize::from(!part);
        if let Some((album, _)) = rel.split_once('/') {
            emptied.insert(album);
        }
    }
    for album in emptied {
        let path = inside(folder, album)?;
        match fs::remove_dir(&path) {
            Err(error) if error.kind() != ErrorKind::DirectoryNotEmpty => {
                return Err(storage(&path)(error))
            }
            _ => {}
        }
    }
    Ok(removed)
}

fn fetch(
    folder: &Path,
    provider: &dyn Provider,
    Item { rel, album, photo }: &Item,
    cancel: &AtomicBool,
) -> Result<(), SyncError> {
    let path = inside(folder, rel)?;
    let part = inside(folder, &format!("{rel}.part"))?;
    let parent = path.parent().unwrap_or(folder);
    // Never `create_dir_all`: a missing card must stay missing.
    match fs::create_dir(parent) {
        Ok(()) => sync(folder)?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(storage(parent)(error)),
    }
    let track = TrackInfo {
        id: photo.id.clone(),
        rev: photo.rev.clone(),
        title: photo.name.clone(),
        artist: String::new(),
        album: (*album).to_owned(),
        album_artist: String::new(),
        track: 0,
        disc: 0,
        seconds: 0,
        size: photo.size,
        suffix: "jpg".to_owned(),
    };
    provider.download(&track, &part, cancel, &mut |_| {})?;
    sync(&part)?;
    let size = fs::metadata(&part).map_err(storage(&part))?.len();
    if size != photo.size {
        delete(&part)?;
        let why = format!("{}: {size} bytes, not {}", photo.id, photo.size);
        return Err(SyncError::Source(why));
    }
    fs::rename(&part, &path).map_err(storage(&path))?;
    sync(parent)
}

fn sync(path: &Path) -> Result<(), SyncError> {
    let opened = File::open(path).and_then(|file| file.sync_all());
    opened.map_err(storage(path))
}

pub fn sync_photos(
    folder: &Path,
    provider: &dyn Provider,
    free: &dyn Fn() -> u64,
    reserve: u64,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<PhotoReport, SyncError> {
    if !fs::symlink_metadata(folder)
        .map_err(storage(folder))?
        .is_dir()
    {
        return Err(SyncError::Storage(format!("{folder:?}: not a folder")));
    }
    let photos = ask(provider, cancel)?;
    let (wanted, keys) = names(&photos)?;
    let mut found = Vec::new();
    scan(folder, "", &mut found)?;
    let mut downloads = Vec::new();
    for item in &wanted {
        let there = fs::symlink_metadata(inside(folder, &item.rel)?);
        if !there.is_ok_and(|there| there.is_file() && there.len() == item.photo.size) {
            downloads.push(item);
        }
    }
    let bytes = downloads
        .iter()
        .fold(0u64, |sum, item| sum.saturating_add(item.photo.size));
    let needed = bytes.saturating_add(reserve);
    let free = free();
    // With nothing to fetch a full card must not stop the removals.
    if !downloads.is_empty() && needed > free {
        return Err(SyncError::Refused(Refusal::NoSpace { needed, free }));
    }
    go_on(cancel)?;
    let removed = if photos.pending == 0 {
        remove(folder, &found, &keys, &held(&photos.failed))?
    } else {
        0
    };
    let of = downloads.len();
    for (done, item) in downloads.iter().enumerate() {
        go_on(cancel)?;
        fetch(folder, provider, item, cancel)?;
        sink.event(Event::Photos { done: done + 1, of });
    }
    Ok(PhotoReport {
        added: of,
        removed,
        failed: photos.pending as usize + photos.failed.len(),
    })
}
