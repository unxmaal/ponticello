use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;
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

struct Rig {
    library: FakeLibrary,
    clock: Arc<AtomicI64>,
    tracks: Vec<RawTrack>,
    key: String,
    allow: watch::Sender<usize>,
    held: Receiver<()>,
    _media: TempDir,
    card: TempDir,
    home: TempDir,
    server: Option<Runtime>,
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
        let source = Source::new(
            Box::new(library.clone()),
            roots.clone(),
            &config,
            home.path().join("snapshot.json"),
            Box::new(move || theirs.load(Ordering::SeqCst)),
        );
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
        Rig {
            library,
            clock,
            tracks,
            key,
            allow,
            held,
            _media: media,
            card: tempdir().unwrap(),
            home,
            server: Some(server),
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

    fn start_at(&self, root: &Path, more: &[&str]) -> Running {
        let mut command = self.command(root, &["--lines"]);
        command.args(more);
        Running::new(command, &self.key)
    }

    fn start(&self, more: &[&str]) -> Running {
        self.start_at(self.card.path(), more)
    }

    fn hold_after(&self, downloads: usize) {
        self.allow.send(downloads).unwrap();
    }

    fn let_go(&self) {
        self.hold_after(usize::MAX);
    }

    fn wait_for_a_held_download(&self) {
        assert_eq!(self.held.recv_timeout(LIMIT), Ok(()));
    }

    fn bytes(&self) -> u64 {
        self.tracks.iter().map(|track| track.size).sum()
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

fn downloading(lines: &[Value]) -> Vec<&Value> {
    lines
        .iter()
        .filter(|line| line["event"] == "downloading")
        .collect()
}

#[test]
fn events_then_done() {
    let rig = Rig::new(3);
    let (lines, code) = rig.start(&[]).finish();
    assert_eq!(code, Some(0), "{lines:?}");
    let mut names: Vec<&str> = lines.iter().filter_map(|l| l["event"].as_str()).collect();
    names.dedup();
    assert_eq!(names, ["checking", "planned", "downloading", "finishing"]);
    assert_eq!(lines.len(), downloading(&lines).len() + 4, "{lines:?}");
    assert_eq!(lines[0], json!({ "event": "checking" }));
    let planned =
        json!({ "event": "planned", "downloads": 3, "bytes": rig.bytes(), "removals": 0 });
    assert_eq!(lines[1], planned);
    let last = json!({ "event": "downloading", "done": 3, "of": 3, "bytes": rig.bytes() });
    assert_eq!(downloading(&lines).last(), Some(&&last));
    assert_eq!(lines.last(), Some(&done(3, 0, 1)));
}

#[test]
fn lines_come_while_it_runs() {
    let rig = Rig::new(3);
    rig.hold_after(1);
    let mut run = rig.start(&[]);
    run.event("checking");
    run.event("planned");
    rig.wait_for_a_held_download();
    rig.let_go();
    assert_eq!(run.result(), (done(3, 0, 1), Some(0)));
}

#[test]
fn many_small_songs_make_few_lines() {
    let rig = Rig::new(200);
    let start = Instant::now();
    let (lines, code) = rig.start(&[]).finish();
    // One line each half second, the first and the last.
    let most = 2 + start.elapsed().as_millis() / 500;
    assert_eq!(code, Some(0), "{:?}", lines.last());
    let downloading = downloading(&lines);
    assert!(
        !downloading.is_empty() && downloading.len() as u128 <= most,
        "{} lines, at most {most}",
        downloading.len()
    );
    let last = downloading.last().unwrap();
    assert_eq!((&last["done"], &last["of"]), (&json!(200), &json!(200)));
}

#[test]
fn each_failure_has_its_word() {
    let mut rig = Rig::new(30);
    let fails = |run: Running, why: &str, code: i32| {
        assert_eq!(run.result(), (failed(why), Some(code)));
    };

    fails(rig.start(&["--nonsense"]), "arguments", 2);
    fails(rig.start(&["--reserve", "much"]), "arguments", 2);
    fails(
        rig.start_at(&rig.card.path().join("gone"), &[]),
        "storage",
        1,
    );

    let reserve: u64 = 1 << 62;
    let (mut line, code) = rig.start(&["--reserve", &reserve.to_string()]).result();
    let free = line.as_object_mut().unwrap().remove("free");
    assert!(free.and_then(|free| free.as_u64()).is_some(), "{line}");
    let mut want = failed("no_space");
    want["needed"] = json!(reserve + rig.bytes());
    assert_eq!((line, code), (want, Some(3)));

    fs::create_dir_all(rig.card.path().join(".ponticello")).unwrap();
    let lock = File::create(rig.card.path().join(".ponticello/lock")).unwrap();
    lock.try_lock().unwrap();
    fails(rig.start(&[]), "busy", 1);
    drop(lock);

    assert_eq!(rig.start(&[]).result(), (done(30, 0, 1), Some(0)));
    rig.keep(5);
    let mut want = failed("many_removals");
    want["count"] = json!(25);
    want["of"] = json!(30);
    assert_eq!(rig.start(&[]).result(), (want, Some(3)));

    let pairing = rig.home.path().join("pairing.json");
    let good = fs::read_to_string(&pairing).unwrap();
    fs::write(&pairing, good.replace(&rig.key, "not-the-key")).unwrap();
    fails(rig.start(&[]), "refused_key", 4);
    fs::write(&pairing, &good).unwrap();

    drop(rig.server.take());
    fails(rig.start(&[]), "unreachable", 4);

    fs::remove_file(&pairing).unwrap();
    fails(rig.start(&[]), "not_paired", 1);
}

#[test]
fn cancel_on_standard_input() {
    let rig = Rig::new(3);
    rig.hold_after(1);
    let mut run = rig.start(&[]);
    run.event("checking");
    run.event("planned");
    rig.wait_for_a_held_download();
    run.say(b"cancel\n");
    assert_eq!(run.result(), (failed("cancelled"), Some(1)));
}

#[test]
fn the_end_of_input_cancels() {
    let rig = Rig::new(3);
    rig.hold_after(1);
    let mut run = rig.start(&[]);
    run.event("checking");
    run.event("planned");
    rig.wait_for_a_held_download();
    run.input = None;
    assert_eq!(run.result(), (failed("cancelled"), Some(1)));
}

#[test]
fn nonsense_on_input_is_ignored() {
    let rig = Rig::new(3);
    rig.hold_after(1);
    let mut run = rig.start(&[]);
    run.say(b"nonsense\n\n{\ncancelled\n\xff\xfe\n{\"stop\":true}\n{\"playing\":null}\n");
    run.event("checking");
    run.event("planned");
    rig.wait_for_a_held_download();
    rig.let_go();
    assert_eq!(run.result(), (done(3, 0, 1), Some(0)));
}

#[test]
fn no_key_on_either_stream() {
    let mut rig = Rig::new(3);
    // `finish` looks at both streams of every run.
    rig.start(&[]).finish();
    rig.start(&[&rig.key]).finish();
    let pairing = rig.home.path().join("pairing.json");
    let good = fs::read_to_string(&pairing).unwrap();
    rig.start_at(&rig.card.path().join(&rig.key), &[]).finish();
    fs::write(&pairing, good.replace("https://", "http://")).unwrap();
    rig.start(&[]).finish();
    fs::write(&pairing, &good).unwrap();
    drop(rig.server.take());
    rig.start(&[]).finish();
}

#[test]
fn without_lines_nothing_changes() {
    let rig = Rig::new(3);
    let output = rig
        .command(rig.card.path(), &[])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{err}");
    assert_eq!(out, "+3 tracks, -0, 1 playlist\n");
}

const WAITS: &str = "the plays could not be handed over: they wait for the next sync";
const JUNK: &[u8] = b"not a database";
const LISTENS: &str = "{\"id\":\"0123456789abcdef0123456789abcdef\",\"path\":\"x\",\
\"duration_ms\":1,\"left_at_ms\":1,\"end\":\"finished\",\"boot\":\"a\",\
\"started_ms\":1,\"ended_ms\":2}\n";

// A history whose undated listens refuse to be changed in the way named.
fn stubborn(path: &Path, change: &str) {
    drop(History::open(path).unwrap());
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "CREATE TRIGGER full BEFORE {change} ON undated BEGIN SELECT RAISE(ABORT, 'full'); END"
    ))
    .unwrap();
}

// A run without --lines: what it printed, when it ended well.
fn text(rig: &Rig, more: &[&str]) -> String {
    let output = rig
        .command(rig.card.path(), more)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{err}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn songs(rig: &Rig) -> Vec<String> {
    let folder = rig.card.path().join("Music/Artist/Album");
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn a_broken_history_keeps_the_listens_file() {
    let rig = Rig::new(3);
    rig.keep(2);
    assert_eq!(rig.start(&[]).result(), (done(2, 0, 1), Some(0)));
    rig.keep(3);
    let history = rig.home.path().join("history.db");
    let listens = rig.home.path().join("listens.jsonl");
    fs::write(&history, JUNK).unwrap();
    fs::write(&listens, LISTENS).unwrap();

    let (history_arg, listens_arg) = (history.to_str().unwrap(), listens.to_str().unwrap());
    text(&rig, &["--history", history_arg, "--listens", listens_arg]);

    assert_eq!(songs(&rig).len(), 3);
    assert_eq!(fs::read_to_string(&listens).unwrap(), LISTENS);
    assert_eq!(fs::read(&history).unwrap(), JUNK);
}

#[test]
fn lines_name_it() {
    let rig = Rig::new(3);
    assert_eq!(rig.start(&[]).result(), (done(3, 0, 1), Some(0)));
    let mut waiting = done(0, 0, 0);
    waiting["listens_failed"] = json!(true);
    let history = rig.home.path().join("history.db");
    let file = history.to_str().unwrap();

    fs::write(&history, JUNK).unwrap();
    let run = rig.start(&["--history", file]);
    assert_eq!(run.result(), (waiting.clone(), Some(0)));

    // Only the dating fails: there is nothing to send.
    fs::remove_file(&history).unwrap();
    stubborn(&history, "DELETE");
    let listen = Listen {
        id: "1".to_owned(),
        track: "t".to_owned(),
        started: 0,
        ended: 0,
        duration_ms: 1,
        left_at_ms: 1,
        end: End::Finished,
    };
    let mut undated = History::open(&history).unwrap();
    undated.add_undated(&listen, "a", 1, 2).unwrap();
    drop(undated);
    let run = rig.start(&["--history", file, "--boot", "a", "--boot-ms", "9"]);
    assert_eq!(run.result(), (waiting, Some(0)));

    // A state that cannot be read is not a matter of the listens.
    let db = rusqlite::Connection::open(rig.home.path().join("state.db")).unwrap();
    db.execute("INSERT INTO past(rel_path, id) VALUES (x'00', 'tr')", [])
        .unwrap();
    drop(db);
    let listens = rig.home.path().join("listens.jsonl");
    fs::write(&listens, LISTENS).unwrap();
    let run = rig.start(&["--history", file, "--listens", listens.to_str().unwrap()]);
    assert_eq!(run.result(), (failed("state"), Some(1)));
    assert_eq!(fs::read_to_string(&listens).unwrap(), LISTENS);
}

#[test]
fn the_text_names_it() {
    let rig = Rig::new(3);
    let history = rig.home.path().join("history.db");
    let file = history.to_str().unwrap();
    let first = text(&rig, &["--history", file]);
    assert_eq!(first, "+3 tracks, -0, 1 playlist\n");
    let want = format!("+0 tracks, -0, 0 playlists\n{WAITS}\n");

    // Only the taking in fails: there is nothing to send.
    fs::remove_file(&history).unwrap();
    stubborn(&history, "INSERT");
    let listens = rig.home.path().join("listens.jsonl");
    // The path is a song's, so that the line is stored.
    let path = format!("Music/Artist/Album/{}", songs(&rig)[0]);
    let lines = LISTENS.replace("\"x\"", &json!(path).to_string());
    fs::write(&listens, &lines).unwrap();
    let both = ["--history", file, "--listens", listens.to_str().unwrap()];
    assert_eq!(text(&rig, &both), want);
    assert_eq!(fs::read_to_string(&listens).unwrap(), lines);

    fs::write(&history, JUNK).unwrap();
    assert_eq!(text(&rig, &["--history", file]), want);
}
