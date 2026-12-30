use crate::config::RootConfig;
use crate::volumes::Volumes;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

// O_NONBLOCK | O_NOFOLLOW_ANY: a pipe or link swapped in after the checks cannot block or be followed.
#[cfg(target_os = "macos")]
const OPEN_FLAGS: i32 = 0x0000_0004 | 0x2000_0000;
#[cfg(not(target_os = "macos"))]
const OPEN_FLAGS: i32 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootError {
    NotMounted(PathBuf),
    WrongVolume(PathBuf),
    Outside,
    NotAFile,
    Io(String),
}

#[derive(Debug)]
pub struct Opened {
    pub file: File,
    pub size: u64,
    pub mtime: i64,
}

impl Opened {
    pub fn rev(&self) -> String {
        format!("{}-{}", self.size, self.mtime)
    }
}

pub struct Roots {
    roots: Vec<RootConfig>,
    volumes: Box<dyn Volumes>,
    // For each root, the device number at the last good answer.
    good: Mutex<Vec<Option<u64>>>,
}

fn io(error: std::io::Error) -> RootError {
    RootError::Io(error.to_string())
}

fn canonical_root(root: &RootConfig) -> Result<PathBuf, RootError> {
    fs::canonicalize(&root.path).map_err(|_| RootError::NotMounted(root.path.clone()))
}

impl Roots {
    pub fn new(roots: Vec<RootConfig>, volumes: Box<dyn Volumes>) -> Roots {
        let good = Mutex::new(vec![None; roots.len()]);
        Roots {
            roots,
            volumes,
            good,
        }
    }

    pub fn verify(&self) -> Result<(), RootError> {
        self.good().fill(None);
        for (index, root) in self.roots.iter().enumerate() {
            let base = canonical_root(root)?;
            self.ask(index, &base, fs::metadata(&base).map_err(io)?.dev())?;
        }
        Ok(())
    }

    pub fn open(&self, path: &Path) -> Result<Opened, RootError> {
        let real = fs::canonicalize(path).map_err(io)?;
        let (index, base) = self.holding(&real)?;
        if !fs::metadata(&real).map_err(io)?.is_file() {
            return Err(RootError::NotAFile);
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_FLAGS)
            .open(&real)
            .map_err(io)?;
        let meta = file.metadata().map_err(io)?;
        if !meta.is_file() {
            return Err(RootError::NotAFile);
        }
        // Asked while the file is open, so its volume cannot be ejected and replaced meanwhile.
        let dev = fs::metadata(&base).map_err(io)?.dev();
        if self.good().get(index) != Some(&Some(dev)) {
            self.ask(index, &base, dev)?;
        }
        if dev != meta.dev() {
            return Err(RootError::WrongVolume(self.roots[index].path.clone()));
        }
        Ok(Opened {
            size: meta.len(),
            mtime: meta.mtime(),
            file,
        })
    }

    // A root that cannot be resolved leaves the answer in doubt, never `Outside`.
    fn holding(&self, real: &Path) -> Result<(usize, PathBuf), RootError> {
        let mut refusal = RootError::Outside;
        for (index, root) in self.roots.iter().enumerate() {
            match canonical_root(root) {
                Ok(base) if real.starts_with(&base) => return Ok((index, base)),
                Ok(_) => {}
                Err(error) => refusal = error,
            }
        }
        Err(refusal)
    }

    fn good(&self) -> MutexGuard<'_, Vec<Option<u64>>> {
        self.good.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, index: usize, base: &Path, dev: u64) -> Result<(), RootError> {
        let root = &self.roots[index];
        self.good()[index] = None;
        if self.volumes.uuid(base)? != root.volume_uuid {
            return Err(RootError::WrongVolume(root.path.clone()));
        }
        self.good()[index] = Some(dev);
        Ok(())
    }
}
