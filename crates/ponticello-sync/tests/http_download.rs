use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use axum::routing::post;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf};
use ponticello_proto::envelope;
use ponticello_sync::http::{Http, Pairing};
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_testkit::fault_server::{FaultServer, Reply};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tempfile::TempDir;

const SIZE: usize = 4170;

struct Fixture {
    server: FaultServer,
    http: Http,
    _dir: TempDir,
    part: PathBuf,
}

fn setup() -> Fixture {
    let server = FaultServer::start().unwrap();
    let http = Http::plain(&server.url(), "key").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("song.part");
    Fixture {
        server,
        http,
        _dir: dir,
        part,
    }
}

impl Fixture {
    fn download(
        &self,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        self.download_sized(SIZE, cancel, progress)
    }

    fn download_sized(
        &self,
        size: usize,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        let track = TrackInfo {
            id: "tr-y".to_owned(),
            rev: "4170-7".to_owned(),
            title: "One".to_owned(),
            artist: "A".to_owned(),
            album: "X".to_owned(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 100,
            size: size as u64,
            suffix: "mp3".to_owned(),
        };
        self.http.download(&track, &self.part, cancel, progress)
    }

    fn get(&self) -> Result<(), SyncError> {
        self.download(&AtomicBool::new(false), &mut |_| {})
    }
}

fn song(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i % 251) as u8).collect()
}

// no Content-Length: the body ends when the server closes
fn unsized_audio(length: usize) -> Reply {
    Reply::new(200)
        .header("Content-Type", "audio/mpeg")
        .body(song(length))
}

fn audio() -> Reply {
    unsized_audio(SIZE).header("Content-Length", "4170")
}

fn source(result: Result<(), SyncError>) -> String {
    match result {
        Err(SyncError::Source(message)) => message,
        other => panic!("not a Source error: {other:?}"),
    }
}

#[test]
fn the_part_file_is_the_song() {
    let f = setup();
    f.server.push(audio());
    let mut last = 0;
    f.download(&AtomicBool::new(false), &mut |n| last = n)
        .unwrap();
    assert_eq!(fs::read(&f.part).unwrap(), song(SIZE));
    assert_eq!(last, 4170);
    let requests = f.server.requests();
    assert_eq!(requests[0].path, "/rest/download");
    let body = String::from_utf8(requests[0].body.clone()).unwrap();
    assert!(body.split('&').any(|field| field == "id=tr-y"), "{body}");
    // a song of several pieces: progress counts all that has arrived
    f.server.push(unsized_audio(300_000));
    let mut seen = Vec::new();
    f.download_sized(300_000, &AtomicBool::new(false), &mut |n| seen.push(n))
        .unwrap();
    assert!(
        seen.len() > 1 && seen.is_sorted_by(|a, b| a < b),
        "{seen:?}"
    );
    assert_eq!(seen.last(), Some(&300_000));
    assert_eq!(fs::read(&f.part).unwrap(), song(300_000));
    past_a_dead_address();
}

#[test]
fn a_short_body_is_an_error() {
    let f = setup();
    f.server.push(audio().cut_after(1000));
    source(f.get());
    assert_eq!(fs::read(&f.part).unwrap(), song(1000));
    // the same without a length to say it is short
    f.server.push(unsized_audio(1000));
    source(f.get());
    assert_eq!(fs::read(&f.part).unwrap(), song(1000));
}

#[test]
fn the_wrong_length_is_refused() {
    let f = setup();
    f.server
        .push(unsized_audio(SIZE).header("Content-Length", "5"));
    source(f.get());
    assert!(!f.part.exists());
}

#[test]
fn more_than_promised_is_refused() {
    let f = setup();
    f.server.push(unsized_audio(5000));
    source(f.get());
    assert!(fs::metadata(&f.part).unwrap().len() <= 4170);
}

#[test]
fn json_instead_of_audio_is_an_error() {
    let f = setup();
    let body = serde_json::to_vec(&envelope::failed(70, "No such song")).unwrap();
    let length = body.len().to_string();
    f.server.push(
        Reply::new(200)
            .header("Content-Type", "application/json")
            .header("Content-Length", &length)
            .body(body),
    );
    let message = source(f.get());
    assert!(message.contains("No such song"), "{message}");
    assert!(!f.part.exists());
}

#[test]
fn cancel_stops_it() {
    let f = setup();
    f.server.push(audio().stall_after(1000));
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let got = f.download(&cancel, &mut |_| cancel.store(true, Ordering::SeqCst));
    assert_eq!(got, Err(SyncError::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(5));
    // cancelled later, while nothing arrives
    f.server.push(audio().stall_after(1000));
    let cancel = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let got = f.download(&cancel, &mut |_| {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            cancel.store(true, Ordering::SeqCst);
        });
    });
    assert_eq!(got, Err(SyncError::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_stall_ends_by_itself() {
    let mut f = setup();
    f.http.set_stall(Duration::from_millis(300));
    f.server.push(audio().stall_after(1000));
    let start = Instant::now();
    source(f.get());
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(fs::read(&f.part).unwrap(), song(1000));
}

// a paired client whose first address is closed
fn past_a_dead_address() {
    let ca = make_ca().unwrap();
    let leaf = make_leaf(&ca, &["127.0.0.1".to_owned()]).unwrap();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(leaf.cert.as_bytes()).unwrap()],
            PrivateKeyDer::from_pem_slice(leaf.key.as_bytes()).unwrap(),
        )
        .unwrap();
    let router = axum::Router::new().route(
        "/rest/download",
        post(|| async { ([("content-type", "audio/mpeg")], song(SIZE)) }),
    );
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let open = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = {
        let _inside = runtime.enter();
        let config = RustlsConfig::from_config(Arc::new(config));
        axum_server::from_tcp_rustls(listener, config).unwrap()
    };
    runtime.spawn(server.serve(router.into_make_service()));
    let http = Http::new(&Pairing {
        version: 1,
        instance: "0123abcd".to_owned(),
        urls: vec![format!("https://{closed}"), format!("https://{open}")],
        ca_pem: ca.cert,
        api_key: "key".to_owned(),
        playlists: Vec::new(),
    })
    .unwrap();
    let mut f = setup();
    f.http = http;
    f.get().unwrap();
    assert_eq!(fs::read(&f.part).unwrap(), song(SIZE));
}
