mod compare;

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum_server::tls_rustls::RustlsConfig;
use compare::Problem;
use ponticello_bridge::agent::launch_agent;

use ponticello_bridge::certs::{self, Pem};
use ponticello_bridge::config::{parse_config, Config};
use ponticello_bridge::counts::Counts;
use ponticello_bridge::gallery::{is_video, Gallery};
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{Library, LibraryError};
use ponticello_bridge::osa::MusicApp;
use ponticello_bridge::pairing::{self, Pairing};
use ponticello_bridge::photobook::{PhotoBook, PhotosApp};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::snapshot::{build, Snapshot, SnapshotError};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::{Diskutil, Volumes};
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use rustls::client::danger::ServerCertVerifier;
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::sign::CertifiedKey;
use rustls::RootCertStore;
use toml::{Table, Value};

const USAGE: &str = "usage: ponticello-bridge setup --playlist NAME --root FOLDER \
--listen ADDRESS:PORT --name HOST [--state DIR] [--osascript PROGRAM] [--volume-uuid UUID] \
[--write-history]
       ponticello-bridge serve|doctor [--state DIR] [--osascript PROGRAM] [--volume-uuid UUID] \
[--sips PROGRAM] [--open PROGRAM]
       ponticello-bridge albums [--osascript PROGRAM] [--sips PROGRAM] [--open PROGRAM]
       ponticello-bridge compare --rules FILE --list ID --playlist NAME [--state DIR] \
[--osascript PROGRAM]
       ponticello-bridge agent [--state DIR]";
const SETUP: &[&str] = &[
    "--playlist",
    "--root",
    "--name",
    "--listen",
    "--state",
    "--osascript",
    "--volume-uuid",
    "--write-history",
];
const RUN: &[&str] = &[
    "--state",
    "--osascript",
    "--volume-uuid",
    "--sips",
    "--open",
];
const ALBUMS: &[&str] = &["--osascript", "--sips", "--open"];
const AGENT: &[&str] = &["--state"];
const COMPARE: &[&str] = &["--rules", "--list", "--playlist", "--state", "--osascript"];
// How long a smart playlist may take to follow what was written.
const PAUSE: Duration = Duration::from_secs(5);
// Long enough to answer the question macOS asks the first time.
const MUSIC: Duration = Duration::from_secs(120);
// The player waits 60 seconds for an answer.
const PHOTOS: Duration = Duration::from_secs(20);
// All albums at once took 24 seconds on a real library.
const ALL_ALBUMS: Duration = Duration::from_secs(120);
// Any of these holds an instance, a key or both; a CA alone is used again.
const MADE: [&str; 4] = ["config.toml", "pairing.json", "snapshot.json", "ledger.db"];

// Exit code 2 is for a refusal, 1 for something that failed.
enum Failure {
    Refused(String),
    Failed(String),
}

use Failure::{Failed, Refused};

#[derive(Default)]
struct Args {
    playlists: Vec<String>,
    roots: Vec<String>,
    names: Vec<String>,
    listen: Option<String>,
    state: Option<String>,
    osascript: Option<String>,
    sips: Option<String>,
    open: Option<String>,
    volume_uuid: Option<String>,
    write_history: bool,
    rules: Option<String>,
    list: Option<String>,
}

