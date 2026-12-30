use crate::library::LibraryError;
use crate::osa::MusicApp;
use serde::de::IgnoredAny;
use serde::Deserialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const SCRIPT: &str = include_str!("photos.js");
const LONG_SIDE: u32 = 1440;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub filename: String,
    pub taken: i64,
    pub width: u32,
    pub height: u32,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawAlbum {
    pub id: String,
    pub name: String,
    pub items: Vec<Item>,
}

pub trait PhotoBook: Send + Sync {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError>;
    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError>;
    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError>;
}

pub struct PhotosApp {
    pub osascript: PathBuf,
    pub sips: PathBuf,
    pub open: PathBuf,
    pub timeout: Duration,
}

impl PhotoBook for PhotosApp {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError> {
        let list: Vec<(String, String, IgnoredAny)> = parse(&self.ask(&["albums"], "")?)?;
        Ok(list.into_iter().map(|(id, name, _)| (id, name)).collect())
    }

    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError> {
        parse_album(&self.ask(&["album", id], id)?)
    }

    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "export-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let fresh = folder.join(&name);
        let made = folder.join(format!("{name}.jpg"));
        fs::create_dir(&fresh).map_err(failed)?;
        // What an earlier run left there must not pass for this picture.
        let _ = fs::remove_file(&made);
        let done = self.make(item, &fresh, &made);
        let _ = fs::remove_dir_all(&fresh);
        if done.is_err() {
            let _ = fs::remove_file(&made);
        }
        done.map(|()| made)
    }
}

impl PhotosApp {
    fn ask(&self, args: &[&str], id: &str) -> Result<String, LibraryError> {
        match self.script(args, id) {
            Err(LibraryError::NotRunning) => self.open_and_retry(args, id),
            answer => answer,
        }
    }

    fn script(&self, args: &[&str], id: &str) -> Result<String, LibraryError> {
        let runner = MusicApp {
            program: self.osascript.clone(),
            timeout: self.timeout,
            launch: false,
        };
        match runner.ask(SCRIPT, args, id) {
            Err(LibraryError::Failed(text)) if text.contains("PONTICELLO_ALBUM_MISSING") => {
                Err(LibraryError::PlaylistMissing(id.to_string()))
            }
            answer => answer,
        }
    }

    fn open_and_retry(&self, args: &[&str], id: &str) -> Result<String, LibraryError> {
        self.run(Command::new(&self.open).args(["-gja", "Photos"]))
            .map_err(|_| LibraryError::NotRunning)?;
        let start = Instant::now();
        loop {
            thread::sleep(Duration::from_secs(1));
            match self.script(args, id) {
                Err(LibraryError::NotRunning) if start.elapsed() < self.timeout => {}
                answer => return answer,
            }
        }
    }

    fn make(&self, item: &str, fresh: &Path, made: &Path) -> Result<(), LibraryError> {
        let folder = fresh
            .to_str()
            .ok_or_else(|| LibraryError::Failed("the folder is not UTF-8".to_string()))?;
        self.ask(&["export", item, folder], item)?;
        let given = only_file(fresh)?;
        let (width, height) = self.size(&given)?;
        let mut sips = Command::new(&self.sips);
        sips.args(["-s", "format", "jpeg", "-s", "formatOptions", "85"]);
        // -Z also enlarges.
        if width.max(height) > LONG_SIDE {
            sips.arg("-Z").arg(LONG_SIDE.to_string());
        }
        self.run(sips.arg(&given).arg("--out").arg(made))?;
        let bytes = fs::read(made).map_err(failed)?;
        let clean = cut_private(&bytes).map_err(|why| LibraryError::Failed(why.to_string()))?;
        fs::write(made, clean).map_err(failed)
    }

    fn size(&self, picture: &Path) -> Result<(u32, u32), LibraryError> {
        let mut sips = Command::new(&self.sips);
        sips.args(["-g", "pixelWidth", "-g", "pixelHeight"]);
        let text = self.run(sips.arg(picture))?;
        // sips ends with 0 and says <nil> for a file it cannot read.
        let side = |key| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(key)?.trim().parse().ok())
                .ok_or_else(|| LibraryError::Failed("sips gave no size".to_string()))
        };
        Ok((side("pixelWidth:")?, side("pixelHeight:")?))
    }

    // For programs whose output is far smaller than a pipe holds.
    fn run(&self, command: &mut Command) -> Result<String, LibraryError> {
        let start = Instant::now();
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(failed)? {
                break status;
            }
            if start.elapsed() >= self.timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err(LibraryError::Timeout);
            }
            thread::sleep(Duration::from_millis(10));
        };
        if !status.success() {
            return Err(LibraryError::Failed(format!(
                "a program ended with {status}"
            )));
        }
        let mut text = String::new();
        if let Some(mut output) = child.stdout.take() {
            output.read_to_string(&mut text).map_err(failed)?;
        }
        Ok(text)
    }
}

