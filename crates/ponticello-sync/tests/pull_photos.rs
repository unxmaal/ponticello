use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::gallery::Gallery;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::photobook::{Item, PhotoBook, RawAlbum};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::mp3::silent;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;
use tokio::sync::watch;

const INSTANCE: &str = "0a1b2c3d";
const PLAYLIST: &str = "AAAAAAAAAAAAAAAA";
// Only a safety net: no test waits this long when the program is right.
const LIMIT: Duration = Duration::from_secs(20);

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("media".to_owned())
    }
}

// Lets `allowed` downloads through and holds the others until more are allowed.
struct Gate {
    seen: AtomicUsize,
    allowed: watch::Receiver<usize>,
    held: Sender<()>,
}

async fn hold(State(gate): State<Arc<Gate>>, request: Request, next: Next) -> Response {
    if request.uri().path().contains("download") {
        let number = gate.seen.fetch_add(1, Ordering::SeqCst) + 1;
        let mut allowed = gate.allowed.clone();
        if number > *allowed.borrow() {
            let _ = gate.held.send(());
            let _ = allowed.wait_for(|allowed| number <= *allowed).await;
        }
    }
    next.run(request).await
}

fn serve(listener: TcpListener, leaf: &Pem, app: Arc<App>, gate: Arc<Gate>) -> Runtime {
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let cert = CertificateDer::from_pem_slice(leaf.cert.as_bytes()).unwrap();
    let key = PrivateKeyDer::from_pem_slice(leaf.key.as_bytes()).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    listener.set_nonblocking(true).unwrap();
    let runtime = Runtime::new().unwrap();
    let server = {
        let _inside = runtime.enter();
        let config = RustlsConfig::from_config(Arc::new(config));
        axum_server::from_tcp_rustls(listener, config).unwrap()
    };
    let router = router(app).layer(from_fn_with_state(gate, hold));
    runtime.spawn(server.serve(router.into_make_service()));
    runtime
}

// Photos.app: one album, `Y2`, with pictures P1 to Pn.
#[derive(Clone, Default)]
struct Book {
    pictures: usize,
    // Requests that reached Photos.app.
    calls: Arc<AtomicUsize>,
    // The picture that never exports, and whether the album cannot be read.
    stuck: Option<usize>,
    silent: bool,
}

impl PhotoBook for Book {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![("A1".to_owned(), "Y2".to_owned())])
    }

    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.silent {
            return Err(LibraryError::Timeout);
        }
        let items = (1..=self.pictures)
            .map(|n| Item {
                id: format!("P{n}"),
                filename: format!("IMG_{n}.JPG"),
                taken: 0,
                width: 10,
                height: 10,
                size: 100,
            })
            .collect();
        Ok(RawAlbum {
            id: id.to_owned(),
            name: "Y2".to_owned(),
            items,
        })
    }

    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.stuck.is_some_and(|n| item == format!("P{n}")) {
            return Err(LibraryError::Failed("no file".to_owned()));
        }
        let made = folder.join("export-test.jpg");
        fs::write(&made, format!("the picture {item}")).unwrap();
        Ok(made)
    }
}

struct Rig {
    key: String,
    allow: watch::Sender<usize>,
    held: Receiver<()>,
    calls: Arc<AtomicUsize>,
    _media: TempDir,
    card: TempDir,
    home: TempDir,
    _server: Runtime,
}

fn playlist(tracks: &[RawTrack]) -> RawPlaylist {
    RawPlaylist {
        pid: PLAYLIST.to_owned(),
        name: "Y2 Sync".to_owned(),
        tracks: tracks.to_vec(),
    }
}

