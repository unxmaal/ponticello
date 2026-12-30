use crate::photobook::{Item, PhotoBook, RawAlbum};
use crate::roots::Opened;
use ponticello_proto::photos::{photo_id, Album, Photo, Photos};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const SECONDS_A_REQUEST: i64 = 30;
const REST: i64 = 3600;
const VIDEO: [&str; 8] = ["mov", "mp4", "m4v", "avi", "3gp", "mpg", "mpeg", "mts"];

pub struct Gallery {
    book: Box<dyn PhotoBook>,
    albums: Vec<String>,
    instance: String,
    folder: PathBuf,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    // Held for a whole request; the value is when each id last failed.
    failures: Mutex<BTreeMap<String, i64>>,
    // The ids the albums named at the last good reading; never held for long.
    named: Mutex<BTreeSet<String>>,
}

impl Gallery {
    pub fn new(
        book: Box<dyn PhotoBook>,
        albums: Vec<String>,
        instance: &str,
        folder: PathBuf,
        clock: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Gallery {
        Gallery {
            book,
            albums,
            instance: instance.to_string(),
            folder,
            clock,
            failures: Mutex::default(),
            named: Mutex::default(),
        }
    }

    pub fn photos(&self) -> Result<Photos, String> {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)
            .map_err(|e| e.to_string())?;
        let start = (self.clock)();
        let albums = self
            .albums
            .iter()
            .map(|id| self.book.album(id))
            .collect::<Result<Vec<RawAlbum>, _>>()
            .map_err(|e| format!("{e:?}"))?;

        let mut wanted = Vec::new();
        let mut named = BTreeSet::new();
        for item in albums.iter().flat_map(|a| &a.items) {
            let id = self.id(item);
            if !is_video(&item.filename) && named.insert(id.clone()) {
                wanted.push((id, item));
            }
        }
        *self.named.lock().unwrap_or_else(PoisonError::into_inner) = named.clone();
        self.sweep(&named).map_err(|e| e.to_string())?;
        failures.retain(|id, _| named.contains(id));

        let mut pending = 0;
        let mut failed = Vec::new();
        for (id, item) in wanted {
            let file = self.file(&id);
            if is_file(&file) {
                continue;
            }
            let now = (self.clock)();
            if failures.get(&id).is_some_and(|at| now - at < REST) {
                failed.push(id);
            } else if now - start >= SECONDS_A_REQUEST {
                pending += 1;
            } else if self.make(&item.id, &file) {
                failures.remove(&id);
            } else {
                failures.insert(id.clone(), (self.clock)());
                failed.push(id);
            }
        }

        let dates = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let albums = albums
            .into_iter()
            .map(|album| {
                let photos = album
                    .items
                    .iter()
                    .filter_map(|item| self.photo(item, &dates).transpose())
                    .collect::<Result<_, String>>()?;
                Ok(Album {
                    id: album.id,
                    name: album.name,
                    photos,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Photos {
            albums,
            pending,
            failed,
        })
    }

    pub fn open(&self, id: &str) -> Option<Opened> {
        let named = self.named.lock().unwrap_or_else(PoisonError::into_inner);
        if !named.contains(id) {
            return None;
        }
        drop(named);
        opened(&self.file(id))
    }

    fn id(&self, item: &Item) -> String {
        photo_id(
            &self.instance,
            &item.id,
            &item.filename,
            item.taken,
            item.width,
            item.height,
            item.size,
        )
    }

    fn file(&self, id: &str) -> PathBuf {
        let hex = id.rsplit('-').next().unwrap_or_default();
        self.folder.join(format!("{hex}.jpg"))
    }

    fn make(&self, item: &str, file: &Path) -> bool {
        self.book
            .export(item, &self.folder)
            .is_ok_and(|made| fs::rename(made, file).is_ok())
    }

    // Removes what a cut export left, and pictures of our own name form that no album names.
    fn sweep(&self, named: &BTreeSet<String>) -> std::io::Result<()> {
        let keep: BTreeSet<PathBuf> = named.iter().map(|id| self.file(id)).collect();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let folder = entry.file_type()?.is_dir();
            if name.starts_with("export-") && folder {
                fs::remove_dir_all(entry.path())?;
            } else if name.starts_with("export-")
                || (!folder && is_ours(name) && !keep.contains(&entry.path()))
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn photo(&self, item: &Item, dates: &Connection) -> Result<Option<Photo>, String> {
        let id = self.id(item);
        if is_video(&item.filename) {
            return Ok(None);
        }
        let Some(picture) = opened(&self.file(&id)) else {
            return Ok(None);
        };
        Ok(Some(Photo {
            id,
            name: item.filename.clone(),
            taken: local_time(dates, item.taken).map_err(|e| e.to_string())?,
            size: picture.size,
            rev: picture.rev(),
        }))
    }
}

pub fn is_video(filename: &str) -> bool {
    filename
        .rsplit_once('.')
        .is_some_and(|(_, suffix)| VIDEO.contains(&suffix.to_ascii_lowercase().as_str()))
}

fn is_ours(name: &str) -> bool {
    name.strip_suffix(".jpg").is_some_and(|hex| {
        hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

fn opened(path: &Path) -> Option<Opened> {
    if !is_file(path) {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    Some(Opened {
        size: meta.len(),
        mtime: meta.mtime(),
        file,
    })
}

// SQLite knows the local time zone; std does not.
fn local_time(dates: &Connection, taken: i64) -> rusqlite::Result<String> {
    if taken == 0 {
        return Ok(String::new());
    }
    let text: Option<String> = dates.query_row(
        "SELECT strftime('%Y-%m-%d %H%M%S', ?1, 'unixepoch', 'localtime')",
        [taken],
        |row| row.get(0),
    )?;
    Ok(text.unwrap_or_default())
}