fn parse(mut words: impl Iterator<Item = String>, known: &[&str]) -> Result<Args, Failure> {
    let mut args = Args::default();
    while let Some(flag) = words.next() {
        // The one flag without a value.
        if flag == "--write-history" && known.contains(&flag.as_str()) {
            if std::mem::replace(&mut args.write_history, true) {
                return Err(Refused(format!("{flag} is given twice\n{USAGE}")));
            }
            continue;
        }
        let Some(value) = words.next() else {
            return Err(Refused(format!("{flag} needs a value\n{USAGE}")));
        };
        if !known.contains(&flag.as_str()) {
            return Err(Refused(format!("unknown argument {flag}\n{USAGE}")));
        }
        let once = match flag.as_str() {
            "--playlist" => {
                args.playlists.push(value);
                continue;
            }
            "--root" => {
                args.roots.push(value);
                continue;
            }
            "--name" => {
                args.names.push(value);
                continue;
            }
            "--listen" => &mut args.listen,
            "--state" => &mut args.state,
            "--osascript" => &mut args.osascript,
            "--volume-uuid" => &mut args.volume_uuid,
            "--sips" => &mut args.sips,
            "--open" => &mut args.open,
            "--rules" => &mut args.rules,
            "--list" => &mut args.list,
            _ => return Err(Refused(format!("unknown argument {flag}\n{USAGE}"))),
        };
        if once.replace(value).is_some() {
            return Err(Refused(format!("{flag} is given twice\n{USAGE}")));
        }
    }
    Ok(args)
}

fn state_folder(given: Option<String>) -> Result<PathBuf, Failure> {
    if let Some(dir) = given {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let home = home.ok_or_else(|| Failed("HOME is not set".to_owned()))?;
    Ok(Path::new(&home).join("Library/Application Support/ponticello"))
}

fn not_set_up(dir: &Path) -> Result<(), Failure> {
    for name in MADE {
        let path = dir.join(name);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(Failed(format!("{}: {error}", path.display()))),
            Ok(_) => {
                return Err(Refused(format!(
                    "{} is already there; nothing was changed",
                    path.display()
                )))
            }
        }
    }
    Ok(())
}

fn music_problem(error: &LibraryError) -> String {
    match error {
        LibraryError::NotRunning => "Music is not running: open it and try again".to_owned(),
        LibraryError::NotAllowed => "not allowed to ask Music: see System Settings, \
            Privacy & Security, Automation"
            .to_owned(),
        other => format!("Music: {other:?}"),
    }
}

fn music_failed(error: LibraryError) -> Failure {
    Failed(music_problem(&error))
}

fn music_app(osascript: Option<&str>, launch: bool) -> MusicApp {
    MusicApp {
        program: PathBuf::from(osascript.unwrap_or("/usr/bin/osascript")),
        timeout: MUSIC,
        launch,
    }
}

fn photos_app(args: &Args, timeout: Duration) -> PhotosApp {
    let program = |given: &Option<String>, usual| PathBuf::from(given.as_deref().unwrap_or(usual));
    PhotosApp {
        osascript: program(&args.osascript, "/usr/bin/osascript"),
        sips: program(&args.sips, "/usr/bin/sips"),
        open: program(&args.open, "/usr/bin/open"),
        timeout,
    }
}

fn photos_problem(error: &LibraryError) -> String {
    match error {
        LibraryError::NotRunning => "Photos is not running: open it and try again".to_owned(),
        LibraryError::NotAllowed => "not allowed to ask Photos: see System Settings, \
            Privacy & Security, Automation"
            .to_owned(),
        LibraryError::PlaylistMissing(id) => format!("there is no album {id}"),
        // The text of another error can name pictures and paths.
        _ => "Photos does not answer".to_owned(),
    }
}

fn pids(music: &MusicApp, wanted: &[String]) -> Result<Vec<String>, Failure> {
    let lists = music.list().map_err(music_failed)?;
    let mut pids = Vec::new();
    for name in wanted {
        let found: Vec<&str> = lists
            .iter()
            .filter(|(_, other)| other == name)
            .map(|(pid, _)| pid.as_str())
            .collect();
        match found.as_slice() {
            [pid] => {
                if !pids.iter().any(|have| have == pid) {
                    pids.push((*pid).to_owned());
                }
            }
            [] => {
                let names: Vec<&str> = lists.iter().map(|(_, name)| name.as_str()).collect();
                return Err(Refused(format!(
                    "no playlist named {name}; there are:\n{}",
                    names.join("\n")
                )));
            }
            several => {
                return Err(Refused(format!(
                    "more than one playlist is named {name}: {}",
                    several.join(", ")
                )))
            }
        }
    }
    Ok(pids)
}

