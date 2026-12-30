use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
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
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{Event, Policy, Sink, TrackInfo};
use ponticello_sync::names::track_path;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::fake_provider::FakeProvider;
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
const LIST: &str = "pl-1";
const M3U: &str = "Playlists/Road.m3u8";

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
            _server: server,
        }
    }

    // The bridge asks Music at most once a minute, so the clock moves on too.
    fn keep(&self, songs: &[usize]) {
        let kept: Vec<RawTrack> = songs.iter().map(|n| self.tracks[n - 1].clone()).collect();
        self.library.set(vec![playlist(&kept)]);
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

    fn start(&self) -> Running {
        let command = self.command(self.card.path(), &["--lines"]);
        Running::new(command, &self.key)
    }

    fn hold_after(&self, downloads: usize) {
        self.allow.send(downloads).unwrap();
    }

    fn wait_for_a_held_download(&self) {
        assert_eq!(self.held.recv_timeout(LIMIT), Ok(()));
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
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// One version of a song: its name, the title it has now, and which version of the file.
#[derive(Clone, Copy)]
struct Version {
    name: &'static str,
    title: &'static str,
    rev: &'static str,
}

const fn v(name: &'static str) -> Version {
    Version {
        name,
        title: name,
        rev: "1",
    }
}

const A: Version = v("a");
const B: Version = v("b");
const C: Version = v("c");
// b with other bytes at the same path
const B2: Version = Version { rev: "2", ..B };
// b with other bytes under another name
const RENAMED: Version = Version {
    title: "other",
    ..B2
};

fn bytes(version: Version) -> Vec<u8> {
    format!("song {}, version {};", version.name, version.rev).into_bytes()
}

fn info(version: Version) -> TrackInfo {
    TrackInfo {
        id: format!("tr-{}", version.name),
        rev: version.rev.to_owned(),
        title: version.title.to_owned(),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 61,
        size: bytes(version).len() as u64,
        suffix: "mp3".to_owned(),
    }
}

fn path(version: Version) -> String {
    track_path(&info(version))
}

fn song(version: Version) -> Song {
    let info = info(version);
    Song {
        id: info.id,
        is_dir: false,
        title: info.title,
        artist: info.artist,
        album: info.album,
        display_album_artist: info.album_artist,
        track: info.track,
        disc_number: info.disc,
        duration: info.seconds,
        size: info.size,
        suffix: info.suffix,
        content_type: "audio/mpeg".to_owned(),
        ponticello_rev: Some(info.rev),
    }
}

fn source(generation: &str, versions: &[Version]) -> FakeProvider {
    let playlist = Playlist {
        info: PlaylistInfo {
            id: LIST.to_owned(),
            name: "Road".to_owned(),
            song_count: versions.len() as u32,
            duration: 0,
            created: "2026-12-26T21:05:56Z".to_owned(),
            changed: "2026-12-26T21:05:56Z".to_owned(),
        },
        entry: versions.iter().map(|version| song(*version)).collect(),
        ponticello: Some(SnapshotInfo {
            generation: generation.to_owned(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 0,
        }),
    };
    let files: BTreeMap<String, Vec<u8>> = versions
        .iter()
        .map(|version| (info(*version).id, bytes(*version)))
        .collect();
    FakeProvider::new(vec![playlist], files)
}

fn downloads(provider: &FakeProvider) -> usize {
    let log = provider.log();
    log.iter()
        .filter(|call| call.starts_with("download"))
        .count()
}

type Heard = fn(&Event) -> bool;

#[derive(Default)]
struct Player {
    now: RefCell<Option<String>>,
    // starts to play when this event is heard
    at: Cell<Option<Heard>>,
    next: RefCell<Option<String>>,
    // plays from the moment this file exists
    once: RefCell<Option<(PathBuf, String)>>,
}

impl Sink for Player {
    fn event(&self, event: Event) {
        if self.at.get().is_some_and(|at| at(&event)) {
            *self.now.borrow_mut() = self.next.borrow_mut().take();
            self.at.set(None);
        }
    }

    fn playing(&self) -> Option<String> {
        if let Some((file, song)) = &*self.once.borrow() {
            if file.exists() {
                return Some(song.clone());
            }
        }
        self.now.borrow().clone()
    }
}

struct Card {
    dir: TempDir,
    root: PathBuf,
    player: Player,
}

impl Card {
    fn with(versions: &[Version]) -> Card {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fs::create_dir(&root).unwrap();
        let card = Card {
            dir,
            root,
            player: Player::default(),
        };
        let added = versions.len();
        assert_eq!(card.sync(&source("g1", versions)), report(added, 0, 1, &[]));
        card
    }

    fn sync(&self, provider: &FakeProvider) -> Report {
        let job = Job {
            root: &self.root,
            state_file: &self.dir.path().join("state.db"),
            instance: "0123abcd",
            playlists: &[LIST.to_owned()],
            policy: Policy {
                free_bytes: 1 << 30,
                reserve_bytes: 0,
                budget_bytes: None,
                removals_confirmed: false,
            },
            history: None,
        };
        run(&job, provider, &AtomicBool::new(false), &self.player).unwrap()
    }

    fn play(&self, rel: &str) {
        *self.player.now.borrow_mut() = Some(rel.to_owned());
    }

    fn play_at(&self, at: Heard, rel: &str) {
        self.player.at.set(Some(at));
        *self.player.next.borrow_mut() = Some(rel.to_owned());
    }

    fn stop(&self) {
        *self.player.now.borrow_mut() = None;
        *self.player.once.borrow_mut() = None;
    }

    fn read(&self, rel: &str) -> Option<Vec<u8>> {
        fs::read(self.root.join(rel)).ok()
    }

    // The songs the playlist names, in order.
    fn listed(&self) -> Vec<String> {
        let text = fs::read_to_string(self.root.join(M3U)).unwrap();
        text.lines()
            .filter_map(|line| line.strip_prefix("../"))
            .map(str::to_owned)
            .collect()
    }
}

fn report(added: usize, removed: usize, playlists: usize, deferred: &[String]) -> Report {
    Report {
        added,
        removed,
        playlists,
        kept: Vec::new(),
        deferred: deferred.to_vec(),
        stale: false,
        listens_sent: 0,
        listens_refused: 0,
        listens_unapplied: 0,
        listens_failed: false,
    }
}

#[test]
fn a_playing_song_is_not_removed() {
    let card = Card::with(&[A, B, C]);
    card.play(&path(B));
    let done = card.sync(&source("g2", &[A]));
    assert_eq!(done, report(0, 1, 1, &[path(B)]));
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
    assert_eq!(card.read(&path(C)), None);
}

#[test]
fn the_next_sync_removes_it() {
    let card = Card::with(&[A, B]);
    card.play(&path(B));
    assert_eq!(card.sync(&source("g2", &[A])), report(0, 0, 1, &[path(B)]));
    card.stop();
    assert_eq!(card.sync(&source("g2", &[A])), report(0, 1, 0, &[]));
    assert_eq!(card.read(&path(B)), None);
}

#[test]
fn a_playing_song_is_not_replaced() {
    let card = Card::with(&[A, B]);
    card.play(&path(B));
    let provider = source("g2", &[A, B2, C]);
    assert_eq!(card.sync(&provider), report(1, 0, 1, &[path(B)]));
    assert_eq!(downloads(&provider), 1);
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
    assert_eq!(card.listed(), [path(A), path(B), path(C)]);
    card.stop();
    assert_eq!(card.sync(&source("g2", &[A, B2, C])), report(1, 0, 0, &[]));
    assert_eq!(card.read(&path(B)), Some(bytes(B2)));
}

#[test]
fn nor_when_the_new_path_differs() {
    let card = Card::with(&[A, B]);
    card.play(&path(B));
    let provider = source("g2", &[A, RENAMED, C]);
    assert_eq!(card.sync(&provider), report(1, 0, 1, &[path(B)]));
    assert_eq!(downloads(&provider), 1);
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
    assert_eq!(card.read(&path(RENAMED)), None);
    assert_eq!(card.listed(), [path(A), path(B), path(C)]);
    card.stop();
    assert_eq!(
        card.sync(&source("g2", &[A, RENAMED, C])),
        report(1, 0, 1, &[])
    );
    assert_eq!(card.read(&path(B)), None);
    assert_eq!(card.read(&path(RENAMED)), Some(bytes(RENAMED)));
    assert_eq!(card.listed(), [path(A), path(RENAMED), path(C)]);
}

#[test]
fn a_change_during_the_sync_counts() {
    // after the plan, before a removal
    let card = Card::with(&[A, B]);
    card.play_at(|event| *event == Event::Finishing, &path(B));
    assert_eq!(card.sync(&source("g2", &[A])), report(0, 0, 1, &[path(B)]));
    assert_eq!(card.read(&path(B)), Some(bytes(B)));

    // while its own new version comes in
    let card = Card::with(&[A, B]);
    let during = |event: &Event| matches!(event, Event::Downloading { done: 0, .. });
    card.play_at(during, &path(B));
    let provider = source("g2", &[A, B2, C]);
    assert_eq!(card.sync(&provider), report(1, 0, 1, &[path(B)]));
    assert_eq!(downloads(&provider), 2);
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
    assert_eq!(card.listed(), [path(A), path(B), path(C)]);

    // the new file is in place and the old one is about to go
    let card = Card::with(&[A, B]);
    let new = card.root.join(path(RENAMED));
    *card.player.once.borrow_mut() = Some((new, path(B)));
    let provider = source("g2", &[A, RENAMED]);
    // the line takes the new title and keeps the old file
    assert_eq!(card.sync(&provider), report(0, 0, 1, &[path(B)]));
    assert_eq!(downloads(&provider), 1);
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
    assert_eq!(card.read(&path(RENAMED)), None);
    assert_eq!(card.listed(), [path(A), path(B)]);
    card.stop();
    assert_eq!(
        card.sync(&source("g2", &[A, RENAMED])),
        report(1, 0, 1, &[])
    );
    assert_eq!(card.read(&path(B)), None);
}

#[test]
fn case_does_not_matter() {
    let card = Card::with(&[A, B]);
    card.play(&path(B).to_lowercase());
    assert_eq!(card.sync(&source("g2", &[A])), report(0, 0, 1, &[path(B)]));
    assert_eq!(card.read(&path(B)), Some(bytes(B)));

    let card = Card::with(&[A, B]);
    card.play(&path(B).to_uppercase());
    assert_eq!(
        card.sync(&source("g2", &[A, B2])),
        report(0, 0, 0, &[path(B)])
    );
    assert_eq!(card.read(&path(B)), Some(bytes(B)));
}

#[test]
fn nothing_playing_changes_nothing() {
    let card = Card::with(&[A, B, C]);
    let done = card.sync(&source("g2", &[A, RENAMED]));
    assert_eq!(done, report(1, 1, 1, &[]));
    assert_eq!(card.read(&path(B)), None);
    assert_eq!(card.read(&path(C)), None);
    // a song that is not on the card protects nothing
    card.play("Music/nobody.mp3");
    assert_eq!(card.sync(&source("g3", &[A])), report(0, 1, 1, &[]));
}

// The path on the card of the song whose file name starts with `name`.
fn on_card(card: &Path, name: &str) -> Option<String> {
    let folder = card.join("Music/Artist/Album");
    fs::read_dir(folder).unwrap().find_map(|entry| {
        let file = entry.unwrap().file_name().into_string().unwrap();
        file.starts_with(name)
            .then(|| format!("Music/Artist/Album/{file}"))
    })
}

#[test]
fn told_on_standard_input() {
    let rig = Rig::new(5);
    let synced = |mut run: Running, lines: &[String], downloads: usize, rig: &Rig| {
        rig.wait_for_a_held_download();
        for line in lines {
            run.say(format!("{line}\n").as_bytes());
        }
        rig.hold_after(downloads);
        let (lines, code) = run.finish();
        assert_eq!(code, Some(0), "{lines:?}");
        lines.last().unwrap().clone()
    };
    rig.keep(&[1, 2, 3]);
    let (lines, code) = rig.start().finish();
    assert_eq!(code, Some(0), "{lines:?}");
    let third = on_card(rig.card.path(), "03 ").unwrap();
    let playing = json!({ "playing": third }).to_string();

    rig.keep(&[1, 2, 4]);
    rig.hold_after(3);
    let last = synced(rig.start(), std::slice::from_ref(&playing), 4, &rig);
    assert_eq!(last["deferred"], json!([third]), "{last}");
    assert_eq!(last["removed"], 0, "{last}");
    assert!(on_card(rig.card.path(), "03 ").is_some());

    rig.keep(&[1, 2, 4, 5]);
    let lifted = [playing, r#"{"playing":null}"#.to_owned()];
    let last = synced(rig.start(), &lifted, 5, &rig);
    assert_eq!(last["deferred"], json!([]), "{last}");
    assert_eq!(last["removed"], 1, "{last}");
    assert_eq!(on_card(rig.card.path(), "03 "), None);
}