impl Rig {
    // Three songs, and the pictures of `book`.
    fn new(book: Book) -> Rig {
        let media = tempdir().unwrap();
        let tracks: Vec<RawTrack> = (1..=3_u8)
            .map(|n| {
                let path = media.path().join(format!("{n}.mp3"));
                let bytes = silent(1, n);
                fs::write(&path, &bytes).unwrap();
                RawTrack {
                    pid: format!("{n:016X}"),
                    name: format!("Song {n}"),
                    artist: "Artist".to_owned(),
                    album: "Album".to_owned(),
                    album_artist: String::new(),
                    track: u32::from(n),
                    disc: 1,
                    seconds: 1.5,
                    size: bytes.len() as u64,
                    kind: "MPEG audio file".to_owned(),
                    class: "fileTrack".to_owned(),
                    location: Some(path.to_str().unwrap().to_owned()),
                }
            })
            .collect();
        let library = FakeLibrary::new(vec![playlist(&tracks)]);
        let home = tempdir().unwrap();
        let key = new_key().unwrap();
        let config = Config {
            instance: INSTANCE.to_owned(),
            listen: "127.0.0.1:0".to_owned(),
            names: vec!["127.0.0.1".to_owned()],
            playlists: vec![PLAYLIST.to_owned()],
            api_key_sha256: sha256_hex(key.as_bytes()),
            launch_music: false,
            write_history: false,
            write_stars: false,
            photo_albums: vec!["A1".to_owned()],
            roots: vec![RootConfig {
                path: media.path().to_path_buf(),
                volume_uuid: "media".to_owned(),
            }],
        };
        let roots = Arc::new(Roots::new(config.roots.clone(), Box::new(Volume)));
        let source = Source::new(
            Box::new(library),
            roots.clone(),
            &config,
            home.path().join("snapshot.json"),
            Box::new(|| 1_800_000_000),
        );
        let calls = book.calls.clone();
        let gallery = Gallery::new(
            Box::new(book),
            config.photo_albums.clone(),
            INSTANCE,
            home.path().join("photos"),
            Box::new(|| 1_800_000_000),
        );
        let app = Arc::new(App {
            source,
            roots,
            config,
            gallery: Some(gallery),
        });
        let ca = make_ca().unwrap();
        let names = ["127.0.0.1".to_owned()];
        let leaf = make_leaf(&ca, &names).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (allow, allowed) = watch::channel(usize::MAX);
        let (held_by, held) = mpsc::channel();
        let gate = Arc::new(Gate {
            seen: AtomicUsize::new(0),
            allowed,
            held: held_by,
        });
        let server = serve(listener, &leaf, app, gate);
        let pairing = Pairing {
            version: 1,
            instance: INSTANCE.to_owned(),
            urls: urls(&names, port),
            ca_pem: ca.cert,
            api_key: key.clone(),
            playlists: vec![make_id(IdKind::Playlist, INSTANCE, PLAYLIST)],
        };
        let json = serde_json::to_vec(&pairing).unwrap();
        fs::write(home.path().join("pairing.json"), json).unwrap();
        let card = tempdir().unwrap();
        fs::create_dir_all(card.path().join("Photos/Mac")).unwrap();
        Rig {
            key,
            allow,
            held,
            calls,
            _media: media,
            card,
            home,
            _server: server,
        }
    }

    fn command(&self, root: &Path, more: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"));
        command
            .arg("--pairing")
            .arg(self.home.path().join("pairing.json"))
            .arg("--root")
            .arg(root)
            .arg("--state")
            .arg(self.home.path().join("state.db"))
            .args(more);
        command
    }

    fn start(&self, more: &[&str]) -> Running {
        let mut command = self.command(self.card.path(), &["--lines"]);
        command.args(more);
        Running::new(command, &self.key)
    }

    fn hold_after(&self, downloads: usize) {
        self.allow.send(downloads).unwrap();
    }

    fn folder(&self) -> PathBuf {
        self.card.path().join("Photos/Mac")
    }

    // With the option.
    fn pictured(&self, more: &[&str]) -> Running {
        let folder = self.folder();
        let mut all = vec!["--photos", folder.to_str().unwrap()];
        all.extend(more);
        self.start(&all)
    }