fn roots(given: &[String], uuid: Option<&str>) -> Result<Value, Failure> {
    let mut roots = Vec::new();
    for root in given {
        let folder = fs::canonicalize(root).ok().filter(|path| path.is_dir());
        let folder = folder.ok_or_else(|| Refused(format!("root {root} is not a folder")))?;
        let uuid = match uuid {
            Some(uuid) => uuid.to_owned(),
            None => Diskutil
                .uuid(&folder)
                .map_err(|error| Failed(format!("root {root}: no volume UUID: {error:?}")))?,
        };
        let mut table = Table::new();
        table.insert("path".to_owned(), Value::String(root.clone()));
        table.insert("volume_uuid".to_owned(), Value::String(uuid));
        roots.push(Value::Table(table));
    }
    Ok(Value::Array(roots))
}

fn strings(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

// Never replaces a file.
fn create(path: &Path, contents: &str) -> Result<(), Failure> {
    let failed = |error: std::io::Error| Failed(format!("{}: {error}", path.display()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(failed)?;
    let written = file
        .set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|()| file.write_all(contents.as_bytes()))
        .and_then(|()| file.sync_all());
    if written.is_err() {
        // Ours, and half written.
        let _ = fs::remove_file(path);
    }
    written.map_err(failed)
}

fn setup(args: Args) -> Result<String, Failure> {
    let needed = |what: &str| Refused(format!("{what} is missing\n{USAGE}"));
    let listen = args.listen.ok_or_else(|| needed("--listen"))?;
    if args.playlists.is_empty() {
        return Err(needed("--playlist"));
    }
    if args.roots.is_empty() {
        return Err(needed("--root"));
    }
    if args.names.is_empty() {
        return Err(needed("--name"));
    }
    let bad_name = args
        .names
        .iter()
        .find(|name| ServerName::try_from(name.as_str()).is_err());
    if let Some(name) = bad_name {
        return Err(Refused(format!("{name} is not a host name or an address")));
    }
    let port = listen
        .parse::<SocketAddr>()
        .map_err(|_| Refused(format!("{listen} is not an address and a port")))?
        .port();
    let dir = state_folder(args.state)?;
    not_set_up(&dir)?;

    let music = music_app(args.osascript.as_deref(), false);
    let pids = pids(&music, &args.playlists)?;

    let key = pairing::new_key().map_err(Failed)?;
    let instance: String = pairing::new_key()
        .map_err(Failed)?
        .chars()
        .take(8)
        .collect();
    let mut config = Table::new();
    config.insert("instance".to_owned(), Value::String(instance.clone()));
    config.insert("listen".to_owned(), Value::String(listen));
    config.insert("names".to_owned(), strings(&args.names));
    config.insert("playlists".to_owned(), strings(&pids));
    let hash = sha256_hex(key.as_bytes());
    config.insert("api_key_sha256".to_owned(), Value::String(hash));
    config.insert("launch_music".to_owned(), Value::Boolean(false));
    config.insert(
        "write_history".to_owned(),
        Value::Boolean(args.write_history),
    );
    let uuid = args.volume_uuid.as_deref();
    config.insert("roots".to_owned(), roots(&args.roots, uuid)?);
    let config = toml::to_string(&config).map_err(|e| Failed(e.to_string()))?;
    // Checked before the first file, so a refusal leaves nothing behind.
    parse_config(&config).map_err(Refused)?;

    let (ca_pem, _) = certs::ensure(&dir, &args.names).map_err(Failed)?;
    let pairing = Pairing {
        version: 1,
        urls: pairing::urls(&args.names, port),
        ca_pem,
        api_key: key,
        playlists: pids
            .iter()
            .map(|pid| make_id(IdKind::Playlist, &instance, pid))
            .collect(),
        instance,
    };
    let json = serde_json::to_string_pretty(&pairing).map_err(|e| Failed(e.to_string()))?;
    let paired = dir.join("pairing.json");
    create(&paired, &json)?;
    if let Err(failure) = create(&dir.join("config.toml"), &config) {
        let _ = fs::remove_file(&paired);
        return Err(failure);
    }
    Ok(format!("set up; the pairing file is {}", paired.display()))
}

// Stands in for diskutil when --volume-uuid is given.
struct Fixed(String);

impl Volumes for Fixed {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(self.0.clone())
    }
}

fn roots_of(config: &Config, uuid: Option<String>) -> Roots {
    let volumes: Box<dyn Volumes> = match uuid {
        Some(uuid) => Box::new(Fixed(uuid)),
        None => Box::new(Diskutil),
    };
    Roots::new(config.roots.clone(), volumes)
}

fn load(dir: &Path) -> Result<Config, Failure> {
    let path = dir.join("config.toml");
    let failed = |error: std::io::Error| Failed(format!("{}: {error}", path.display()));
    let mode = fs::metadata(&path).map_err(failed)?.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(Refused(format!(
            "{0} is open to others: chmod 600 '{0}'",
            path.display()
        )));
    }
    let text = fs::read_to_string(&path).map_err(failed)?;
    parse_config(&text).map_err(|error| Refused(format!("{}: {error}", path.display())))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

fn serve(args: Args) -> Result<(), Failure> {
    let book = photos_app(&args, PHOTOS);
    let dir = state_folder(args.state)?;
    let config = load(&dir)?;
    // Taken first, so that a second serve changes nothing.
    let listener = TcpListener::bind(&config.listen)
        .map_err(|error| Failed(format!("cannot listen on {}: {error}", config.listen)))?;
    // The player trusts the CA it was paired with, so serve never makes one.
    for name in ["ca.pem", "ca.key"] {
        if !dir.join(name).is_file() {
            return Err(Failed(format!("{}: {name} is missing", dir.display())));
        }
    }
    let (_, leaf) = certs::ensure(&dir, &config.names).map_err(Failed)?;
    let ledger = Ledger::open(&dir.join("ledger.db"), &config.instance)
        .map_err(|error| Failed(format!("ledger.db: {error}")))?;

    let roots = Arc::new(roots_of(&config, args.volume_uuid));
    let osascript = args.osascript.as_deref();
    let counts = config
        .write_history
        .then(|| Box::new(music_app(osascript, config.launch_music)) as Box<dyn Counts>);
    let source = Source::new(
        Box::new(music_app(osascript, config.launch_music)),
        roots.clone(),
        &config,
        dir.join("snapshot.json"),
        Box::new(now),
    )
    .with_history(ledger, counts, Box::new(|| thread::sleep(PAUSE)))
    .with_stars(
        Box::new(music_app(osascript, config.launch_music)),
        config.write_stars,
    );
    let gallery = (!config.photo_albums.is_empty()).then(|| {
        Gallery::new(
            Box::new(book),
            config.photo_albums.clone(),
            &config.instance,
            dir.join("photos"),
            Box::new(now),
        )
    });
    let app = router(Arc::new(App {
        source,
        roots,
        config,
        gallery,
    }));

    // Fails only when there already is a provider, which will do.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let failed = |error: std::io::Error| Failed(format!("cannot serve: {error}"));
    tokio::runtime::Runtime::new()
        .map_err(failed)?
        .block_on(async move {
            let tls = RustlsConfig::from_pem(leaf.cert.into_bytes(), leaf.key.into_bytes()).await?;
            listener.set_nonblocking(true)?;
            let address = listener.local_addr()?;
            let server = axum_server::from_tcp_rustls(listener, tls)?;
            println!("listening on {address}");
            server.serve(app.into_make_service()).await
        })
        .map_err(failed)
}

// Reads only: serve is the one that makes a new leaf.
fn certificates(dir: &Path, names: &[String]) -> Result<(), String> {
    let read =
        |name: &str| fs::read_to_string(dir.join(name)).map_err(|error| format!("{name}: {error}"));
    if read("leaf.names")? != names.join("\n") {
        return Err("the leaf is for other names: restart serve".to_owned());
    }
    let text = |error: &dyn std::fmt::Debug| format!("{error:?}");
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    // The certificate of a pair, once its key is found to fit.
    let cert = |pair: Pem| {
        let cert = CertificateDer::from_pem_slice(pair.cert.as_bytes()).map_err(|e| text(&e))?;
        let key = PrivateKeyDer::from_pem_slice(pair.key.as_bytes()).map_err(|e| text(&e))?;
        CertifiedKey::from_der(vec![cert.clone()], key, &provider).map_err(|e| text(&e))?;
        Ok::<_, String>(cert)
    };
    let ca = cert(Pem {
        cert: read("ca.pem")?,
        key: read("ca.key")?,
    })?;
    let leaf = cert(Pem {
        cert: read("leaf.pem")?,
        key: read("leaf.key")?,
    })?;
    let mut trusted = RootCertStore::empty();
    trusted.add(ca).map_err(|e| text(&e))?;
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(trusted), provider.clone())
        .build()
        .map_err(|e| text(&e))?;
    for name in names {
        let server = ServerName::try_from(name.as_str()).map_err(|e| text(&e))?;
        verifier
            .verify_server_cert(&leaf, &[], &server, &[], UnixTime::now())
            .map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

fn drive_problem(error: &RootError) -> String {
    match error {
        RootError::NotMounted(root) => format!("{} is not there", root.display()),
        RootError::WrongVolume(root) => {
            format!("{} is not on the volume it was set up on", root.display())
        }
        other => format!("{other:?}"),
    }
}

fn print_playlists(snapshot: &Snapshot) {
    for list in &snapshot.playlists {
        let (held, skipped) = snapshot
            .absent
            .get(&list.info.id)
            .map_or((0, 0), |(held, skipped)| (held.len(), skipped.len()));
        println!(
            "playlist {}: {} entries, {held} held, {skipped} skipped",
            list.info.name,
            list.entry.len()
        );
    }
}

fn doctor(args: Args) -> Result<(), Failure> {
    let book = photos_app(&args, PHOTOS);
    let dir = state_folder(args.state)?;
    let config = load(&dir)?;
    let roots = roots_of(&config, args.volume_uuid);
    let music = music_app(args.osascript.as_deref(), config.launch_music);
    let raw: Result<Vec<_>, _> = config
        .playlists
        .iter()
        .map(|pid| music.playlist(pid))
        .collect();
    let snapshot = raw
        .as_ref()
        .ok()
        .map(|raw| build(raw, &roots, &config.instance, now()));
    let mut well = true;

    let drive = match (roots.verify(), &snapshot) {
        (Err(error), _) => Some(error),
        (Ok(()), Some(Err(SnapshotError::Drive(error)))) => Some(error.clone()),
        _ => None,
    };
    match drive {
        None => println!("drive: ok"),
        Some(error) => {
            well = false;
            println!("drive: {}", drive_problem(&error));
        }
    }
    match &raw {
        Ok(_) => println!("music: ok"),
        Err(error) => {
            well = false;
            println!("music: {}", music_problem(error));
        }
    }
    match certificates(&dir, &config.names) {
        Ok(()) => println!("certificates: ok"),
        Err(error) => {
            well = false;
            println!("certificates: {error}");
        }
    }
    match &snapshot {
        Some(Ok(snapshot)) => print_playlists(snapshot),
        Some(Err(SnapshotError::LooksBroken { held, of })) => {
            well = false;
            println!("playlists: {held} of {of} files are in doubt");
        }
        _ => {}
    }
    let ledger = dir.join("ledger.db");
    if ledger.exists() {
        let writing = if config.write_history { "on" } else { "off" };
        match Ledger::open(&ledger, &config.instance).and_then(|ledger| ledger.tally()) {
            Ok((waiting, 0)) => {
                println!("history: {waiting} waiting, 0 in doubt, writing {writing}");
            }
            // Kept for good, so it is told and is not a fault to mend.
            Ok((waiting, doubt)) => println!(
                "history: {doubt} listens are in doubt and stay unwritten; \
                 {waiting} waiting, writing {writing}"
            ),
            Err(error) => {
                well = false;
                println!("history: {error}");
            }
        }
        let writing = if config.write_stars { "on" } else { "off" };
        match Ledger::open(&ledger, &config.instance).and_then(|ledger| ledger.waiting_stars()) {
            Ok(waiting) => println!("stars: {} waiting, writing {writing}", waiting.len()),
            Err(error) => {
                well = false;
                println!("stars: {error}");
            }
        }
    }
    // Never through the gallery: that would delete the exports of a running serve.
    for id in &config.photo_albums {
        match book.album(id) {
            Ok(album) => {
                let pictures = album.items.iter().filter(|i| !is_video(&i.filename));
                println!("photos: {}, {} pictures", album.name, pictures.count());
            }
            Err(error) => {
                well = false;
                println!("photos: {}", photos_problem(&error));
            }
        }
    }
    if well {
        Ok(())
    } else {
        Err(Failed("see the lines above".to_owned()))
    }
}

fn compare_problem(problem: Problem) -> Failure {
    match problem {
        Problem::Refused(why) => Refused(why),
        Problem::Music(error) => music_failed(error),
    }
}

// Only reads.
fn compare_lists(args: Args) -> Result<(), Failure> {
    let needed = |what: &str| Refused(format!("{what} is missing\n{USAGE}"));
    let file = args.rules.ok_or_else(|| needed("--rules"))?;
    let list = args.list.ok_or_else(|| needed("--list"))?;
    let [playlist] = args.playlists.as_slice() else {
        return Err(Refused(format!("give --playlist once\n{USAGE}")));
    };
    let config = load(&state_folder(args.state)?)?;
    let text = fs::read_to_string(&file).map_err(|error| Refused(format!("{file}: {error}")))?;
    let rules = compare::rules(&text, &list).map_err(compare_problem)?;
    let music = music_app(args.osascript.as_deref(), config.launch_music);
    let found = pids(&music, std::slice::from_ref(playlist))?;
    let [pid] = found.as_slice() else {
        return Err(Failed(format!("no one playlist is named {playlist}")));
    };
    let answer =
        compare::compare(&rules, &music, pid, &config.instance, now()).map_err(compare_problem)?;
    print!("{}", answer.report);
    if answer.same {
        Ok(())
    } else {
        Err(Failed("the two differ".to_owned()))
    }
}

fn agent(args: Args) -> Result<(), Failure> {
    let failed = |error: std::io::Error| Failed(error.to_string());
    // launchd starts in another folder, so both paths are made absolute.
    let dir = std::path::absolute(state_folder(args.state)?).map_err(failed)?;
    let program = std::env::current_exe()
        .and_then(std::path::absolute)
        .map_err(failed)?;
    print!("{}", launch_agent(&program, &dir, &dir.join("bridge.log")));
    Ok(())
}

fn albums(args: Args) -> Result<(), Failure> {
    let albums = photos_app(&args, ALL_ALBUMS)
        .albums()
        .map_err(|error| Failed(photos_problem(&error)))?;
    for (id, name) in albums {
        println!("{id}\t{name}");
    }
    Ok(())
}

fn run() -> Result<(), Failure> {
    let words: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let mut words = words
        .map_err(|_| Refused("an argument is not UTF-8".to_owned()))?
        .into_iter();
    match words.next().as_deref() {
        Some("setup") => setup(parse(words, SETUP)?).map(|done| println!("{done}")),
        Some("serve") => serve(parse(words, RUN)?),
        Some("doctor") => doctor(parse(words, RUN)?),
        Some("compare") => compare_lists(parse(words, COMPARE)?),
        Some("albums") => albums(parse(words, ALBUMS)?),
        Some("agent") => agent(parse(words, AGENT)?),
        _ => Err(Refused(USAGE.to_owned())),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Refused(why)) => {
            eprintln!("{why}");
            ExitCode::from(2)
        }
        Err(Failed(why)) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
