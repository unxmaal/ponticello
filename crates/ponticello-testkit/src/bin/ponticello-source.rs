use std::collections::BTreeMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, BufRead, Write};
use std::net::TcpListener;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::gallery::Gallery;
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_bridge::photobook::{Item, PhotoBook, RawAlbum};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::stars::StarBook;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::envelope::failed;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::Listen;
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::songs;
use rusqlite::{Connection, OpenFlags};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde_json::json;
use tokio::runtime::Runtime;
use tokio::sync::watch;

const USAGE: &str =
    "usage: ponticello-source --port N --address HOST --pairing-out FILE [--history] [--photos FOLDER]";
const INSTANCE: &str = "5ca1ab1e";
const VOLUME: &str = "made-up songs";
const LISTS: [(&str, &str); 2] = [
    ("AAAAAAAAAAAAAAAA", "Morning"),
    ("BBBBBBBBBBBBBBBB", "Evening"),
];
// Longer than the source's own 60 seconds between two refreshes.
const PAST_FRESH: i64 = 61;

struct Args {
    port: u16,
    address: String,
    pairing_out: PathBuf,
    history: bool,
    photos: Option<PathBuf>,
}

fn args() -> Option<Args> {
    let (mut port, mut address, mut pairing_out) = (None, None, None);
    let mut history = false;
    let mut photos = None;
    let mut given = std::env::args_os().skip(1);
    while let Some(name) = given.next() {
        if name == "--history" {
            history = true;
            continue;
        }
        let value = given.next()?;
        match name.to_str()? {
            "--port" => port = Some(value.to_str()?.parse().ok()?),
            "--address" => address = Some(value.into_string().ok()?),
            "--pairing-out" => pairing_out = Some(PathBuf::from(value)),
            "--photos" => photos = Some(PathBuf::from(value)),
            _ => return None,
        }
    }
    Some(Args {
        port: port?,
        address: address?,
        pairing_out: pairing_out?,
        history,
        photos,
    })
}

struct Volume;

impl Volumes for Volume {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(VOLUME.to_owned())
    }
}

// What the commands change while requests are served.
struct Switches {
    held: watch::Sender<bool>,
    refused: AtomicBool,
    failing: AtomicBool,
    stars_failing: AtomicBool,
    photos_failing: AtomicBool,
}

// The stars of the made-up library, shared by the source and the commands.
#[derive(Default)]
struct Rated {
    ratings: Mutex<BTreeMap<String, u32>>,
    writing: AtomicBool,
}

impl Rated {
    fn ratings(&self) -> MutexGuard<'_, BTreeMap<String, u32>> {
        self.ratings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Book(Arc<Rated>);

impl StarBook for Book {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError> {
        Ok(self.0.ratings().clone())
    }

    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        let mut done = Vec::new();
        // The source is always told to write, so that commands can switch it here.
        if !self.0.writing.load(Ordering::SeqCst) {
            return Ok(done);
        }
        let mut ratings = self.0.ratings();
        for (pid, before, rating) in wishes {
            if let Some(now) = ratings.get_mut(pid).filter(|now| **now == *before) {
                *now = *rating;
                done.push(pid.clone());
            }
        }
        Ok(done)
    }
}

// The albums are the folders in this folder, which is only read.
struct Folder(PathBuf);

impl PhotoBook for Folder {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError> {
        let found = names(&self.0, Path::is_dir)?;
        Ok(found.into_iter().map(|name| (name.clone(), name)).collect())
    }

    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError> {
        let folder = self.0.join(id);
        let mut items = Vec::new();
        for filename in names(&folder, is_jpeg)? {
            let file = fs::metadata(folder.join(&filename)).map_err(unread)?;
            items.push(Item {
                id: format!("{id}/{filename}"),
                filename,
                taken: file.mtime(),
                width: 0,
                height: 0,
                size: file.len(),
            });
        }
        Ok(RawAlbum {
            id: id.to_owned(),
            name: id.to_owned(),
            items,
        })
    }

    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError> {
        // Not `fs::copy`, which would take along a lock on the given file.
        let made = folder.join("export-copy.jpg");
        let bytes = fs::read(self.0.join(item)).map_err(unread)?;
        fs::write(&made, bytes).map_err(unread)?;
        Ok(made)
    }
}

