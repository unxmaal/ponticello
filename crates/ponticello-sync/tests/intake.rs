use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::Config;
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{Library, LibraryError, RawPlaylist};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;
use ponticello_sync::intake::take_in;
use ponticello_sync::model::TrackInfo;
use ponticello_sync::state::{Intent, State};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;

const INSTANCE: &str = "0a1b2c3d";
const ONE: &str = "Music/Artist/Album/01 One ~aaaaaaaa.mp3";
const TWO: &str = "Music/Artist/Album/02 Two ~bbbbbbbb.mp3";
const FIRST: &str = "tr-0a1b2c3d-0000000000000001";
const SECOND: &str = "tr-0a1b2c3d-0000000000000002";

fn intent(id: &str, rel_path: &str) -> Intent {
    Intent::Commit {
        track: TrackInfo {
            id: id.to_owned(),
            rev: "1-1".to_owned(),
            title: "Song".to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 200,
            size: 1,
            suffix: "mp3".to_owned(),
        },
        rel_path: rel_path.to_owned(),
        fingerprint: "f".to_owned(),
        replaces: None,
    }
}

fn id(n: u32) -> String {
    format!("{n:032x}")
}

// A line that has its times.
fn dated(n: u32, path: &str) -> Value {
    json!({
        "id": id(n), "path": path, "duration_ms": 200_000, "left_at_ms": 15_000,
        "end": "next", "started": 1_000 + n, "ended": 2_000 + n,
    })
}

// A line of a player that did not know the time.
fn undated(n: u32, boot: &str) -> Value {
    json!({
        "id": id(n), "path": ONE, "duration_ms": 200_000, "left_at_ms": 200_000,
        "end": "finished", "boot": boot, "started_ms": 40_000, "ended_ms": 60_000,
    })
}

fn listen(n: u32, track: &str) -> Listen {
    Listen {
        id: id(n),
        track: track.to_owned(),
        started: i64::from(1_000 + n),
        ended: i64::from(2_000 + n),
        duration_ms: 200_000,
        left_at_ms: 15_000,
        end: End::Next,
    }
}

fn text(lines: &[Value]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

struct Rig {
    home: TempDir,
    card: TempDir,
}

impl Rig {
    // A paired player with two songs, whose Mac is not there.
    fn new() -> Rig {
        let rig = Rig::unsynced();
        let mut state = State::open(&rig.state(), INSTANCE).unwrap();
        for (track, path) in [(FIRST, ONE), (SECOND, TWO)] {
            let n = state.begin(&intent(track, path)).unwrap();
            state.finish(n).unwrap();
        }
        rig
    }

    fn unsynced() -> Rig {
        let rig = Rig {
            home: tempdir().unwrap(),
            card: tempdir().unwrap(),
        };
        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = gone.local_addr().unwrap().port();
        drop(gone);
        rig.pair(&make_ca().unwrap(), port, new_key().unwrap());
        rig
    }

    fn pair(&self, ca: &Pem, port: u16, key: String) {
        let pairing = Pairing {
            version: 1,
            instance: INSTANCE.to_owned(),
            urls: urls(&["127.0.0.1".to_owned()], port),
            ca_pem: ca.cert.clone(),
            api_key: key,
            playlists: Vec::new(),
        };
        let json = serde_json::to_vec(&pairing).unwrap();
        fs::write(self.home.path().join("pairing.json"), json).unwrap();
    }

    fn state(&self) -> PathBuf {
        self.home.path().join("state.db")
    }

    fn file(&self) -> PathBuf {
        self.home.path().join("listens.jsonl")
    }

    fn history_file(&self) -> PathBuf {
        self.home.path().join("history.db")
    }

    fn history(&self) -> History {
        History::open(&self.history_file()).unwrap()
    }

    fn write(&self, text: &str) {
        fs::write(self.file(), text).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"));
        command
            .arg("--pairing")
            .arg(self.home.path().join("pairing.json"))
            .arg("--root")
            .arg(self.card.path())
            .arg("--state")
            .arg(self.state());
        command
    }

    fn pull(&self, more: &[&str]) -> Output {
        self.command()
            .arg("--listens")
            .arg(self.file())
            .arg("--history")
            .arg(self.history_file())
            .args(more)
            .output()
            .unwrap()
    }

    // A run that got as far as asking for the Mac.
    fn pull_without_mac(&self) {
        ends_with(&self.pull(&[]), 4);
    }
}

fn ends_with(output: &Output, code: i32) {
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{err}");
}

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("media".to_owned())
    }
}

