use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use ponticello_sync::http::{load_pairing, Http, Pairing};
use ponticello_sync::model::{Entry, Event, Policy, Refusal, Sink, SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_sync::wanted::fetch;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use tempfile::{tempdir, TempDir};

// Only a safety net: no test waits this long when the program is right.
const LIMIT: Duration = Duration::from_secs(20);

fn lines(stream: impl Read + Send + 'static) -> Receiver<String> {
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            // Read to the end even when nobody listens, so the program never blocks.
            let _ = sender.send(line);
        }
    });
    lines
}

fn command(address: &str, pairing: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponticello-source"));
    command
        .args(["--port", "0", "--address", address, "--pairing-out"])
        .arg(pairing)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

struct Running {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
    errors: Receiver<String>,
    port: u16,
    home: TempDir,
    temporary: TempDir,
}

impl Running {
    fn start(address: &str) -> Running {
        let home = tempdir().unwrap();
        let temporary = tempdir().unwrap();
        let mut child = command(address, &home.path().join("pairing.json"))
            .env("TMPDIR", temporary.path())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = lines(child.stdout.take().unwrap());
        let errors = lines(child.stderr.take().unwrap());
        let mut running = Running {
            child,
            input,
            output,
            errors,
            port: 0,
            home,
            temporary,
        };
        let line = running.line();
        let port = line
            .strip_prefix("ready ")
            .and_then(|port| port.parse().ok());
        assert!(port.is_some(), "{line}");
        running.port = port.unwrap();
        running
    }

    fn line(&mut self) -> String {
        match self.output.recv_timeout(LIMIT) {
            Ok(line) => line,
            Err(error) => {
                let errors: Vec<String> = self.errors.try_iter().collect();
                panic!("assertion failed: no line: {error:?}, {errors:?}")
            }
        }
    }

    fn say(&mut self, command: &str) -> String {
        writeln!(self.input.as_mut().unwrap(), "{command}").unwrap();
        self.line()
    }

    fn order(&mut self, command: &str) {
        assert_eq!(self.say(command), format!("ok {command}"));
    }

    fn wait_for_a_held_download(&self) {
        loop {
            match self.errors.recv_timeout(LIMIT) {
                Ok(line) if line == "held download" => return,
                Ok(_) => {}
                Err(error) => panic!("assertion failed: no download was held: {error:?}"),
            }
        }
    }

    fn pairing_file(&self) -> PathBuf {
        self.home.path().join("pairing.json")
    }

    fn pairing(&self) -> Pairing {
        load_pairing(&self.pairing_file()).unwrap()
    }

    fn http(&self) -> Http {
        let mut http = Http::new(&self.pairing()).unwrap();
        http.set_wait(Box::new(|_, _| {}));
        http
    }

    fn sync(&self, card: &Card) -> Result<Report, SyncError> {
        let pairing = self.pairing();
        let job = Job {
            root: card.root.path(),
            state_file: &card.state.path().join("state.db"),
            instance: &pairing.instance,
            playlists: &pairing.playlists,
            policy: Policy {
                free_bytes: u64::MAX,
                reserve_bytes: 0,
                budget_bytes: None,
                removals_confirmed: false,
            },
            history: None,
        };
        run(&job, &self.http(), &AtomicBool::new(false), &Quiet)
    }

    // Starts the download of one song on a thread; the answer comes when it ends.
    fn download(&self) -> (TrackInfo, TempDir, Receiver<Result<(), SyncError>>) {
        let http = self.http();
        http.playlists().unwrap();
        let wanted = fetch(&http, &self.pairing().playlists).unwrap();
        let track = match &wanted.playlists[0].entries[0] {
            Entry::Track(track) => track.clone(),
            Entry::Held(id) => panic!("assertion failed: held {id}"),
        };
        let folder = tempdir().unwrap();
        let part = folder.path().join("song.part");
        let (sender, ended) = mpsc::channel();
        let asked = track.clone();
        thread::spawn(move || {
            let got = http.download(&asked, &part, &AtomicBool::new(false), &mut |_| {});
            let _ = sender.send(got);
        });
        (track, folder, ended)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Quiet;

impl Sink for Quiet {
    fn event(&self, _event: Event) {}
}

struct Card {
    root: TempDir,
    state: TempDir,
}

impl Card {
    fn new() -> Card {
        Card {
            root: tempdir().unwrap(),
            state: tempdir().unwrap(),
        }
    }

    fn files(&self, folder: &str) -> Vec<PathBuf> {
        fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => walk(&path, found),
                    false => found.push(path),
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.root.path().join(folder), &mut found);
        found.sort();
        found
    }

    fn songs(&self) -> Vec<PathBuf> {
        self.files("Music")
    }
}

#[test]
fn it_says_when_it_is_ready() {
    // `start` asserts the line.
    let mut source = Running::start("localhost");
    assert_ne!(source.port, 0);
    source.input = None;
    assert_eq!(
        source.output.recv_timeout(LIMIT),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn a_whole_sync_brings_two_playlists() {
    let source = Running::start("localhost");
    let card = Card::new();
    let report = source.sync(&card).unwrap();
    assert_eq!((report.added, report.playlists), (30, 2));

    let sizes: Vec<u64> = card
        .songs()
        .iter()
        .map(|song| fs::metadata(song).unwrap().len())
        .collect();
    assert_eq!(sizes.len(), 30);
    let (least, most) = (sizes.iter().min(), sizes.iter().max());
    let (least, most) = (*least.unwrap(), *most.unwrap());
    assert!((90_000..=130_000).contains(&least), "{least}");
    assert!((4_500_000..=5_500_000).contains(&most), "{most}");

    let lists: Vec<BTreeSet<String>> = card
        .files("Playlists")
        .iter()
        .map(|list| {
            fs::read_to_string(list)
                .unwrap()
                .lines()
                .filter(|line| !line.starts_with('#'))
                .map(str::to_owned)
                .collect()
        })
        .collect();
    assert_eq!(lists.len(), 2);
    let shared = lists[0].intersection(&lists[1]).count();
    assert!(
        shared > 0 && shared < lists[0].len().min(lists[1].len()),
        "{shared}"
    );
    assert_eq!(lists[0].union(&lists[1]).count(), 30);
}

// The text frames of the tag, and where the audio starts.
fn tag(bytes: &[u8]) -> (Vec<(String, String)>, usize) {
    assert_eq!(&bytes[..5], b"ID3\x03\x00");
    assert!(bytes[6..10].iter().all(|byte| *byte < 0x80));
    let size = bytes[6..10]
        .iter()
        .fold(0, |size, byte| size << 7 | usize::from(*byte));
    let end = 10 + size;
    let (mut at, mut frames) = (10, Vec::new());
    while at < end {
        let name = String::from_utf8(bytes[at..at + 4].to_vec()).unwrap();
        let length = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 10..at + 10 + length];
        assert_eq!(body[0], 0, "Latin-1");
        frames.push((name, String::from_utf8(body[1..].to_vec()).unwrap()));
        at += 10 + length;
    }
    assert_eq!(at, end);
    (frames, end)
}

// MPEG 1 layer III only, which is what the songs are.
fn frames_to_the_end(mut audio: &[u8]) -> usize {
    const KBPS: [usize; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const HZ: [usize; 3] = [44_100, 48_000, 32_000];
    let mut count = 0;
    while !audio.is_empty() {
        assert!(audio.len() >= 4, "{} bytes left", audio.len());
        assert_eq!((audio[0], audio[1] & 0xFE), (0xFF, 0xFA), "frame {count}");
        let kbps = KBPS[usize::from(audio[2] >> 4)];
        let hz = HZ[usize::from(audio[2] >> 2 & 3)];
        let length = 144_000 * kbps / hz + usize::from(audio[2] >> 1 & 1);
        assert!(kbps > 0 && audio.len() >= length, "frame {count} is cut");
        audio = &audio[length..];
        count += 1;
    }
    count
}

#[test]
fn the_songs_are_mp3_with_tags() {
    let source = Running::start("localhost");
    let card = Card::new();
    source.sync(&card).unwrap();
    let (mut titles, mut places) = (BTreeSet::new(), BTreeSet::new());
    for song in card.songs() {
        let bytes = fs::read(&song).unwrap();
        let (frames, audio) = tag(&bytes);
        let value = |name: &str| {
            let found = frames.iter().find(|frame| frame.0 == name);
            let value = found.map(|frame| frame.1.clone()).unwrap_or_default();
            assert!(!value.is_empty(), "no {name} in {song:?}");
            value
        };
        let (title, artist, album) = (value("TIT2"), value("TPE1"), value("TALB"));
        let number: u32 = value("TRCK").parse().unwrap();
        // The tag says what the card's path says.
        let path = song.to_str().unwrap();
        let place = format!("/{artist}/{album}/{number:02} {title} ~");
        assert!(path.contains(&place), "{path}: {place}");
        assert!(titles.insert(title), "{path}");
        assert!(places.insert((album, number)), "{path}");
        assert!(frames_to_the_end(&bytes[audio..]) > 0);
    }
    assert_eq!(titles.len(), 30);
}

// A handshake with the program on 127.0.0.1, asking for `name`.
fn certificate_is_good_for(source: &Running, name: &str) -> Result<(), String> {
    let mut roots = RootCertStore::empty();
    let ca = CertificateDer::from_pem_slice(source.pairing().ca_pem.as_bytes()).unwrap();
    roots.add(ca).unwrap();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let mut client = ClientConnection::new(Arc::new(config), name).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", source.port)).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    while client.is_handshaking() {
        client
            .complete_io(&mut stream)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[test]
fn the_certificate_names_the_address() {
    let source = Running::start("localhost");
    let port = source.port;
    assert_eq!(source.pairing().urls, [format!("https://localhost:{port}")]);
    source.http().ping().unwrap();

    // The emulator's address is an IP, which needs another kind of name.
    let source = Running::start("10.0.2.2");
    let port = source.port;
    assert_eq!(source.pairing().urls, [format!("https://10.0.2.2:{port}")]);
    assert_eq!(certificate_is_good_for(&source, "10.0.2.2"), Ok(()));
    assert!(certificate_is_good_for(&source, "10.0.2.3").is_err());
}

#[test]
fn hold_and_go() {
    let mut source = Running::start("localhost");
    source.order("hold");
    let (track, folder, ended) = source.download();
    source.wait_for_a_held_download();
    assert!(matches!(ended.try_recv(), Err(TryRecvError::Empty)));
    source.order("go");
    ended.recv_timeout(LIMIT).unwrap().unwrap();
    let part = folder.path().join("song.part");
    assert_eq!(fs::metadata(part).unwrap().len(), track.size);
}

#[test]
fn few_leaves_three_songs() {
    let mut source = Running::start("localhost");
    let card = Card::new();
    assert_eq!(source.sync(&card).unwrap().added, 30);

    source.order("few");
    let refusal = Refusal::ManyRemovals { count: 27, of: 30 };
    assert_eq!(source.sync(&card), Err(SyncError::Refused(refusal)));
    let other = Card::new();
    let report = source.sync(&other).unwrap();
    assert_eq!((report.added, report.playlists), (3, 2));

    source.order("all");
    assert_eq!(source.sync(&other).unwrap().added, 27);
    assert_eq!(other.songs().len(), 30);
}

#[test]
fn refuse_key_and_accept_key() {
    let mut source = Running::start("localhost");
    let card = Card::new();
    source.order("refuse_key");
    assert_eq!(source.sync(&card), Err(SyncError::RefusedKey));
    source.order("accept_key");
    assert_eq!(source.sync(&card).unwrap().added, 30);
}

#[test]
fn it_ends_with_its_input() {
    let mut source = Running::start("localhost");
    source.order("hold");
    let (_, _folder, ended) = source.download();
    source.wait_for_a_held_download();
    source.input = None;
    assert_eq!(
        source.output.recv_timeout(LIMIT),
        Err(RecvTimeoutError::Disconnected)
    );
    assert!(source.child.wait().unwrap().success());
    assert!(ended.recv_timeout(LIMIT).unwrap().is_err());
    // The songs went with it.
    assert_eq!(fs::read_dir(source.temporary.path()).unwrap().count(), 0);
}

#[test]
fn the_pairing_file_is_private() {
    let source = Running::start("localhost");
    let file = source.pairing_file();
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let before = fs::read(&file).unwrap();
    let mut second = command("localhost", &file);
    let output = second.stdin(Stdio::null()).output().unwrap();
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn an_unknown_line_is_named() {
    let mut source = Running::start("localhost");
    assert_eq!(source.say("nonsense"), "unknown nonsense");
    source.order("few");
}