    // The names in the album's folder, in order; none when there is no folder.
    fn pictures(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.folder().join("Y2")) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn requests(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

struct Running {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
    errors: Option<JoinHandle<String>>,
    seen: Vec<Value>,
    key: String,
}

impl Running {
    fn new(mut command: Command, key: &str) -> Running {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let _ = sender.send(line.unwrap());
            }
        });
        let errors = thread::spawn(move || {
            let mut text = String::new();
            stderr.read_to_string(&mut text).unwrap();
            text
        });
        Running {
            child,
            input,
            output,
            errors: Some(errors),
            seen: Vec::new(),
            key: key.to_owned(),
        }
    }

    // None when the program closed its output.
    fn next(&mut self) -> Option<Value> {
        match self.output.recv_timeout(LIMIT) {
            Ok(line) => {
                assert!(!line.contains(&self.key), "{line}");
                let value: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|_| panic!("assertion failed: not JSON: {line}"));
                self.seen.push(value.clone());
                Some(value)
            }
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => panic!("no line in time: {:?}", self.seen),
        }
    }

    // A test goes on even when the program is already gone; what it printed shows why.
    fn say(&mut self, bytes: &[u8]) {
        let _ = self.input.as_mut().unwrap().write_all(bytes);
    }

    // Every line and the exit code. The input stays open unless the test closed it.
    fn finish(mut self) -> (Vec<Value>, Option<i32>) {
        while self.next().is_some() {}
        let code = self.child.wait().unwrap().code();
        let errors = self.errors.take().unwrap().join().unwrap();
        assert!(!errors.contains(&self.key), "{errors}");
        (std::mem::take(&mut self.seen), code)
    }

    // The last line, which is the only result, without its text for the log.
    #[track_caller]
    fn result(self) -> (Value, Option<i32>) {
        let (mut lines, code) = self.finish();
        let results = lines.iter().filter(|line| !line["result"].is_null());
        assert_eq!(results.count(), 1, "{lines:?}");
        let mut last = lines.pop().unwrap();
        assert!(!last["result"].is_null(), "{last}");
        last.as_object_mut().unwrap().remove("text");
        (last, code)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn done(added: usize, removed: usize, playlists: usize) -> Value {
    json!({
        "result": "done", "added": added, "removed": removed, "playlists": playlists,
        "kept": [], "deferred": [], "stale": false, "listens_sent": 0, "listens_unapplied": 0,
        "listens_failed": false, "listens_refused": 0,
    })
}

fn failed(why: &str) -> Value {
    json!({ "result": "failed", "why": why })
}

fn with_photos(mut line: Value, added: u32, removed: u32, left: u32, broke: bool) -> Value {
    line["photos_added"] = json!(added);
    line["photos_removed"] = json!(removed);
    line["photos_left"] = json!(left);
    line["photos_failed"] = json!(broke);
    line
}

fn book(pictures: usize) -> Book {
    Book {
        pictures,
        ..Book::default()
    }
}

#[test]
fn photos_come_with_a_sync() {
    let rig = Rig::new(Book {
        stuck: Some(3),
        ..book(3)
    });
    // Three that left the album.
    let gone = rig.folder().join("Y2");
    fs::create_dir(&gone).unwrap();
    for n in 0..3 {
        let name = format!("undated OLD ~0000000{n}.jpg");
        fs::write(gone.join(name), "old").unwrap();
    }
    let (mut lines, code) = rig.pictured(&[]).finish();
    let mut last = lines.pop().unwrap_or_default();
    if let Some(last) = last.as_object_mut() {
        last.remove("text");
    }
    let want = with_photos(done(3, 0, 1), 2, 3, 1, false);
    assert_eq!((last, code), (want, Some(0)), "{lines:?}");
    let at = |name: &str| lines.iter().position(|line| line["event"] == name);
    assert!(at("photos") > at("finishing"), "{lines:?}");
    let events: Vec<&Value> = lines.iter().filter(|l| l["event"] == "photos").collect();
    let want = json!({ "event": "photos", "done": 2, "of": 2 });
    assert_eq!(events.last(), Some(&&want), "{lines:?}");
    let names = rig.pictures();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names[0].starts_with("undated IMG_1 ~"), "{names:?}");
    assert!(names[1].starts_with("undated IMG_2 ~"), "{names:?}");
}

#[test]
fn without_the_option_nothing_changes() {
    let rig = Rig::new(book(2));
    let (lines, code) = rig.start(&[]).finish();
    assert_eq!(lines.last(), Some(&done(3, 0, 1)));
    assert_eq!(code, Some(0));
    assert!(lines.iter().all(|line| line["event"] != "photos"));
    assert_eq!(rig.requests(), 0);
    assert_eq!(rig.pictures(), Vec::<String>::new());
}

#[test]
fn photos_fail_and_the_music_stays_done() {
    let rig = Rig::new(Book {
        silent: true,
        ..book(2)
    });
    let want = with_photos(done(3, 0, 1), 0, 0, 0, true);
    assert_eq!(rig.pictured(&[]).result(), (want, Some(0)));
    assert!(rig.requests() > 0);
    assert_eq!(rig.pictures(), Vec::<String>::new());
}

#[test]
fn a_failed_sync_brings_no_photos() {
    let rig = Rig::new(book(2));
    let reserve = (1_u64 << 62).to_string();
    let (mut line, code) = rig.pictured(&["--reserve", &reserve]).result();
    let fields = line.as_object_mut().unwrap();
    fields.remove("needed");
    fields.remove("free");
    assert_eq!((line, code), (failed("no_space"), Some(3)));
    assert_eq!(rig.requests(), 0);
    assert_eq!(rig.pictures(), Vec::<String>::new());
}

#[test]
fn features_name_photos() {
    let output = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
        .arg("--features")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "{\"features\":[\"listens\",\"stars\",\"photos\"]}\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn cancelled_among_photos() {
    let rig = Rig::new(book(2));
    // The three songs pass; the first picture is held.
    rig.hold_after(3);
    let mut run = rig.pictured(&[]);
    // A program that ends early holds nothing, and its result says why.
    if rig.held.recv_timeout(LIMIT).is_ok() {
        run.say(b"cancel\n");
    }
    let want = with_photos(done(3, 0, 1), 0, 0, 0, true);
    assert_eq!(run.result(), (want, Some(0)));
}

#[test]
fn the_summary_tells() {
    let rig = Rig::new(book(2));
    let folder = rig.folder();
    let mut command = rig.command(rig.card.path(), &["--photos", folder.to_str().unwrap()]);
    let output = command.stdin(Stdio::null()).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "+3 tracks, -0, 1 playlist\n2 photos added, 0 removed\n"
    );
    assert_eq!(output.status.code(), Some(0));
}
