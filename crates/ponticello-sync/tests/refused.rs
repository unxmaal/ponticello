use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{Library, LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen};
use ponticello_sync::history::History;
use ponticello_sync::intake::take_in;
use ponticello_sync::model::TrackInfo;
use ponticello_sync::state::{Intent, State};
use ponticello_testkit::mp3::silent;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;

const INSTANCE: &str = "0a1b2c3d";
const PLAYLIST: &str = "AAAAAAAAAAAAAAAA";
const PID: &str = "0000000000000001";
const PATH: &str = "Music/Artist/Album/01 One ~aaaaaaaa.mp3";
const GOOD: &str = "0123456789abcdef0123456789abcdef";

// What a free id has to become.
fn made(text: &str) -> String {
    sha256_hex(text.as_bytes())[..32].to_owned()
}

fn line(id: &str, path: &str) -> String {
    let line = json!({
        "id": id, "path": path, "duration_ms": 200_000, "left_at_ms": 200_000,
        "end": "finished", "started": 1_000, "ended": 1_200,
    });
    format!("{line}\n")
}

// A player that has one song, and no Mac.
struct Player {
    home: TempDir,
    state: State,
    history: History,
}

impl Player {
    fn new() -> Player {
        let home = tempdir().unwrap();
        let mut state = State::open(&home.path().join("state.db"), INSTANCE).unwrap();
        let commit = Intent::Commit {
            track: TrackInfo {
                id: make_id(IdKind::Track, INSTANCE, PID),
                rev: "1-1".to_owned(),
                title: "One".to_owned(),
                artist: "Artist".to_owned(),
                album: "Album".to_owned(),
                album_artist: String::new(),
                track: 1,
                disc: 1,
                seconds: 200,
                size: 1,
                suffix: "mp3".to_owned(),
            },
            rel_path: PATH.to_owned(),
            fingerprint: "f".to_owned(),
            replaces: None,
        };
        let n = state.begin(&commit).unwrap();
        state.finish(n).unwrap();
        let history = History::open(&home.path().join("history.db")).unwrap();
        Player {
            home,
            state,
            history,
        }
    }

    fn take(&mut self, lines: &str) -> usize {
        let file = self.home.path().join("listens.jsonl");
        fs::write(&file, lines).unwrap();
        take_in(&file, &self.state, &mut self.history).unwrap()
    }

    fn ids(&self) -> Vec<String> {
        let all = self.history.all().unwrap();
        sorted(all.into_iter().map(|listen| listen.id).collect())
    }
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("media".to_owned())
    }
}

struct OneSong(RawTrack);

impl Library for OneSong {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        Ok(vec![(PLAYLIST.to_owned(), "Y2 Sync".to_owned())])
    }

    fn playlist(&self, _pid: &str) -> Result<RawPlaylist, LibraryError> {
        Ok(RawPlaylist {
            pid: PLAYLIST.to_owned(),
            name: "Y2 Sync".to_owned(),
            tracks: vec![self.0.clone()],
        })
    }
}

fn serve(listener: TcpListener, leaf: &Pem, app: Arc<App>) -> Runtime {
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
    runtime.spawn(server.serve(router(app).into_make_service()));
    runtime
}

// The bridge's own router and ledger, and a paired player that has synced once.
struct Rig {
    _media: TempDir,
    card: TempDir,
    home: TempDir,
    _server: Runtime,
}

impl Rig {
    fn new() -> Rig {
        let media = tempdir().unwrap();
        let path = media.path().join("1.mp3");
        let bytes = silent(2, 1);
        fs::write(&path, &bytes).unwrap();
        let track = RawTrack {
            pid: PID.to_owned(),
            name: "One".to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 200.0,
            size: bytes.len() as u64,
            kind: "MPEG audio file".to_owned(),
            class: "fileTrack".to_owned(),
            location: Some(path.to_str().unwrap().to_owned()),
        };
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
        let ledger = Ledger::open(&home.path().join("ledger.db"), INSTANCE).unwrap();
        let source = Source::new(
            Box::new(OneSong(track)),
            roots.clone(),
            &config,
            home.path().join("snapshot.json"),
            Box::new(|| 1_800_000_000),
        )
        .with_history(ledger, None, Box::new(|| {}));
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
        let server = serve(listener, &leaf, app);
        let pairing = Pairing {
            version: 1,
            instance: INSTANCE.to_owned(),
            urls: urls(&names, port),
            ca_pem: ca.cert,
            api_key: key,
            playlists: vec![make_id(IdKind::Playlist, INSTANCE, PLAYLIST)],
        };
        let json = serde_json::to_vec(&pairing).unwrap();
        fs::write(home.path().join("pairing.json"), json).unwrap();
        let rig = Rig {
            _media: media,
            card: tempdir().unwrap(),
            home,
            _server: server,
        };
        rig.pull(&[]);
        rig
    }

    fn file(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    // The standard output of a run with a history that ended well.
    fn pull(&self, more: &[&str]) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
            .arg("--pairing")
            .arg(self.file("pairing.json"))
            .arg("--root")
            .arg(self.card.path())
            .arg("--state")
            .arg(self.file("state.db"))
            .arg("--history")
            .arg(self.file("history.db"))
            .args(more)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Its end would cancel, so it stays open until the program has ended.
        let input = child.stdin.take();
        let output = child.wait_with_output().unwrap();
        drop(input);
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(output.status.code(), Some(0), "{out}{err}");
        out
    }

