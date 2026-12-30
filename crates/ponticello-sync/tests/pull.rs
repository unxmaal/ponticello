use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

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
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::mp3::silent;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;

const INSTANCE: &str = "0a1b2c3d";
const PLAYLIST: &str = "AAAAAAAAAAAAAAAA";

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("media".to_owned())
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
    library: FakeLibrary,
    clock: Arc<AtomicI64>,
    tracks: Vec<RawTrack>,
    key: String,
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
                let bytes = silent(usize::from(n % 3) + 1, n);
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
        let server = serve(listener, &leaf, app);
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

    fn pull_to(&self, root: &Path, more: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
            .arg("--pairing")
            .arg(self.home.path().join("pairing.json"))
            .arg("--root")
            .arg(root)
            .arg("--state")
            .arg(self.home.path().join("state.db"))
            .args(more)
            .output()
            .unwrap()
    }

    fn pull(&self, more: &[&str]) -> Output {
        self.pull_to(self.card.path(), more)
    }

    // Each song on the card, by name without its `~8hex` ending.
    fn songs(&self) -> BTreeMap<String, Vec<u8>> {
        let mut songs = BTreeMap::new();
        let mut folders: Vec<PathBuf> = vec![self.card.path().join("Music")];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.file_name().unwrap().to_str().unwrap();
                    let name = name.split(" ~").next().unwrap().to_owned();
                    songs.insert(name, fs::read(&path).unwrap());
                }
            }
        }
        songs
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code(output: &Output) -> Option<i32> {
    output.status.code()
}

#[test]
fn it_syncs() {
    let rig = Rig::new(3);
    let missing = rig.card.path().join("not-mounted");
    let refused = rig.pull_to(&missing, &[]);
    assert_eq!(code(&refused), Some(1), "{}", err(&refused));
    assert!(!missing.exists());

    let first = rig.pull(&[]);
    assert_eq!(code(&first), Some(0), "{}", err(&first));
    assert!(out(&first).contains("+3 tracks, -0, 1 playlist"));
    let songs = rig.songs();
    assert_eq!(songs.len(), 3, "{:?}", songs.keys());
    for n in 1..=3u8 {
        let want = silent(usize::from(n % 3) + 1, n);
        assert_eq!(songs.get(&format!("{n:02} Song {n}")), Some(&want));
    }
    let list = fs::read_to_string(rig.card.path().join("Playlists/Y2 Sync.m3u8")).unwrap();
    assert_eq!(list.matches("Music/Artist/Album/").count(), 3, "{list}");

    let again = rig.pull(&[]);
    assert_eq!(code(&again), Some(0), "{}", err(&again));
    assert!(out(&again).contains("+0 tracks, -0, 0 playlists"));
}

#[test]
fn a_refusal_is_exit_3() {
    let rig = Rig::new(3);
    let reserve: u64 = 1 << 62;
    let needed = reserve + rig.tracks.iter().map(|t| t.size).sum::<u64>();
    let space = || {
        let found = rustix::fs::statvfs(rig.card.path()).unwrap();
        found.f_bavail * found.f_frsize
    };
    let before = space();
    let output = rig.pull(&["--reserve", &reserve.to_string()]);
    assert_eq!(code(&output), Some(3), "{}", err(&output));
    let text = err(&output);
    assert!(text.contains(&format!("{needed} bytes needed")), "{text}");
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = words.iter().position(|word| word.starts_with("free"));
    let free: u64 = words[at.unwrap() - 1].parse().unwrap();
    // Others write to the same disk meanwhile.
    assert!(free.abs_diff(before) < 2_000_000_000, "{free} {before}");
    assert!(rig.songs().is_empty());
}

#[test]
fn many_removals_need_a_flag() {
    let rig = Rig::new(30);
    let first = rig.pull(&[]);
    assert_eq!(code(&first), Some(0), "{}", err(&first));
    rig.keep(5);

    let refused = rig.pull(&[]);
    assert_eq!(code(&refused), Some(3), "{}", err(&refused));
    assert!(err(&refused).contains("25 of 30"), "{}", err(&refused));
    assert!(err(&refused).contains("--confirm-removals"));
    assert_eq!(rig.songs().len(), 30);

    let confirmed = rig.pull(&["--confirm-removals"]);
    assert_eq!(code(&confirmed), Some(0), "{}", err(&confirmed));
    assert!(out(&confirmed).contains("+0 tracks, -25, 1 playlist"));
    assert_eq!(rig.songs().len(), 5);
}

#[test]
fn no_source_is_exit_4() {
    let mut rig = Rig::new(3);
    drop(rig.server.take());
    let output = rig.pull(&[]);
    assert_eq!(code(&output), Some(4), "{}", err(&output));
    assert!(err(&output).contains("ping"), "{}", err(&output));
    assert!(rig.songs().is_empty());
}

#[test]
fn bad_arguments_are_exit_2() {
    let rig = Rig::new(3);
    let pairing = rig.home.path().join("pairing.json");
    let state = rig.home.path().join("state.db");
    let no_root = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
        .arg("--pairing")
        .arg(pairing)
        .arg("--state")
        .arg(state)
        .output()
        .unwrap();
    assert_eq!(code(&no_root), Some(2), "{}", err(&no_root));
    assert!(err(&no_root).contains("--root"), "{}", err(&no_root));
    for more in [
        &["--nonsense"][..],
        &["--reserve"],
        &["--reserve", "much"],
        &["--root", "elsewhere"],
    ] {
        let output = rig.pull(more);
        assert_eq!(code(&output), Some(2), "{more:?}: {}", err(&output));
    }
    assert!(rig.songs().is_empty());
}

#[test]
fn the_key_is_not_printed() {
    let mut rig = Rig::new(3);
    let key = rig.key.clone();
    let pairing = fs::read_to_string(rig.home.path().join("pairing.json")).unwrap();
    assert!(pairing.contains(&key));
    let mut outputs = vec![
        rig.pull(&[&key]),
        rig.pull(&["--reserve", &key]),
        rig.pull_to(Path::new(&key), &[]),
        rig.pull(&["--reserve", "4611686018427387904"]),
        rig.pull(&[]),
    ];
    drop(rig.server.take());
    outputs.push(rig.pull(&[]));
    for output in &outputs {
        assert!(
            !out(output).contains(&key),
            "{}",
            out(output).replace(&key, "<KEY>")
        );
        assert!(
            !err(output).contains(&key),
            "{}",
            err(output).replace(&key, "<KEY>")
        );
    }
}
