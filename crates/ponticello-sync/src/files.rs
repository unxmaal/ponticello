use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use ponticello_proto::hex::sha256_hex;

use crate::model::SyncError;

// A place where a test build can end the process, as a power cut would.
macro_rules! cut {
    ($name:literal) => {
        #[cfg(feature = "cuts")]
        crate::files::reached($name);
    };
}
pub(crate) use cut;

// PONTICELLO_CUT is a name, or "name#3" for the third time it is passed.
#[cfg(feature = "cuts")]
pub(crate) fn reached(name: &str) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PASSED: AtomicUsize = AtomicUsize::new(0);
    let Ok(wanted) = std::env::var("PONTICELLO_CUT") else {
        return;
    };
    let (wanted, nth) = wanted.split_once('#').unwrap_or((&wanted, "1"));
    if wanted == name && nth.parse() == Ok(PASSED.fetch_add(1, Ordering::SeqCst) + 1) {
        let myself = std::process::id().to_string();
        let _ = std::process::Command::new("/bin/kill")
            .args(["-9", &myself])
            .status();
        std::process::abort();
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    // Short whatever the target's length, and the same after a crash, so it is reused.
    let temp = dir.join(format!(".{}.tmp", short_name(name)));
    let written = write_new(&temp, bytes).and_then(|()| {
        cut!("temp.rename.before");
        fs::rename(&temp, path)?;
        cut!("temp.rename.after");
        Ok(())
    });
    if written.is_err() {
        // The write's own error is the one worth reporting.
        let _ = fs::remove_file(&temp);
        return written;
    }
    File::open(dir)?.sync_all()
}

fn short_name(name: &OsStr) -> String {
    let mut hash = sha256_hex(name.as_encoded_bytes());
    hash.truncate(8);
    hash
}

fn write_new(temp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    cut!("temp.delete.before");
    match fs::remove_file(temp) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    cut!("temp.delete.after");
    let mut file = File::create_new(temp)?;
    file.write_all(bytes)?;
    cut!("temp.written");
    file.sync_all()
}

pub fn fingerprint(path: &Path) -> std::io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    Ok((
        size,
        ponticello_proto::fingerprint::fingerprint(&mut file, size)?,
    ))
}

pub fn inside(root: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let refused = |why: &str| SyncError::Storage(format!("{rel:?}: {why}"));
    let mut path = root.to_path_buf();
    // Split by hand: `Path::components` silently drops a "." in the middle.
    for part in rel.split('/') {
        if matches!(part, "" | "." | "..") {
            return Err(refused("not a plain relative path"));
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_symlink() => return Err(refused("goes through a link")),
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(refused(&error.to_string()))
            }
            _ => {}
        }
    }
    Ok(path)
}