    fn done(&self, more: &[&str]) -> Value {
        let out = self.pull(&[&["--lines"], more].concat());
        serde_json::from_str(out.lines().last().unwrap()).unwrap()
    }

    // The path of the song on the card, as the player names it.
    fn song(&self) -> String {
        let folder = "Music/Artist/Album";
        let mut entries = fs::read_dir(self.card.path().join(folder)).unwrap();
        let name = entries.next().unwrap().unwrap().file_name();
        format!("{folder}/{}", name.to_str().unwrap())
    }

    fn history(&self) -> History {
        History::open(&self.file("history.db")).unwrap()
    }

    // The ids the Mac keeps.
    fn ledger(&self) -> Vec<String> {
        let ledger = Ledger::open(&self.file("ledger.db"), INSTANCE).unwrap();
        let pending = ledger.pending().unwrap();
        sorted(pending.into_iter().map(|listen| listen.id).collect())
    }

    // Straight into the history, as an earlier version took them in.
    fn add(&self, id: &str, instance: &str) {
        let listen = Listen {
            id: id.to_owned(),
            track: make_id(IdKind::Track, instance, PID),
            started: 1_000,
            ended: 1_200,
            duration_ms: 200_000,
            left_at_ms: 200_000,
            end: End::Finished,
        };
        self.history().add(&listen).unwrap();
    }
}

#[test]
fn a_free_id_is_made_a_good_one() {
    let rig = Rig::new();
    let upper = GOOD.to_uppercase();
    let free = [
        "boot:started:entry",
        upper.as_str(),
        &GOOD[..31],
        "0123456789abcdef0123456789abcdef0",
        "0123456789abcdef0123456789abcdeg",
    ];
    let song = rig.song();
    let lines: String = free.iter().map(|id| line(id, &song)).collect();
    // One of a player that did not know the time goes the same way.
    let undated = json!({
        "id": "boot:undated", "path": song, "duration_ms": 200_000, "left_at_ms": 200_000,
        "end": "finished", "boot": "b", "started_ms": 1_000, "ended_ms": 2_000,
    });
    let file = rig.file("listens.jsonl");
    fs::write(&file, format!("{lines}{undated}\n")).unwrap();

    let done = rig.done(&[
        "--listens",
        file.to_str().unwrap(),
        "--boot",
        "b",
        "--boot-ms",
        "5000",
    ]);

    let mut expected: Vec<String> = free.iter().map(|id| made(id)).collect();
    expected.push(made("boot:undated"));
    assert_eq!(rig.ledger(), sorted(expected), "{done}");
    assert_eq!(done["listens_sent"], 6, "{done}");
}

#[test]
fn a_good_id_stays() {
    let mut player = Player::new();
    let other = "f".repeat(32);
    player.take(&format!("{}{}", line(GOOD, PATH), line(&other, PATH)));
    assert_eq!(player.ids(), [GOOD.to_owned(), other]);
}

#[test]
fn the_same_free_id_twice_is_one() {
    let mut player = Player::new();
    let twice = line("boot:1:2", PATH).repeat(2);
    assert_eq!(player.take(&twice), 1);
    assert_eq!(player.take(&line("boot:1:2", PATH)), 0);
    assert_eq!(player.ids(), [made("boot:1:2")]);
}

#[test]
fn two_free_ids_are_two() {
    let mut player = Player::new();
    let long = "x".repeat(100);
    let free = [
        format!("{long}a"),
        format!("{long}b"),
        format!("{GOOD}:a"),
        format!("{GOOD}:b"),
    ];
    let lines: String = free.iter().map(|id| line(id, PATH)).collect();
    assert_eq!(player.take(&lines), 4);
    assert_eq!(
        player.ids(),
        sorted(free.iter().map(|id| made(id)).collect())
    );
}

#[test]
fn refused_ones_are_counted() {
    let rig = Rig::new();
    let other = "f".repeat(32);
    rig.add("boot:started:entry", INSTANCE);
    rig.add(&other, "ffffffff");
    rig.add(GOOD, INSTANCE);

    let done = rig.done(&[]);

    assert_eq!(rig.ledger(), [GOOD]);
    assert_eq!(done["listens_sent"], 1, "{done}");
    assert_eq!(done["listens_refused"], 2, "{done}");
    assert_eq!(done["listens_failed"], false, "{done}");
    assert_eq!(rig.history().unsent(10).unwrap(), vec![]);
    assert_eq!(rig.history().all().unwrap().len(), 3);
}

#[test]
fn lines_and_text_name_them() {
    let rig = Rig::new();
    rig.add("boot:1", INSTANCE);
    assert_eq!(rig.done(&[])["listens_refused"], 1);
    let done = rig.done(&[]);
    assert_eq!(done["listens_refused"], 0, "{done}");

    rig.add("boot:2", INSTANCE);
    let text = rig.pull(&[]);
    let one = "1 listen not accepted by the Mac";
    assert!(text.lines().any(|line| line == one), "{text}");
    assert!(!text.contains("sent"), "{text}");

    rig.add("boot:3", INSTANCE);
    rig.add("boot:4", INSTANCE);
    let text = rig.pull(&[]);
    let two = "2 listens not accepted by the Mac";
    assert!(text.lines().any(|line| line == two), "{text}");

    let text = rig.pull(&[]);
    assert!(!text.contains("accepted"), "{text}");
}
