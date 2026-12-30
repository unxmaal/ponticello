use ponticello_bridge::config::RootConfig;
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::volumes::Volumes;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const OTHER: &str = "99999999-8888-7777-6666-555555555555";

struct Counting {
    asked: Arc<AtomicUsize>,
    answer: Arc<Mutex<String>>,
}

impl Volumes for Counting {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(self.answer.lock().expect("lock").clone())
    }
}

type Counted = (Roots, Arc<AtomicUsize>, Arc<Mutex<String>>);

fn roots(paths: &[&Path]) -> Counted {
    let asked = Arc::new(AtomicUsize::new(0));
    let answer = Arc::new(Mutex::new(UUID.to_string()));
    let configs = paths
        .iter()
        .map(|path| RootConfig {
            path: path.to_path_buf(),
            volume_uuid: UUID.to_string(),
        })
        .collect();
    let volumes = Counting {
        asked: asked.clone(),
        answer: answer.clone(),
    };
    (Roots::new(configs, Box::new(volumes)), asked, answer)
}

fn file(parent: &Path) -> PathBuf {
    let path = parent.join("a.mp3");
    fs::write(&path, b"hello").expect("file");
    path
}

#[test]
fn a_hundred_opens_ask_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = file(dir.path());
    let (roots, asked, _) = roots(&[dir.path()]);
    for _ in 0..100 {
        roots.open(&path).expect("opens");
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failure_is_not_remembered() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = file(dir.path());
    let (roots, _, answer) = roots(&[dir.path()]);
    *answer.lock().expect("lock") = OTHER.to_string();
    assert!(matches!(roots.open(&path), Err(RootError::WrongVolume(_))));
    assert!(matches!(roots.open(&path), Err(RootError::WrongVolume(_))));
    *answer.lock().expect("lock") = UUID.to_string();
    assert!(roots.open(&path).is_ok());
}

#[test]
fn verify_always_asks() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (roots, asked, _) = roots(&[dir.path()]);
    roots.verify().expect("verifies");
    roots.verify().expect("verifies");
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_missing_root_leaves_doubt() {
    let dir = tempfile::tempdir().expect("temp dir");
    let good = dir.path().join("Music");
    fs::create_dir(&good).expect("folder");
    let gone = dir.path().join("gone");
    let path = file(dir.path());
    let (roots, _, _) = roots(&[&good, &gone]);
    assert_eq!(roots.open(&path).err(), Some(RootError::NotMounted(gone)));
}