struct Empty;

impl Library for Empty {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        Ok(Vec::new())
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        Err(LibraryError::PlaylistMissing(pid.to_owned()))
    }
}

// A Mac that only stores what it is sent.
fn mac(rig: &Rig) -> Runtime {
    let key = new_key().unwrap();
    let config = Config {
        instance: INSTANCE.to_owned(),
        listen: "127.0.0.1:0".to_owned(),
        names: vec!["127.0.0.1".to_owned()],
        playlists: Vec::new(),
        api_key_sha256: sha256_hex(key.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: Vec::new(),
        roots: Vec::new(),
    };
    let roots = Arc::new(Roots::new(Vec::new(), Box::new(Volume)));
    let ledger = Ledger::open(&rig.home.path().join("ledger.db"), INSTANCE).unwrap();
    let source = Source::new(
        Box::new(Empty),
        roots.clone(),
        &config,
        rig.home.path().join("snapshot.json"),
        Box::new(|| 0),
    )
    .with_history(ledger, None, Box::new(|| {}));
    let app = Arc::new(App {
        source,
        roots,
        config,
        gallery: None,
    });
    let ca = make_ca().unwrap();
    let leaf = make_leaf(&ca, &["127.0.0.1".to_owned()]).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    rig.pair(&ca, listener.local_addr().unwrap().port(), key);
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let cert = CertificateDer::from_pem_slice(leaf.cert.as_bytes()).unwrap();
    let private = PrivateKeyDer::from_pem_slice(leaf.key.as_bytes()).unwrap();
    let tls = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], private)
        .unwrap();
    listener.set_nonblocking(true).unwrap();
    let runtime = Runtime::new().unwrap();
    let server = {
        let _inside = runtime.enter();
        let tls = RustlsConfig::from_config(Arc::new(tls));
        axum_server::from_tcp_rustls(listener, tls).unwrap()
    };
    runtime.spawn(server.serve(router(app).into_make_service()));
    runtime
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    since.as_secs().try_into().unwrap()
}

#[test]
fn a_dated_line_becomes_a_listen() {
    let rig = Rig::new();
    // The card ignores case, so the second path is the second song.
    rig.write(&text(&[dated(1, ONE), dated(2, &TWO.to_uppercase())]));
    rig.pull_without_mac();
    let all = rig.history().all().unwrap();
    assert_eq!(all, [listen(1, FIRST), listen(2, SECOND)]);
}

#[test]
fn an_undated_line_waits() {
    let rig = Rig::new();
    rig.write(&text(&[undated(1, "a")]));
    rig.pull_without_mac();
    assert_eq!(rig.history().undated().unwrap(), 1);
    assert_eq!(rig.history().all().unwrap(), []);

    // Boot "a" is over by now; this run is in boot "b", 100 seconds old.
    let _mac = mac(&rig);
    rig.write(&text(&[undated(2, "b")]));
    let before = now();
    // It ends without playlists, after the listens were sent.
    ends_with(&rig.pull(&["--boot", "b", "--boot-ms", "100000"]), 4);
    let after = now();
    let ledger = Ledger::open(&rig.home.path().join("ledger.db"), INSTANCE).unwrap();
    let mut sent = ledger.pending().unwrap();
    sent.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(sent.len(), 2);
    let near = |at: i64, ago: i64| (before - ago..=after - ago).contains(&at);
    assert!(near(sent[0].started, 100), "{sent:?}");
    assert!(near(sent[0].ended, 100), "{sent:?}");
    assert!(near(sent[1].started, 60), "{sent:?}");
    assert!(near(sent[1].ended, 40), "{sent:?}");
    assert_eq!(rig.history().undated().unwrap(), 0);
}

#[test]
fn a_strange_path_is_dropped() {
    let rig = Rig::new();
    let strange = dated(2, "Music/Artist/Album/03 Three ~cccccccc.mp3");
    rig.write(&text(&[dated(1, ONE), strange, dated(3, TWO)]));
    rig.pull_without_mac();
    let all = rig.history().all().unwrap();
    assert_eq!(all, [listen(1, FIRST), listen(3, SECOND)]);
    assert!(!rig.file().exists());
}

