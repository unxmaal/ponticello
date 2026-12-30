use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::changes::Facts;
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::counts::Counts;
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
use ponticello_testkit::fake_counts::FakeCounts;
use ponticello_testkit::mp3::silent;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;

const INSTANCE: &str = "0a1b2c3d";
const PLAYLIST: &str = "AAAAAAAAAAAAAAAA";
const FIRST: &str = "0000000000000001";
const NOW: i64 = 1_800_000_000;
const MONTH: i64 = 30 * 86_400;

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("media".to_owned())
    }
}

// A smart playlist: the first three songs not played in the last 30 days.
struct Rested {
    tracks: Vec<RawTrack>,
    counts: FakeCounts,
    clock: Arc<AtomicI64>,
}

impl Library for Rested {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        Ok(vec![(PLAYLIST.to_owned(), "Y2 Sync".to_owned())])
    }

    fn playlist(&self, _pid: &str) -> Result<RawPlaylist, LibraryError> {
        let now = self.clock.load(Ordering::SeqCst);
        let rested = |track: &&RawTrack| {
            let played = self
                .counts
                .facts_of(&track.pid)
                .and_then(|facts| facts.last_play);
            played.is_none_or(|at| now - at >= MONTH)
        };
        Ok(RawPlaylist {
            pid: PLAYLIST.to_owned(),
            name: "Y2 Sync".to_owned(),
            tracks: self.tracks.iter().filter(rested).take(3).cloned().collect(),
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

struct Rig {
    counts: FakeCounts,
    clock: Arc<AtomicI64>,
    _media: TempDir,
    card: TempDir,
    home: TempDir,
    _server: Runtime,
}

impl Rig {
    // Four songs, each played five times long ago.
    fn new(writing: bool) -> Rig {
        let media = tempdir().unwrap();
        let tracks: Vec<RawTrack> = (1..=4u8)
            .map(|n| {
                let path = media.path().join(format!("{n}.mp3"));
                let bytes = silent(2, n);
                fs::write(&path, &bytes).unwrap();
                RawTrack {
                    pid: format!("{n:016X}"),
                    name: format!("Song {n}"),
                    artist: "Artist".to_owned(),
                    album: "Album".to_owned(),
                    album_artist: String::new(),
                    track: u32::from(n),
                    disc: 1,
                    seconds: 200.0,
                    size: bytes.len() as u64,
                    kind: "MPEG audio file".to_owned(),
                    class: "fileTrack".to_owned(),
                    location: Some(path.to_str().unwrap().to_owned()),
                }
            })
            .collect();
        let old = Facts {
            plays: 5,
            last_play: Some(NOW - 2 * MONTH),
            skips: 0,
            last_skip: None,
        };
        let facts = tracks
            .iter()
            .map(|track| (track.pid.clone(), old.clone()))
            .collect();
        let counts = FakeCounts::new(facts);
        let clock = Arc::new(AtomicI64::new(NOW));
        let home = tempdir().unwrap();
        let key = new_key().unwrap();
        let config = Config {
            instance: INSTANCE.to_owned(),
            listen: "127.0.0.1:0".to_owned(),
            names: vec!["127.0.0.1".to_owned()],
            playlists: vec![PLAYLIST.to_owned()],
            api_key_sha256: sha256_hex(key.as_bytes()),
            launch_music: false,
            write_history: writing,
            write_stars: false,
            photo_albums: Vec::new(),
            roots: vec![RootConfig {
                path: media.path().to_path_buf(),
                volume_uuid: "media".to_owned(),
            }],
        };
        let roots = Arc::new(Roots::new(config.roots.clone(), Box::new(Volume)));
        let library = Rested {
            tracks,
            counts: counts.clone(),
            clock: clock.clone(),
        };
        let theirs = clock.clone();
        let written = writing.then(|| Box::new(counts.clone()) as Box<dyn Counts>);
        let ledger = Ledger::open(&home.path().join("ledger.db"), INSTANCE).unwrap();
        let source = Source::new(
            Box::new(library),
            roots.clone(),
            &config,
            home.path().join("snapshot.json"),
            Box::new(move || theirs.load(Ordering::SeqCst)),
        )
        .with_history(ledger, written, Box::new(|| {}));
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
        Rig {
            counts,
            clock,
            _media: media,
            card: tempdir().unwrap(),
            home,
            _server: server,
        }
    }

    fn history(&self) -> PathBuf {
        self.home.path().join("history.db")
    }

    // The first song, heard to its end just before now.
    fn listen(&self) {
        let listen = Listen {
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            track: make_id(IdKind::Track, INSTANCE, FIRST),
            started: NOW - 300,
            ended: NOW - 100,
            duration_ms: 200_000,
            left_at_ms: 200_000,
            end: End::Finished,
        };
        History::open(&self.history())
            .unwrap()
            .add(&listen)
            .unwrap();
    }

    fn pull(&self, history: bool) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"));
        command
            .arg("--pairing")
            .arg(self.home.path().join("pairing.json"))
            .arg("--root")
            .arg(self.card.path())
            .arg("--state")
            .arg(self.home.path().join("state.db"));
        if history {
            command.arg("--history").arg(self.history());
        }
        command.output().unwrap()
    }

    fn plays(&self) -> u32 {
        self.counts.facts_of(FIRST).unwrap().plays
    }

    // The songs on the card, by name without the `~8hex` ending.
    fn songs(&self) -> Vec<String> {
        let folder = self.card.path().join("Music/Artist/Album");
        let songs: BTreeMap<String, ()> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| {
                let name = entry.unwrap().file_name().into_string().unwrap();
                (name.split(" ~").next().unwrap().to_owned(), ())
            })
            .collect();
        songs.into_keys().collect()
    }
}

// The output of a run that ended well.
fn out(output: &Output) -> String {
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{err}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_play_reaches_the_other_side() {
    let rig = Rig::new(true);
    rig.listen();
    let text = out(&rig.pull(true));
    assert_eq!(rig.plays(), 6);
    assert!(text.lines().any(|line| line == "1 listen sent"), "{text}");
    assert!(!text.contains("waiting for Music"), "{text}");
}

#[test]
fn a_song_rotates_out() {
    let rig = Rig::new(true);
    out(&rig.pull(false));
    assert_eq!(rig.songs(), ["01 Song 1", "02 Song 2", "03 Song 3"]);

    rig.listen();
    let text = out(&rig.pull(true));
    assert!(text.contains("+1 track, -1, 1 playlist"), "{text}");
    assert_eq!(rig.songs(), ["02 Song 2", "03 Song 3", "04 Song 4"]);
}

#[test]
fn twice_counts_once() {
    let rig = Rig::new(true);
    rig.listen();
    let unsent = fs::read(rig.history()).unwrap();
    out(&rig.pull(true));
    assert_eq!(rig.plays(), 6);

    fs::write(rig.history(), unsent).unwrap();
    rig.clock.fetch_add(61, Ordering::SeqCst);
    let text = out(&rig.pull(true));
    assert!(text.contains("1 listen sent"), "{text}");
    assert_eq!(rig.plays(), 6);
}

#[test]
fn waiting_ones_are_shown() {
    let rig = Rig::new(false);
    rig.listen();
    let text = out(&rig.pull(true));
    assert!(
        text.lines().any(|line| line == "1 waiting for Music"),
        "{text}"
    );
    assert_eq!(rig.plays(), 5);
    // Without a history the output says nothing about listens.
    assert_eq!(out(&rig.pull(false)), "+0 tracks, -0, 0 playlists\n");
}
