use ponticello_bridge::config::RootConfig;
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::volumes::Volumes;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const OTHER: &str = "99999999-8888-7777-6666-555555555555";

struct Fake(Arc<Mutex<String>>);

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(self.0.lock().expect("lock").clone())
    }
}

fn roots(paths: &[&Path]) -> (Roots, Arc<Mutex<String>>) {
    let uuid = Arc::new(Mutex::new(UUID.to_string()));
    let configs = paths
        .iter()
        .map(|path| RootConfig {
            path: path.to_path_buf(),
            volume_uuid: UUID.to_string(),
        })
        .collect();
    (Roots::new(configs, Box::new(Fake(uuid.clone()))), uuid)
}

fn folder(parent: &Path, name: &str) -> PathBuf {
    let path = parent.join(name);
    fs::create_dir(&path).expect("folder");
    path
}

fn file(parent: &Path, name: &str) -> PathBuf {
    let path = parent.join(name);
    fs::write(&path, b"hello").expect("file");
    path
}

#[test]
fn opens_a_file_below_a_root() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = file(&folder(&root, "album"), "a.mp3");
    File::options()
        .write(true)
        .open(&path)
        .expect("file opens")
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        .expect("time is set");
    let (roots, _) = roots(&[&root]);
    let mut opened = roots.open(&path).expect("opens");
    assert_eq!(opened.size, 5);
    assert_eq!(opened.mtime, 1_700_000_000);
    assert_eq!(opened.rev(), "5-1700000000");
    let mut text = String::new();
    opened.file.read_to_string(&mut text).expect("reads");
    assert_eq!(text, "hello");
}

#[test]
fn a_second_root_works() {
    let dir = tempfile::tempdir().expect("temp dir");
    let first = folder(dir.path(), "first");
    let second = folder(dir.path(), "second");
    let path = file(&second, "a.mp3");
    let (roots, _) = roots(&[&first, &second]);
    assert_eq!(roots.open(&path).expect("opens").size, 5);
}

#[test]
fn outside_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = file(dir.path(), "other.mp3");
    let (roots, _) = roots(&[&root]);
    assert_eq!(roots.open(&path).err(), Some(RootError::Outside));
}

#[test]
fn dot_dot_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    file(dir.path(), "other.mp3");
    let (roots, _) = roots(&[&root]);
    let path = root.join("../other.mp3");
    assert_eq!(roots.open(&path).err(), Some(RootError::Outside));
}

#[test]
fn a_link_out_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let target = file(dir.path(), "other.mp3");
    let link = root.join("link.mp3");
    std::os::unix::fs::symlink(&target, &link).expect("link");
    let (roots, _) = roots(&[&root]);
    assert_eq!(roots.open(&link).err(), Some(RootError::Outside));
}

#[test]
fn a_root_with_the_same_start_is_outside() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = file(&folder(dir.path(), "Music2"), "a.mp3");
    let (roots, _) = roots(&[&root]);
    assert_eq!(roots.open(&path).err(), Some(RootError::Outside));
}

#[test]
fn a_folder_is_not_a_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = folder(&root, "album");
    let (roots, _) = roots(&[&root]);
    assert_eq!(roots.open(&path).err(), Some(RootError::NotAFile));
}

#[test]
fn a_pipe_is_not_a_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = root.join("pipe.mp3");
    let made = Command::new("mkfifo").arg(&path).status().expect("mkfifo");
    assert!(made.success());
    let (roots, _) = roots(&[&root]);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(roots.open(&path).err()));
    let answer = receive
        .recv_timeout(Duration::from_secs(10))
        .expect("open returns at once");
    assert_eq!(answer, Some(RootError::NotAFile));
}

#[test]
fn verify_wants_the_right_volume() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let (roots, uuid) = roots(&[&root]);
    *uuid.lock().expect("lock") = OTHER.to_string();
    assert!(matches!(roots.verify(), Err(RootError::WrongVolume(_))));
}

#[test]
fn verify_wants_the_root_to_exist() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (roots, _) = roots(&[&dir.path().join("Music")]);
    assert!(matches!(roots.verify(), Err(RootError::NotMounted(_))));
}

#[test]
fn open_checks_the_volume_too() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let path = file(&root, "a.mp3");
    let (roots, uuid) = roots(&[&root]);
    *uuid.lock().expect("lock") = OTHER.to_string();
    assert!(matches!(roots.open(&path), Err(RootError::WrongVolume(_))));
}

#[test]
fn a_missing_file_is_io() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = folder(dir.path(), "Music");
    let (roots, _) = roots(&[&root]);
    assert!(matches!(
        roots.open(&root.join("gone.mp3")),
        Err(RootError::Io(_))
    ));
}
