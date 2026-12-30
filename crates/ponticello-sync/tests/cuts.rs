#![cfg(feature = "cuts")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::net::TcpListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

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
use ponticello_sync::state::State;
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::mp3::silent;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tempfile::{tempdir, TempDir};
use tokio::runtime::Runtime;

const CUTS: &[&str] = &[
    "folder.create.before",
    "folder.create.after",
    "part.discard.before",
    "part.discard.after",
    "part.rename.before",
    "part.rename.after",
    "replace.delete-old.before",
    "replace.delete-old.after",
    "temp.delete.before",
    "temp.delete.after",
    "temp.written",
    "temp.rename.before",
    "temp.rename.after",
    "remove.delete.before",
    "remove.delete.after",
    "unlist.delete.before",
    "unlist.delete.after",
    "folder.prune.before",
    "folder.prune.after",
    "recover.delete-old.before",
    "recover.delete-old.after",
    "recover.record.before",
    "recover.record.after",
    "state.create.before",
    "state.create.uncommitted",
    "state.create.after",
    "state.adopt.before",
    "state.adopt.after",
    "state.begin.before",
    "state.begin.after",
    "state.finish.before",
    "state.finish.uncommitted",
    "state.finish.after",
    "state.abandon.before",
    "state.abandon.after",
    "state.put_playlist.before",
    "state.put_playlist.after",
    "state.drop_playlist.before",
    "state.drop_playlist.after",
    "state.forget.before",
    "state.forget.after",
];

// The files that may hold a cut.
const SOURCES: [&str; 4] = [
    include_str!("../src/exec.rs"),
    include_str!("../src/files.rs"),
    include_str!("../src/recover.rs"),
    include_str!("../src/state.rs"),
];

const INSTANCE: &str = "0a1b2c3d";
const MAIN: &str = "AAAAAAAAAAAAAAAA";
const EXTRA: &str = "BBBBBBBBBBBBBBBB";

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

// `None` is a folder.
type Tree = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn tree(root: &Path) -> Tree {
    let mut found = Tree::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                found.insert(name, None);
                folders.push(path);
            } else {
                found.insert(name, Some(fs::read(&path).unwrap()));
            }
        }
    }
    found
}

