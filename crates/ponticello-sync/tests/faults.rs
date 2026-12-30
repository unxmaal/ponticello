use std::fs;
use std::net::{SocketAddr, TcpListener};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_proto::envelope;
use ponticello_sync::http::{load_pairing, Http};
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_testkit::fault_server::{FaultServer, Reply};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde_json::json;
use tokio::runtime::Runtime;

const KEY: &str = "5ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e70";
const SIZE: usize = 4170;

// Also the safety net: no silent server holds a test longer than this.
fn client(url: &str) -> Http {
    let mut http = Http::plain(url, KEY).unwrap();
    http.set_answer(Duration::from_secs(20));
    http.set_wait(Box::new(|_, _| {}));
    http
}

fn closed_port() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap()
}

fn frame(value: &serde_json::Value) -> Reply {
    let body = serde_json::to_vec(value).unwrap();
    Reply::new(200)
        .header("Content-Type", "application/json")
        .header("Content-Length", &body.len().to_string())
        .body(body)
}

fn error_frame(code: i32) -> Reply {
    frame(&envelope::failed(code, &format!("refused {KEY}")))
}

fn cut_song() -> Reply {
    Reply::new(200)
        .header("Content-Type", "audio/mpeg")
        .header("Content-Length", &SIZE.to_string())
        .body(vec![7; SIZE])
        .cut_after(1000)
}

fn download(http: &Http) -> Result<(), SyncError> {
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
        size: SIZE as u64,
        suffix: "mp3".to_owned(),
    };
    let folder = tempfile::tempdir().unwrap();
    let part = folder.path().join("song.part");
    http.download(&track, &part, &AtomicBool::new(false), &mut |_| {})
}

#[track_caller]
fn unreachable<T: std::fmt::Debug>(got: Result<T, SyncError>) {
    assert!(matches!(got, Err(SyncError::Unreachable(_))), "{got:?}");
}

#[track_caller]
fn source<T: std::fmt::Debug>(got: Result<T, SyncError>) {
    assert!(matches!(got, Err(SyncError::Source(_))), "{got:?}");
}

// A TLS server whose leaf is from `ca`. It answers nothing: a handshake is all it is for.
fn tls(ca: &Pem) -> (String, Runtime) {
    let leaf = make_leaf(ca, &["127.0.0.1".to_owned()]).unwrap();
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let runtime = Runtime::new().unwrap();
    let server = {
        let _inside = runtime.enter();
        let config = RustlsConfig::from_config(Arc::new(config));
        axum_server::from_tcp_rustls(listener, config).unwrap()
    };
    runtime.spawn(server.serve(axum::Router::new().into_make_service()));
    (url, runtime)
}

fn pairing_file(folder: &std::path::Path, url: &str, ca: &str) -> std::path::PathBuf {
    let path = folder.join("pairing.json");
    let pairing = json!({
        "version": 1, "instance": "0123abcd", "urls": [url], "caPem": ca,
        "apiKey": KEY, "playlists": ["pl-x"],
    });
    fs::write(&path, serde_json::to_vec(&pairing).unwrap()).unwrap();
    path
}

fn paired(url: &str, ca: &str) -> Http {
    let folder = tempfile::tempdir().unwrap();
    Http::new(&load_pairing(&pairing_file(folder.path(), url, ca)).unwrap()).unwrap()
}

#[test]
fn nobody_listens_is_unreachable() {
    let http = client(&format!("http://{}", closed_port()));
    unreachable(http.ping());
    unreachable(download(&http));
}

#[test]
fn no_answer_is_unreachable() {
    // Never accepted by the program: the kernel takes the connection and nothing comes back.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut http = client(&format!("http://{}", silent.local_addr().unwrap()));
    http.set_answer(Duration::from_millis(300));
    unreachable(http.ping());
    unreachable(http.playlists());
}

#[test]
fn a_download_that_keeps_breaking_is_unreachable() {
    let server = FaultServer::start().unwrap();
    for _ in 0..4 {
        server.push(cut_song());
    }
    unreachable(download(&client(&server.url())));
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn a_wrong_key_is_refused_key() {
    let server = FaultServer::start().unwrap();
    let http = client(&server.url());
    for code in [40, 44] {
        server.push(error_frame(code));
        assert_eq!(http.ping(), Err(SyncError::RefusedKey), "{code}");
        server.push(error_frame(code));
        assert_eq!(download(&http), Err(SyncError::RefusedKey), "{code}");
    }
    // a refused key is not asked about again
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn a_strange_certificate_is_source() {
    let ca = make_ca().unwrap();
    let (url, _server) = tls(&make_ca().unwrap());
    let http = paired(&url, &ca.cert);
    source(http.ping());
    source(download(&http));
    // the same client with nobody there is the other kind
    unreachable(paired(&format!("https://{}", closed_port()), &ca.cert).ping());
}

#[test]
fn an_error_frame_is_source() {
    let server = FaultServer::start().unwrap();
    let http = client(&server.url());
    for code in [0, 70] {
        server.push(error_frame(code));
        source(http.ping());
        server.push(error_frame(code));
        source(download(&http));
    }
}

#[test]
fn the_key_is_in_none_of_them() {
    let server = FaultServer::start().unwrap();
    let http = client(&server.url());
    let mut got = Vec::new();
    for code in [0, 40, 44] {
        server.push(error_frame(code));
        got.push(http.ping());
        server.push(error_frame(code));
        got.push(download(&http));
    }
    // a header that no client can read, holding the key
    server.push(Reply::new(200).header("Content-Length", KEY));
    got.push(http.ping());
    server.push(Reply::new(200).header("Content-Length", "9").cut_after(0));
    got.push(http.ping());
    got.push(client(&format!("http://{}", closed_port())).ping());
    for result in got {
        let error = result.unwrap_err();
        assert!(!format!("{error:?}").contains(KEY), "{error:?}");
    }
}

#[test]
fn exit_codes_stay() {
    let folder = tempfile::tempdir().unwrap();
    let url = format!("https://{}", closed_port());
    let pairing = pairing_file(folder.path(), &url, &make_ca().unwrap().cert);
    let output = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
        .arg("--pairing")
        .arg(pairing)
        .arg("--root")
        .arg(folder.path())
        .arg("--state")
        .arg(folder.path().join("state.db"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{text}");
}