#[test]
fn a_torn_last_line_is_dropped() {
    let rig = Rig::new();
    // Whole JSON, but the end of the line never came.
    rig.write(&format!("{}{}", text(&[dated(1, ONE)]), dated(2, TWO)));
    rig.pull_without_mac();
    assert_eq!(rig.history().all().unwrap(), [listen(1, FIRST)]);
}

#[test]
fn a_bad_line_does_not_stop_the_others() {
    let rig = Rig::new();
    let mut short = dated(2, ONE);
    short.as_object_mut().unwrap().remove("left_at_ms");
    let mut timeless = dated(3, ONE);
    timeless.as_object_mut().unwrap().remove("ended");
    let mut odd = dated(4, ONE);
    odd["end"] = json!("Next");
    let rest = text(&[short, timeless, odd, dated(5, TWO)]);
    rig.write(&format!("{}not json\n\n{rest}", text(&[dated(1, ONE)])));
    rig.pull_without_mac();
    let all = rig.history().all().unwrap();
    assert_eq!(all, [listen(1, FIRST), listen(5, SECOND)]);
    assert!(!rig.file().exists());
}

#[test]
fn the_file_goes_when_all_is_stored() {
    let rig = Rig::new();
    rig.write(&text(&[dated(1, ONE), undated(2, "a")]));
    rig.pull_without_mac();
    assert!(!rig.file().exists());
}

#[test]
fn a_failure_keeps_the_file() {
    let rig = Rig::new();
    drop(rig.history());
    let db = rusqlite::Connection::open(rig.history_file()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON undated BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .unwrap();
    // The first line can be stored, the second cannot.
    let lines = text(&[dated(1, ONE), undated(2, "a")]);
    rig.write(&lines);
    // The sync goes on, and ends only because the Mac is not there.
    ends_with(&rig.pull(&[]), 4);
    assert_eq!(fs::read_to_string(rig.file()).unwrap(), lines);
}

#[test]
fn twice_is_once() {
    let rig = Rig::new();
    let lines = text(&[dated(1, ONE), undated(2, "a")]);
    for _ in 0..2 {
        rig.write(&lines);
        rig.pull_without_mac();
        assert_eq!(rig.history().all().unwrap(), [listen(1, FIRST)]);
        assert_eq!(rig.history().undated().unwrap(), 1);
    }
    rig.write(&lines);
    let state = State::open(&rig.state(), INSTANCE).unwrap();
    let mut history = rig.history();
    assert_eq!(take_in(&rig.file(), &state, &mut history).unwrap(), 0);
    rig.write(&text(&[dated(3, TWO)]));
    assert_eq!(take_in(&rig.file(), &state, &mut history).unwrap(), 1);
}

#[test]
fn no_file_is_fine() {
    let rig = Rig::new();
    rig.pull_without_mac();
    assert_eq!(rig.history().all().unwrap(), []);
}

#[test]
fn a_song_that_a_cut_sync_left_unfinished_is_known() {
    let rig = Rig::unsynced();
    let mut state = State::open(&rig.state(), INSTANCE).unwrap();
    state.begin(&intent(FIRST, ONE)).unwrap();
    drop(state);
    rig.write(&text(&[dated(1, ONE)]));
    rig.pull_without_mac();
    assert_eq!(rig.history().all().unwrap(), [listen(1, FIRST)]);
}

#[test]
fn without_a_state_the_file_waits() {
    let rig = Rig::unsynced();
    let lines = text(&[dated(1, ONE)]);
    rig.write(&lines);
    rig.pull_without_mac();
    assert_eq!(fs::read_to_string(rig.file()).unwrap(), lines);
}

#[test]
fn half_an_option_is_an_arguments_failure() {
    let rig = Rig::new();
    let file = rig.file();
    let file = file.to_str().unwrap();
    let history = rig.history_file();
    let history = history.to_str().unwrap();
    let whole: &[&str] = &[
        "--listens",
        file,
        "--history",
        history,
        "--boot",
        "a",
        "--boot-ms",
        "1",
    ];
    ends_with(&rig.command().args(whole).output().unwrap(), 4);
    let halves: [&[&str]; 5] = [
        &["--listens", file],
        &["--history", history, "--boot", "a"],
        &["--history", history, "--boot-ms", "1"],
        &["--boot", "a", "--boot-ms", "1"],
        &["--history", history, "--boot", "a", "--boot-ms", "soon"],
    ];
    for half in halves {
        let output = rig.command().arg("--lines").args(half).output().unwrap();
        ends_with(&output, 2);
        let line: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(line["why"], "arguments", "{half:?}");
    }
}