fn lay(root: &Path, files: &Tree) {
    for (name, bytes) in files {
        let path = root.join(name);
        match bytes {
            None => fs::create_dir_all(path).unwrap(),
            Some(bytes) => {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
        }
    }
}

/// What a sync finds: the card and the state file.
#[derive(Clone)]
struct Start {
    name: &'static str,
    card: Tree,
    state: Option<Vec<u8>>,
}

/// A card and state file of one case.
struct Card {
    folder: TempDir,
}

impl Card {
    fn new(start: &Start) -> Card {
        let folder = tempdir().unwrap();
        fs::create_dir(folder.path().join("card")).unwrap();
        lay(&folder.path().join("card"), &start.card);
        if let Some(state) = &start.state {
            fs::write(folder.path().join("state.db"), state).unwrap();
        }
        Card { folder }
    }

    fn root(&self) -> PathBuf {
        self.folder.path().join("card")
    }

    fn state(&self) -> PathBuf {
        self.folder.path().join("state.db")
    }

    // The records and the open intents, as text.
    fn records(&self) -> (String, usize) {
        let state = State::open(&self.state(), INSTANCE).unwrap();
        let records = format!(
            "{:?}\n{:?}",
            state.tracks().unwrap(),
            state.playlists().unwrap()
        );
        (records, state.intents().unwrap().len())
    }
}

fn pull(pairing: &Path, card: &Card, cut: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"));
    command
        .arg("--pairing")
        .arg(pairing)
        .arg("--root")
        .arg(card.root())
        .arg("--state")
        .arg(card.state())
        .args(["--reserve", "0"])
        .env_remove("PONTICELLO_CUT");
    if let Some(cut) = cut {
        command.env("PONTICELLO_CUT", cut);
    }
    command.output().unwrap()
}

// True when the cut ended the process, false when the sync ran to its end.
fn cut_off(output: &Output, at: &str) -> bool {
    if output.status.signal() == Some(9) {
        return true;
    }
    assert!(
        output.status.success(),
        "{at}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

struct Uncut {
    card: Tree,
    records: String,
}

fn uncut(pairing: &Path, start: &Start) -> Uncut {
    let card = Card::new(start);
    assert!(!cut_off(&pull(pairing, &card, None), start.name));
    let (records, intents) = card.records();
    assert_eq!(intents, 0);
    Uncut {
        card: tree(&card.root()),
        records,
    }
}

fn differences(card: &Card, want: &Uncut) -> Vec<String> {
    let mut found = Vec::new();
    let now = tree(&card.root());
    for (name, bytes) in &now {
        match want.card.get(name) {
            None if bytes.is_none() => found.push(format!("left over folder {name:?}")),
            None => found.push(format!("left over file {name:?}")),
            Some(other) if other != bytes => found.push(format!("other bytes in {name:?}")),
            Some(_) => {}
        }
    }
    for name in want.card.keys().filter(|name| !now.contains_key(*name)) {
        found.push(format!("missing {name:?}"));
    }
    let (records, intents) = card.records();
    if intents != 0 {
        found.push(format!("{intents} intents left"));
    }
    if records != want.records {
        found.push(format!("records differ: {records}"));
    }
    found
}

/// Runs the sync with these cuts, one after the other, then without one.
/// `None` when the last cut was never reached.
fn case(pairing: &Path, start: &Start, want: &Uncut, cuts: &[&str]) -> Option<Vec<String>> {
    let card = Card::new(start);
    for cut in cuts {
        let at = format!("{}: {cuts:?}", start.name);
        if !cut_off(&pull(pairing, &card, Some(cut)), &at) {
            return None;
        }
    }
    let output = pull(pairing, &card, None);
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Some(vec![format!("the next sync fails: {why}")]);
    }
    Some(differences(&card, want))
}

#[derive(Default)]
struct Seen {
    reached: BTreeSet<String>,
    // fault -> the cuts that lead to it
    faults: BTreeMap<String, Vec<String>>,
}

impl Seen {
    fn note(&mut self, start: &Start, cuts: &[&str], faults: Vec<String>) {
        let name = cuts.last().unwrap().split('#').next().unwrap();
        self.reached.insert(name.to_owned());
        if !faults.is_empty() {
            let at = format!("{}: {}", start.name, cuts.join(" then "));
            self.faults.entry(faults.join("; ")).or_default().push(at);
        }
    }
}

// Every time each name is passed, and for each of those a second cut during the repair.
fn sweep(pairing: &Path, start: &Start, seen: &Mutex<Seen>) {
    let want = uncut(pairing, start);
    let repairs: Vec<&str> = CUTS
        .iter()
        .copied()
        .filter(|name| {
            ["recover.", "state.finish.", "state.abandon."]
                .iter()
                .any(|kind| name.starts_with(kind))
        })
        .collect();
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(name) = CUTS.get(next.fetch_add(1, Ordering::SeqCst)) {
                    for nth in 1.. {
                        let first = format!("{name}#{nth}");
                        let Some(faults) = case(pairing, start, &want, &[&first]) else {
                            break;
                        };
                        seen.lock().unwrap().note(start, &[&first], faults);
                        for second in &repairs {
                            let cuts = [first.as_str(), *second];
                            if let Some(faults) = case(pairing, start, &want, &cuts) {
                                seen.lock().unwrap().note(start, &cuts, faults);
                            }
                        }
                    }
                }
            });
        }
    });
}

fn raw(media: &Path, n: u8, title: &str, album: &str, frames: usize) -> RawTrack {
    let path = media.join(format!("{n}.mp3"));
    let bytes = silent(frames, n);
    fs::write(&path, &bytes).unwrap();
    RawTrack {
        pid: format!("{n:016X}"),
        name: title.to_owned(),
        artist: "Artist".to_owned(),
        album: album.to_owned(),
        album_artist: String::new(),
        track: u32::from(n),
        disc: 1,
        seconds: 1.5,
        size: bytes.len() as u64,
        kind: "MPEG audio file".to_owned(),
        class: "fileTrack".to_owned(),
        location: Some(path.to_str().unwrap().to_owned()),
    }
}

fn list(pid: &str, name: &str, tracks: &[&RawTrack]) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_owned(),
        name: name.to_owned(),
        tracks: tracks.iter().map(|track| (*track).clone()).collect(),
    }
}

