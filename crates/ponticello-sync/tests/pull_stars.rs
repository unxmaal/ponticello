use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::stars::StarBook;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::envelope;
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
    // Requests for stars, and whether the Mac is one from before them.
    asked: Arc<AtomicUsize>,
    old: Arc<Mutex<bool>>,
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
    if request.uri().path().contains("ponticelloStars") {
        gate.asked.fetch_add(1, Ordering::SeqCst);
        if *gate.old.lock().unwrap() {
            // What the router says to a method it does not have.
            return Json(envelope::failed(0, "unknown method")).into_response();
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

// Music.app's stars, by pid.
#[derive(Clone, Default)]
struct Book(Arc<Mutex<BTreeMap<String, u32>>>);

impl StarBook for Book {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        let mut stars = self.0.lock().unwrap();
        let mut done = Vec::new();
        for (pid, before, rating) in wishes {
            if stars.get(pid) == Some(before) {
                stars.insert(pid.clone(), *rating);
                done.push(pid.clone());
            }
        }
        Ok(done)
    }
}

struct Rig {
    library: FakeLibrary,
    clock: Arc<AtomicI64>,
    tracks: Vec<RawTrack>,
    key: String,
    allow: watch::Sender<usize>,
    held: Receiver<()>,
    book: Book,
    asked: Arc<AtomicUsize>,
    old: Arc<Mutex<bool>>,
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
    fn new(count: u8) -> Rig {
        let media = tempdir().unwrap();
        let tracks: Vec<RawTrack> = (1..=count)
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
            photo_albums: Vec::new(),
            roots: vec![RootConfig {
                path: media.path().to_path_buf(),
                volume_uuid: "media".to_owned(),
            }],
        };
        let roots = Arc::new(Roots::new(config.roots.clone(), Box::new(Volume)));
        let clock = Arc::new(AtomicI64::new(1_800_000_000));
        let theirs = clock.clone();
        let ledger = Ledger::open(&home.path().join("ledger.db"), INSTANCE).unwrap();
        let book = Book::default();
        // Every song is in the book, unrated.
        for track in &tracks {
            book.0.lock().unwrap().insert(track.pid.clone(), 0);
        }
        let source = Source::new(
            Box::new(library.clone()),
            roots.clone(),
            &config,
            home.path().join("snapshot.json"),
            Box::new(move || theirs.load(Ordering::SeqCst)),
        )
        .with_history(ledger, None, Box::new(|| {}))
        .with_stars(Box::new(book.clone()), false);
        let app = Arc::new(App {
            source,
            roots,
            config,
            gallery: None,
        });
        let ca = make_ca().unwrap();
        let names = ["127.0.0.1".to_owned()];
        let leaf = make_leaf(&ca, &names).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (allow, allowed) = watch::channel(usize::MAX);
        let (held_by, held) = mpsc::channel();
        let asked = Arc::new(AtomicUsize::new(0));
        let old = Arc::new(Mutex::new(false));
        let gate = Arc::new(Gate {
            seen: AtomicUsize::new(0),
            allowed,
            held: held_by,
            asked: asked.clone(),
            old: old.clone(),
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
        Rig {
            library,
            clock,
            tracks,
            key,
            allow,
            held,
            book,
            asked,
            old,
            _media: media,
            card: tempdir().unwrap(),
            home,
            _server: server,
        }
    }

    // The bridge asks Music at most once a minute, so the clock moves on too.
    fn keep(&self, count: usize) {
        self.library.set(vec![playlist(&self.tracks[..count])]);
        self.clock.fetch_add(61, Ordering::SeqCst);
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

    fn wait_for_a_held_download(&self) {
        assert_eq!(self.held.recv_timeout(LIMIT), Ok(()));
    }

    fn file(&self) -> PathBuf {
        self.home.path().join("stars.jsonl")
    }

    fn out(&self) -> PathBuf {
        self.home.path().join("stars-out.jsonl")
    }

    // With both options.
    fn starred(&self, more: &[&str]) -> Running {
        let (file, out) = (self.file(), self.out());
        let mut all = vec!["--stars", file.to_str().unwrap()];
        all.extend(["--stars-out", out.to_str().unwrap()]);
        all.extend(more);
        self.start(&all)
    }

    fn rate(&self, number: u8, rating: u32) {
        let pid = format!("{number:016X}");
        self.book.0.lock().unwrap().insert(pid, rating);
    }

    // The path on the card of the song with this number.
    fn song(&self, number: u8) -> String {
        let folder = self.card.path().join("Music/Artist/Album");
        let start = format!("{number:02} ");
        let name = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .find(|name| name.starts_with(&start))
            .unwrap();
        format!("Music/Artist/Album/{name}")
    }

    fn answers(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.out()).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn requests(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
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

    #[track_caller]
    fn event(&mut self, name: &str) -> Value {
        let line = self.next().unwrap_or_default();
        assert_eq!(line["event"], name, "{:?}", self.seen);
        line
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

fn with_stars(mut line: Value, given: u32, waiting: u32, broke: bool) -> Value {
    line["stars_given"] = json!(given);
    line["stars_written"] = json!(0);
    line["stars_waiting"] = json!(waiting);
    line["stars_failed"] = json!(broke);
    line
}

// Two songs rated in Music.app; the player has changed the second.
fn both_ways() -> Rig {
    let rig = Rig::new(3);
    assert_eq!(rig.start(&[]).result(), (done(3, 0, 1), Some(0)));
    rig.rate(1, 80);
    rig.rate(2, 40);
    let line = json!({ "path": rig.song(2), "rating": 100, "mac": 40 });
    fs::write(rig.file(), format!("{line}\n")).unwrap();
    rig
}

// As 2.7 says the player takes OUT in: only where its own value is still `was`.
fn take_in(rig: &Rig) {
    let mut own: BTreeMap<String, Value> = fs::read_to_string(rig.file())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|line| (line["path"].as_str().unwrap().to_owned(), line))
        .collect();
    for answer in rig.answers() {
        let path = answer["path"].as_str().unwrap().to_owned();
        let has = own.get(&path).map_or(Value::Null, |e| e["rating"].clone());
        if has == answer["was"] {
            let taken = json!({ "path": path, "rating": answer["rating"], "mac": answer["mac"] });
            own.insert(path, taken);
        }
    }
    let text: String = own.values().map(|line| format!("{line}\n")).collect();
    fs::write(rig.file(), text).unwrap();
}

#[test]
fn a_star_goes_both_ways() {
    let rig = both_ways();
    let result = rig.starred(&[]).result();
    let want = with_stars(done(0, 0, 0), 1, 1, false);
    assert_eq!(result, (want, Some(0)));
    let from_the_mac = json!({ "path": rig.song(1), "rating": 80, "mac": 80, "was": null });
    assert_eq!(rig.answers(), [from_the_mac]);
    assert_eq!(rig.requests(), 1);

    let (file, out) = (rig.file(), rig.out());
    let mut command = rig.command(rig.card.path(), &["--stars", file.to_str().unwrap()]);
    command.args(["--stars-out", out.to_str().unwrap()]);
    let output = command.stdin(Stdio::null()).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "+0 tracks, -0, 0 playlists\n1 star from the Mac\n1 star waiting for Music\n"
    );
}

#[test]
fn the_next_sync_agrees() {
    let rig = both_ways();
    let first = with_stars(done(0, 0, 0), 1, 1, false);
    assert_eq!(rig.starred(&[]).result(), (first, Some(0)));
    take_in(&rig);
    // The player's own wish still waits: nothing is written into Music.app.
    let second = with_stars(done(0, 0, 0), 0, 1, false);
    assert_eq!(rig.starred(&[]).result(), (second, Some(0)));
    assert_eq!(rig.answers(), Vec::<Value>::new());
}

#[test]
fn a_new_song_gets_its_star_at_once() {
    let rig = Rig::new(3);
    rig.keep(2);
    assert_eq!(rig.start(&[]).result(), (done(2, 0, 1), Some(0)));
    rig.keep(3);
    rig.rate(3, 60);
    let want = with_stars(done(1, 0, 1), 1, 0, false);
    assert_eq!(rig.starred(&[]).result(), (want, Some(0)));
    let new = json!({ "path": rig.song(3), "rating": 60, "mac": 60, "was": null });
    assert_eq!(rig.answers(), [new]);
}

#[test]
fn without_the_options_nothing_changes() {
    let rig = Rig::new(3);
    rig.rate(1, 80);
    assert_eq!(rig.start(&[]).result(), (done(3, 0, 1), Some(0)));
    assert_eq!(rig.requests(), 0);
    assert!(!rig.out().exists());
}

#[test]
fn one_option_alone_is_an_error() {
    let rig = Rig::new(3);
    let (file, out) = (rig.file(), rig.out());
    for alone in [("--stars", &file), ("--stars-out", &out)] {
        let run = rig.start(&[alone.0, alone.1.to_str().unwrap()]);
        assert_eq!(run.result(), (failed("arguments"), Some(2)));
    }
    assert_eq!(rig.requests(), 0);
}

#[test]
fn a_mac_that_does_not_know_stars() {
    let rig = Rig::new(3);
    rig.rate(1, 80);
    *rig.old.lock().unwrap() = true;
    let want = with_stars(done(3, 0, 1), 0, 0, true);
    assert_eq!(rig.starred(&[]).result(), (want, Some(0)));
    assert_eq!(rig.requests(), 1);
    assert!(!rig.out().exists());
}

#[test]
fn a_failed_sync_sends_no_stars() {
    let rig = Rig::new(3);
    let reserve = (1_u64 << 62).to_string();
    let (mut line, code) = rig.starred(&["--reserve", &reserve]).result();
    let fields = line.as_object_mut().unwrap();
    fields.remove("needed");
    fields.remove("free");
    assert_eq!((line, code), (failed("no_space"), Some(3)));
    assert_eq!(rig.requests(), 0);
    assert!(!rig.out().exists());
}

#[test]
fn a_cancelled_sync_sends_no_stars() {
    let rig = Rig::new(3);
    rig.hold_after(1);
    let mut run = rig.starred(&[]);
    run.event("checking");
    run.event("planned");
    rig.wait_for_a_held_download();
    run.say(b"cancel\n");
    assert_eq!(run.result(), (failed("cancelled"), Some(1)));
    assert_eq!(rig.requests(), 0);
    assert!(!rig.out().exists());
}

// No pairing, no card, no state: only what is given.
fn alone(args: &[&str]) -> (String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    (out, output.status.code())
}

#[test]
fn features_are_told() {
    let told = "{\"features\":[\"listens\",\"stars\",\"photos\"]}\n".to_owned();
    assert_eq!(alone(&["--features"]), (told, Some(0)));
}

#[test]
fn features_with_another_option_is_an_error() {
    let (out, code) = alone(&["--features", "--confirm-removals"]);
    assert_eq!((out, code), (String::new(), Some(2)));
    let (out, code) = alone(&["--lines", "--features"]);
    assert_eq!(code, Some(2), "{out}");
    let line: Value = serde_json::from_str(&out).unwrap_or_default();
    assert_eq!(line["why"], "arguments", "{out}");
}