fn unread(error: io::Error) -> LibraryError {
    LibraryError::Failed(error.to_string())
}

// The names in the folder that are wanted, in order; hidden ones never are.
fn names(folder: &Path, wanted: fn(&Path) -> bool) -> Result<Vec<String>, LibraryError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(unread)? {
        let entry = entry.map_err(unread)?;
        let name = entry.file_name().into_string().unwrap_or_default();
        if !name.is_empty() && !name.starts_with('.') && wanted(&entry.path()) {
            found.push(name);
        }
    }
    found.sort();
    Ok(found)
}

fn is_jpeg(path: &Path) -> bool {
    let suffix = path.extension().and_then(|suffix| suffix.to_str());
    let jpeg = |suffix: &str| ["jpg", "jpeg"].contains(&suffix.to_ascii_lowercase().as_str());
    path.is_file() && suffix.is_some_and(jpeg)
}

async fn gate(State(switches): State<Arc<Switches>>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let open_to_all = path.contains("getOpenSubsonicExtensions");
    if switches.refused.load(Ordering::SeqCst) && !open_to_all {
        return Json(failed(44, "wrong API key")).into_response();
    }
    if path.contains("ponticelloListens") && switches.failing.load(Ordering::SeqCst) {
        return Json(failed(0, "the listens cannot be stored")).into_response();
    }
    if path.contains("ponticelloStars") && switches.stars_failing.load(Ordering::SeqCst) {
        return Json(failed(0, "the stars cannot be kept")).into_response();
    }
    if path.contains("ponticelloPhotos") && switches.photos_failing.load(Ordering::SeqCst) {
        return Json(failed(0, "the photos cannot be read")).into_response();
    }
    if path.contains("download") {
        let mut held = switches.held.subscribe();
        if *held.borrow() {
            eprintln!("held download");
            // The sender lives as long as the switches do.
            let _ = held.wait_for(|held| !*held).await;
        }
    }
    next.run(request).await
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn serve(
    listener: TcpListener,
    leaf: &Pem,
    app: Arc<App>,
    switches: Arc<Switches>,
) -> Result<Runtime, String> {
    // rustls deprecates ring for lacking post-quantum key exchange; the runbook picks ring.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let cert = CertificateDer::from_pem_slice(leaf.cert.as_bytes())
        .map_err(|error| format!("{error:?}"))?;
    let key =
        PrivateKeyDer::from_pem_slice(leaf.key.as_bytes()).map_err(|error| format!("{error:?}"))?;
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(text)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(text)?;
    listener.set_nonblocking(true).map_err(text)?;
    let runtime = Runtime::new().map_err(text)?;
    let server = {
        let _inside = runtime.enter();
        let config = RustlsConfig::from_config(Arc::new(config));
        axum_server::from_tcp_rustls(listener, config).map_err(text)?
    };
    let router = router(app).layer(from_fn_with_state(switches, gate));
    runtime.spawn(server.serve(router.into_make_service()));
    Ok(runtime)
}

fn playlists(tracks: &[RawTrack], ranges: [std::ops::Range<usize>; 2]) -> Vec<RawPlaylist> {
    LISTS
        .iter()
        .zip(ranges)
        .map(|((pid, name), range)| RawPlaylist {
            pid: (*pid).to_owned(),
            name: (*name).to_owned(),
            tracks: tracks.get(range).unwrap_or_default().to_vec(),
        })
        .collect()
}

fn all(tracks: &[RawTrack]) -> Vec<RawPlaylist> {
    playlists(tracks, [0..20, 15..30])
}

fn few(tracks: &[RawTrack]) -> Vec<RawPlaylist> {
    playlists(tracks, [0..2, 1..3])
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

// Never over an existing file: it may be the pairing with the real library.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(bytes)
}

fn say(line: &str) {
    // A reader that went away also closes the input, which ends the program.
    let _ = writeln!(io::stdout(), "{line}");
}

// The table itself, because the ledger only lists the listens that have no mark.
fn kept(ledger: &Path) -> Result<Vec<Listen>, String> {
    let db = Connection::open_with_flags(ledger, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(text)?;
    let mut query = db
        .prepare("SELECT body FROM listens ORDER BY rowid")
        .map_err(text)?;
    let rows = query
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(text)?;
    let mut listens = rows
        .map(|body| serde_json::from_str(&body.map_err(text)?).map_err(text))
        .collect::<Result<Vec<Listen>, String>>()?;
    listens.sort_by_key(|listen| listen.started);
    Ok(listens)
}

fn print_listens(ledger: &Path, tracks: &[RawTrack]) -> Result<(), String> {
    for listen in kept(ledger)? {
        let title = tracks
            .iter()
            .find(|track| make_id(IdKind::Track, INSTANCE, &track.pid) == listen.track)
            .map_or("", |track| track.name.as_str());
        say(&json!({
            "id": listen.id, "track": listen.track, "title": title,
            "started": listen.started, "ended": listen.ended,
            "duration_ms": listen.duration_ms, "left_at_ms": listen.left_at_ms,
            "end": listen.end,
        })
        .to_string());
    }
    Ok(())
}

fn print_stars(rated: &Rated, tracks: &[RawTrack]) {
    let ratings = rated.ratings();
    for track in tracks {
        let rating = ratings.get(&track.pid).copied().unwrap_or(0);
        if rating > 0 {
            let id = json!(make_id(IdKind::Track, INSTANCE, &track.pid));
            let title = json!(track.name);
            say(&format!(
                r#"{{"track":{id},"title":{title},"rating":{rating}}}"#
            ));
        }
    }
}

// `N R` of `star N R`: the song with this number, the first being 1.
fn set_star(rated: &Rated, tracks: &[RawTrack], words: &str) -> Option<()> {
    let mut words = words.split_whitespace();
    let number: usize = words.next()?.parse().ok()?;
    let rating: u32 = words.next()?.parse().ok()?;
    let track = tracks.get(number.checked_sub(1)?)?;
    if rating > 100 || words.next().is_some() {
        return None;
    }
    rated.ratings().insert(track.pid.clone(), rating);
    Some(())
}

fn source(args: &Args) -> Result<(), String> {
    let media = tempfile::tempdir().map_err(text)?;
    // For the snapshot file, which is not one of the songs.
    let home = tempfile::tempdir().map_err(text)?;
    let tracks = songs::make(media.path()).map_err(text)?;
    let library = FakeLibrary::new(all(&tracks));
    let key = new_key()?;
    let config = Config {
        instance: INSTANCE.to_owned(),
        listen: format!("127.0.0.1:{}", args.port),
        names: vec![args.address.clone()],
        playlists: LISTS.iter().map(|(pid, _)| (*pid).to_owned()).collect(),
        api_key_sha256: sha256_hex(key.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: Vec::new(),
        roots: vec![RootConfig {
            path: media.path().to_path_buf(),
            volume_uuid: VOLUME.to_owned(),
        }],
    };
    let listener = TcpListener::bind(&config.listen).map_err(text)?;
    let port = listener.local_addr().map_err(text)?.port();
    let ca = make_ca()?;
    let leaf = make_leaf(&ca, &config.names)?;
    let pairing = Pairing {
        version: 1,
        instance: INSTANCE.to_owned(),
        urls: urls(&config.names, port),
        ca_pem: ca.cert,
        api_key: key,
        playlists: config
            .playlists
            .iter()
            .map(|pid| make_id(IdKind::Playlist, INSTANCE, pid))
            .collect(),
    };
    let roots = Arc::new(Roots::new(config.roots.clone(), Box::new(Volume)));
    let ahead = Arc::new(AtomicI64::new(0));
    let theirs = ahead.clone();
    let source = Source::new(
        Box::new(library.clone()),
        roots.clone(),
        &config,
        home.path().join("snapshot.json"),
        Box::new(move || now() + theirs.load(Ordering::SeqCst)),
    );
    let ledger = args.history.then(|| home.path().join("ledger.db"));
    let source = match &ledger {
        // No counts, so nothing is ever written to Music.
        Some(file) => source.with_history(Ledger::open(file, INSTANCE)?, None, Box::new(|| {})),
        None => source,
    };
    let rated = Arc::new(Rated::default());
    rated
        .ratings()
        .extend(tracks.iter().map(|track| (track.pid.clone(), 0)));
    let source = source.with_stars(Box::new(Book(rated.clone())), true);
    let gallery = match &args.photos {
        Some(folder) => {
            let book = Folder(folder.clone());
            let albums = book.albums().map_err(|error| format!("{error:?}"))?;
            Some(Gallery::new(
                Box::new(book),
                albums.into_iter().map(|(id, _)| id).collect(),
                INSTANCE,
                home.path().join("photos"),
                Box::new(now),
            ))
        }
        None => None,
    };
    let app = Arc::new(App {
        source,
        roots,
        config,
        gallery,
    });
    let switches = Arc::new(Switches {
        held: watch::Sender::new(false),
        refused: AtomicBool::new(false),
        failing: AtomicBool::new(false),
        stars_failing: AtomicBool::new(false),
        photos_failing: AtomicBool::new(false),
    });
    // Dropped before the folders, so nothing is served while they go.
    let _server = serve(listener, &leaf, app, switches.clone())?;
    let json = serde_json::to_vec(&pairing).map_err(text)?;
    write_private(&args.pairing_out, &json)
        .map_err(|error| format!("{}: {error}", args.pairing_out.display()))?;
    say(&format!("ready {port}"));

    // Bytes, so that a line that is not UTF-8 does not end the program.
    for line in io::stdin().lock().split(b'\n') {
        let line = line.map_err(text)?;
        let line = String::from_utf8_lossy(&line);
        let command = line.trim();
        match command {
            "hold" => drop(switches.held.send_replace(true)),
            "go" => drop(switches.held.send_replace(false)),
            "few" | "all" => {
                library.set(if command == "few" {
                    few(&tracks)
                } else {
                    all(&tracks)
                });
                ahead.fetch_add(PAST_FRESH, Ordering::SeqCst);
            }
            "listens" => {
                if let Some(file) = &ledger {
                    print_listens(file, &tracks)?;
                }
            }
            "fail_listens" if ledger.is_some() => switches.failing.store(true, Ordering::SeqCst),
            "store_listens" if ledger.is_some() => switches.failing.store(false, Ordering::SeqCst),
            "stars" if ledger.is_some() => print_stars(&rated, &tracks),
            "write_stars" if ledger.is_some() => rated.writing.store(true, Ordering::SeqCst),
            "keep_stars" if ledger.is_some() => rated.writing.store(false, Ordering::SeqCst),
            "fail_stars" if ledger.is_some() => {
                switches.stars_failing.store(true, Ordering::SeqCst)
            }
            "serve_stars" if ledger.is_some() => {
                switches.stars_failing.store(false, Ordering::SeqCst)
            }
            "fail_photos" if args.photos.is_some() => {
                switches.photos_failing.store(true, Ordering::SeqCst)
            }
            "serve_photos" if args.photos.is_some() => {
                switches.photos_failing.store(false, Ordering::SeqCst)
            }
            "refuse_key" => switches.refused.store(true, Ordering::SeqCst),
            "accept_key" => switches.refused.store(false, Ordering::SeqCst),
            _ if ledger.is_some()
                && command
                    .strip_prefix("star ")
                    .and_then(|words| set_star(&rated, &tracks, words))
                    .is_some() => {}
            _ => {
                say(&format!("unknown {command}"));
                continue;
            }
        }
        say(&format!("ok {command}"));
    }
    Ok(())
}

fn main() -> ExitCode {
    let Some(args) = args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match source(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ponticello-source: {error}");
            ExitCode::FAILURE
        }
    }
}