#[test]
fn a_cut_at_every_step_is_repaired_by_the_next_sync() {
    let called: BTreeSet<&str> = SOURCES
        .iter()
        .flat_map(|source| source.split("cut!(\"").skip(1))
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert_eq!(called, CUTS.iter().copied().collect::<BTreeSet<_>>());

    let media = tempdir().unwrap();
    let home = tempdir().unwrap();
    let stays = raw(media.path(), 1, "Stays", "Album", 1);
    let old = raw(media.path(), 2, "Replaced", "Before", 2);
    let leaves = raw(media.path(), 3, "Leaves", "Gone", 3);
    let library = FakeLibrary::new(vec![
        list(MAIN, "Y2 Sync", &[&stays, &old, &leaves]),
        list(EXTRA, "Extra", &[&stays]),
    ]);
    let key = new_key().unwrap();
    let config = Config {
        instance: INSTANCE.to_owned(),
        listen: "127.0.0.1:0".to_owned(),
        names: vec!["127.0.0.1".to_owned()],
        playlists: vec![MAIN.to_owned(), EXTRA.to_owned()],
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
    let _server = serve(listener, &leaf, app);
    let pair = |file: &str, playlists: &[&str]| {
        let pairing = Pairing {
            version: 1,
            instance: INSTANCE.to_owned(),
            urls: urls(&names, port),
            ca_pem: ca.cert.clone(),
            api_key: key.clone(),
            playlists: playlists
                .iter()
                .map(|pid| make_id(IdKind::Playlist, INSTANCE, pid))
                .collect(),
        };
        let path = home.path().join(file);
        fs::write(&path, serde_json::to_vec(&pairing).unwrap()).unwrap();
        path
    };
    let both = pair("both.json", &[MAIN, EXTRA]);
    let one = pair("one.json", &[MAIN]);

    let mine: Tree = [
        ("notes.txt", "my notes"),
        ("Music/mine.mp3", "my song"),
        ("Music/Artist/Album/cover.jpg", "my cover"),
        ("Playlists/mine.m3u8", "my list"),
    ]
    .into_iter()
    .map(|(name, text)| (PathBuf::from(name), Some(text.as_bytes().to_vec())))
    .collect();
    let mut card = mine.clone();
    for folder in ["Music", "Music/Artist", "Music/Artist/Album", "Playlists"] {
        card.insert(PathBuf::from(folder), None);
    }
    let bare = Start {
        name: "first sync",
        card,
        state: None,
    };
    let before = {
        let card = Card::new(&bare);
        assert!(!cut_off(&pull(&both, &card, None), bare.name));
        Start {
            name: "add, replace, remove",
            card: tree(&card.root()),
            state: Some(fs::read(card.state()).unwrap()),
        }
    };

    // One song added, one replaced and moved, one removed, one playlist no longer wanted.
    let new = raw(media.path(), 2, "Replacement", "After", 4);
    let added = raw(media.path(), 4, "Added", "Fresh", 5);
    library.set(vec![
        list(MAIN, "Y2 Sync", &[&stays, &new, &added]),
        list(EXTRA, "Extra", &[&stays]),
    ]);
    clock.fetch_add(61, Ordering::SeqCst);

    let after = uncut(&one, &before).card;
    let song = |tree: &Tree, part: &str| {
        let found = tree
            .iter()
            .find(|(name, _)| name.to_str().unwrap().contains(part));
        found.map(|(name, bytes)| (name.clone(), bytes.clone()))
    };
    assert!(song(&before.card, "Leaves").is_some() && song(&after, "Leaves").is_none());
    assert!(song(&before.card, "Replaced").is_some() && song(&after, "Replaced").is_none());
    assert!(song(&after, "Replacement").is_some() && song(&after, "Added").is_some());
    assert!(song(&before.card, "Extra").is_some() && song(&after, "Extra").is_none());
    for (name, bytes) in &mine {
        assert_eq!(after.get(name), Some(bytes), "{name:?}");
    }

    // The new song and list are there already, a stranger of the same size is where the
    // replacement goes, and the user deleted the song that left.
    let mut odd = before.clone();
    odd.name = "found on the card";
    let (name, bytes) = song(&after, "Added").unwrap();
    odd.card.insert(name.parent().unwrap().to_path_buf(), None);
    odd.card.insert(name, bytes);
    let (name, bytes) = song(&after, "Replacement").unwrap();
    odd.card.insert(name.parent().unwrap().to_path_buf(), None);
    odd.card.insert(name, Some(vec![7; bytes.unwrap().len()]));
    let (name, _) = song(&odd.card, "Leaves").unwrap();
    odd.card.remove(&name);
    // The list is the one this sync writes, which keeps the replaced song.
    let (name, bytes) = song(&uncut(&one, &odd).card, "Y2 Sync").unwrap();
    odd.card.insert(name, bytes);

    let seen = Mutex::new(Seen::default());
    for (pairing, start) in [(&one, &before), (&one, &odd), (&one, &bare)] {
        sweep(pairing, start, &seen);
    }
    let seen = seen.into_inner().unwrap();

    let missed: Vec<&&str> = CUTS
        .iter()
        .filter(|name| !seen.reached.contains(**name))
        .collect();
    let mut report = String::new();
    for (fault, cuts) in &seen.faults {
        report.push_str(&format!("\nFAULT {fault}\n  after {cuts:#?}"));
    }
    assert!(missed.is_empty(), "never reached: {missed:?}{report}");
    assert!(seen.faults.is_empty(), "{report}");
}
