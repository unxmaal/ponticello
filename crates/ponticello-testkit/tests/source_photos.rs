use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use ponticello_proto::photos::{Photo, Photos};
use ponticello_sync::http::{load_pairing, Http};
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use tempfile::{tempdir, TempDir};

// Only a safety net: no test waits this long when the program is right.
const LIMIT: Duration = Duration::from_secs(20);
// 2008-06-14 15:30:12 UTC, the time zone the program is run in.
const TAKEN: u64 = 1_213_457_412;

fn lines(stream: impl Read + Send + 'static) -> Receiver<String> {
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let _ = sender.send(line);
        }
    });
    lines
}

struct Running {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    home: TempDir,
    _temporary: TempDir,
}

impl Running {
    fn start(photos: Option<&Path>) -> Running {
        let home = tempdir().unwrap();
        let temporary = tempdir().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-source"));
        command
            .args(["--port", "0", "--address", "localhost", "--pairing-out"])
            .arg(home.path().join("pairing.json"));
        if let Some(folder) = photos {
            command.arg("--photos").arg(folder);
        }
        let mut child = command
            .env("TMPDIR", temporary.path())
            .env("TZ", "UTC")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = lines(child.stdout.take().unwrap());
        let mut running = Running {
            child,
            input,
            output,
            home,
            _temporary: temporary,
        };
        let line = running.line();
        assert!(line.starts_with("ready "), "{line}");
        running
    }

    fn line(&mut self) -> String {
        match self.output.recv_timeout(LIMIT) {
            Ok(line) => line,
            Err(error) => panic!("assertion failed: no line: {error:?}"),
        }
    }

    fn say(&mut self, command: &str) {
        writeln!(self.input, "{command}").unwrap();
    }

    fn order(&mut self, command: &str) {
        self.say(command);
        assert_eq!(self.line(), format!("ok {command}"));
    }

    fn http(&self) -> Http {
        let pairing = load_pairing(&self.home.path().join("pairing.json")).unwrap();
        let mut http = Http::new(&pairing).unwrap();
        http.set_wait(Box::new(|_, _| {}));
        http
    }

    fn photos(&self) -> Photos {
        let reply = self.http().photos();
        assert!(reply.is_ok(), "assertion failed: {reply:?}");
        reply.unwrap()
    }

    fn download(&self, photo: &Photo) -> Vec<u8> {
        let folder = tempdir().unwrap();
        let part = folder.path().join("picture.part");
        let track = TrackInfo {
            id: photo.id.clone(),
            rev: photo.rev.clone(),
            title: photo.name.clone(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            track: 0,
            disc: 0,
            seconds: 0,
            size: photo.size,
            suffix: "jpg".to_owned(),
        };
        self.http()
            .download(&track, &part, &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        fs::read(part).unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn put(folder: &Path, path: &str, bytes: &[u8]) {
    let path = folder.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    let changed = UNIX_EPOCH + Duration::from_secs(TAKEN);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(changed)
        .unwrap();
}

// Every file under the folder, with its bytes.
fn all_files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for album in fs::read_dir(folder).unwrap() {
        let album = album.unwrap().path();
        if album.is_dir() {
            for file in fs::read_dir(album).unwrap() {
                let file = file.unwrap().path();
                found.push((file.display().to_string(), fs::read(file).unwrap()));
            }
        } else {
            found.push((album.display().to_string(), fs::read(album).unwrap()));
        }
    }
    found.sort();
    found
}

// Album id, album name, and the names of its pictures.
fn shape(photos: &Photos) -> Vec<(&str, &str, Vec<&str>)> {
    photos
        .albums
        .iter()
        .map(|album| {
            let names = album.photos.iter().map(|photo| photo.name.as_str());
            (album.id.as_str(), album.name.as_str(), names.collect())
        })
        .collect()
}

#[test]
fn its_folders_are_albums() {
    let folder = tempdir().unwrap();
    put(folder.path(), "Y2/b.jpg", b"second");
    put(folder.path(), "Y2/a.jpg", b"first");
    put(folder.path(), "Dogs/a.jpg", b"first");
    put(folder.path(), "Dogs/notes.txt", b"no picture");
    put(folder.path(), "Dogs/.hidden.jpg", b"no picture");
    put(folder.path(), "loose.jpg", b"in no album");
    let before = all_files(folder.path());
    let source = Running::start(Some(folder.path()));
    let photos = source.photos();
    assert_eq!(
        shape(&photos),
        [
            ("Dogs", "Dogs", vec!["a.jpg"]),
            ("Y2", "Y2", vec!["a.jpg", "b.jpg"]),
        ]
    );
    assert_eq!((photos.pending, photos.failed.len()), (0, 0));
    let dogs = &photos.albums[0].photos[0];
    let [first, second] = &photos.albums[1].photos[..] else {
        panic!("assertion failed: {photos:?}");
    };
    assert_eq!((first.taken.as_str(), first.size), ("2008-06-14 153012", 5));
    assert_eq!(second.size, 6);
    // The same name, size and time: only the path tells them apart.
    assert_ne!(dogs.id, first.id);
    assert_eq!(source.download(first), b"first");
    assert_eq!(source.download(second), b"second");
    assert_eq!(all_files(folder.path()), before);
}

#[test]
fn a_new_file_is_seen() {
    let folder = tempdir().unwrap();
    put(folder.path(), "Y2/a.jpg", b"first");
    let source = Running::start(Some(folder.path()));
    assert_eq!(shape(&source.photos()), [("Y2", "Y2", vec!["a.jpg"])]);
    put(folder.path(), "Y2/b.jpg", b"second");
    let photos = source.photos();
    assert_eq!(shape(&photos), [("Y2", "Y2", vec!["a.jpg", "b.jpg"])]);
    assert_eq!(source.download(&photos.albums[0].photos[1]), b"second");
}

#[test]
fn a_deleted_one_goes() {
    let folder = tempdir().unwrap();
    put(folder.path(), "Y2/a.jpg", b"first");
    put(folder.path(), "Y2/b.jpg", b"second");
    let source = Running::start(Some(folder.path()));
    assert_eq!(
        shape(&source.photos()),
        [("Y2", "Y2", vec!["a.jpg", "b.jpg"])]
    );
    fs::remove_file(folder.path().join("Y2/a.jpg")).unwrap();
    let photos = source.photos();
    assert_eq!(shape(&photos), [("Y2", "Y2", vec!["b.jpg"])]);
    // A failed one would stay on the player.
    assert_eq!((photos.pending, photos.failed), (0, Vec::new()));
}

#[test]
fn photos_can_fail() {
    let folder = tempdir().unwrap();
    put(folder.path(), "Y2/a.jpg", b"first");
    let mut source = Running::start(Some(folder.path()));
    source.order("fail_photos");
    let refused = source.http().photos();
    assert!(
        matches!(&refused, Err(SyncError::Source(why)) if why.contains("error 0:")),
        "{refused:?}"
    );
    source.order("serve_photos");
    assert_eq!(shape(&source.photos()), [("Y2", "Y2", vec!["a.jpg"])]);
}

#[test]
fn without_the_option_there_are_none() {
    let mut source = Running::start(None);
    assert_eq!(
        source.photos(),
        Photos {
            albums: Vec::new(),
            pending: 0,
            failed: Vec::new(),
        }
    );
    source.say("fail_photos");
    assert_eq!(source.line(), "unknown fail_photos");
}