fn failed(error: std::io::Error) -> LibraryError {
    LibraryError::Failed(error.to_string())
}

fn parse<'a, T: Deserialize<'a>>(json: &'a str) -> Result<T, LibraryError> {
    serde_json::from_str(json).map_err(|e| LibraryError::Failed(e.to_string()))
}

#[derive(Deserialize)]
struct Columns {
    id: Vec<String>,
    filename: Vec<String>,
    taken: Vec<i64>,
    width: Vec<u32>,
    height: Vec<u32>,
    size: Vec<u64>,
}

#[derive(Deserialize)]
struct Wire {
    id: String,
    name: String,
    items: Columns,
}

fn parse_album(json: &str) -> Result<RawAlbum, LibraryError> {
    let wire: Wire = parse(json)?;
    let c = wire.items;
    let n = c.id.len();
    let lengths = [
        c.filename.len(),
        c.taken.len(),
        c.width.len(),
        c.height.len(),
        c.size.len(),
    ];
    if lengths.iter().any(|&len| len != n) {
        return Err(LibraryError::Failed(
            "album columns differ in length".to_string(),
        ));
    }
    let items = (0..n)
        .map(|i| Item {
            id: c.id[i].clone(),
            filename: c.filename[i].clone(),
            taken: c.taken[i],
            width: c.width[i],
            height: c.height[i],
            size: c.size[i],
        })
        .collect();
    Ok(RawAlbum {
        id: wire.id,
        name: wire.name,
        items,
    })
}

fn only_file(folder: &Path) -> Result<PathBuf, LibraryError> {
    let mut files = fs::read_dir(folder).map_err(failed)?;
    match (files.next(), files.next()) {
        (Some(file), None) => Ok(file.map_err(failed)?.path()),
        (None, _) => Err(LibraryError::Failed("Photos gave no file".to_string())),
        _ => Err(LibraryError::Failed("Photos gave two files".to_string())),
    }
}

const TORN: &str = "a torn JPEG";

// The file without what tells of place, camera or names; it ends where the picture ends.
fn cut_private(jpeg: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8]).ok_or("not a JPEG")?;
    let mut out = vec![0xff, 0xd8];
    loop {
        let marker = match *rest {
            [0xff, marker, ..] => marker,
            _ => return Err(TORN),
        };
        match marker {
            0xff => {
                rest = &rest[1..];
                continue;
            }
            0xd9 => {
                out.extend([0xff, 0xd9]);
                return Ok(out);
            }
            0x00 | 0x01 | 0xd0..=0xd8 => return Err(TORN),
            _ => {}
        }
        let length = match rest.get(2..4) {
            Some(&[high, low]) => usize::from(u16::from_be_bytes([high, low])),
            _ => return Err(TORN),
        };
        let segment = rest.get(..2 + length).ok_or(TORN)?;
        let body = segment.get(4..).ok_or(TORN)?;
        if marker == 0xe1 && asks_rotation(body) {
            return Err("the picture still asks to be turned");
        }
        let keep = match marker {
            0xe0 => true,
            0xe2 => body.starts_with(b"ICC_PROFILE\0"),
            0xee => body.starts_with(b"Adobe"),
            0xe1..=0xef | 0xfe => false,
            _ => true,
        };
        if keep {
            out.extend(segment);
        }
        rest = &rest[segment.len()..];
        if marker == 0xda {
            let data = rest
                .windows(2)
                .position(|pair| pair[0] == 0xff && !matches!(pair[1], 0x00 | 0xd0..=0xd7))
                .ok_or(TORN)?;
            out.extend(&rest[..data]);
            rest = &rest[data..];
        }
    }
}

// EXIF orientation 2 to 8, read from the first directory.
fn asks_rotation(app1: &[u8]) -> bool {
    let Some(tiff) = app1.strip_prefix(b"Exif\0\0") else {
        return false;
    };
    let little = tiff.starts_with(b"II");
    let number = |at: usize, bytes: usize| -> Option<usize> {
        let part = tiff.get(at..at.checked_add(bytes)?)?;
        let add = |sum, byte: &u8| sum * 256 + usize::from(*byte);
        Some(if little {
            part.iter().rev().fold(0, add)
        } else {
            part.iter().fold(0, add)
        })
    };
    let Some(directory) = number(4, 4) else {
        return false;
    };
    let entries = number(directory, 2).unwrap_or(0);
    (0..entries).any(|n| {
        let at = directory.saturating_add(2 + 12 * n);
        number(at, 2) == Some(0x0112) && matches!(number(at + 8, 2), Some(2..=8))
    })
}
