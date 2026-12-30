use std::fs;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::routing::post;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{make_ca, make_leaf, Pem};
use ponticello_bridge::pairing::Pairing as Bridges;
use ponticello_proto::envelope;
use ponticello_sync::http::{load_pairing, Http, Pairing};
use ponticello_sync::model::SyncError;
use ponticello_sync::provider::Provider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use tokio::runtime::Runtime;

const KEY: &str = "5ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e70";

// A CA valid until 4096 and its leaf for 127.0.0.1 that ran out in 2001, made with openssl. Test keys only.
const OLD_CA: &str = "\
-----BEGIN CERTIFICATE-----\n\
MIIBgDCCASagAwIBAgIUbp927k91XdyEkCRNyJC+/L2OmRUwCgYIKoZIzj0EAwIw\n\
HTEbMBkGA1UEAwwScG9udGljZWxsbyB0ZXN0IENBMCAXDTc1MDEwMTAwMDAwMFoY\n\
DzQwOTYwMTAxMDAwMDAwWjAdMRswGQYDVQQDDBJwb250aWNlbGxvIHRlc3QgQ0Ew\n\
WTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAARWQ4RQu7wehnCaKW5OW6wPZ+EK0vYh\n\
X5SrPm1hhlZzVQZKHCp4sCQmW0npo4WuDYglGgLUFgKWFGXvph8GvOVdo0IwQDAd\n\
BgNVHQ4EFgQUoqkC64e+V4VV4uYdbagAhFzcNLQwDwYDVR0TAQH/BAUwAwEB/zAO\n\
BgNVHQ8BAf8EBAMCAgQwCgYIKoZIzj0EAwIDSAAwRQIhAOIfIZs44GcrQ6nyXDNz\n\
9rgbBIKTiPL2zFGZm9HEcDbDAiApKjxCpSaEsYlJrcchnXbFQn4qauasGL/Okqqg\n\
iDhhjA==\n\
-----END CERTIFICATE-----\n\
";
const OLD_LEAF: &str = "\
-----BEGIN CERTIFICATE-----\n\
MIIBXzCCAQWgAwIBAgIUG5WvcnCu8YCjGS/fVvaeKJ5RuXUwCgYIKoZIzj0EAwIw\n\
HTEbMBkGA1UEAwwScG9udGljZWxsbyB0ZXN0IENBMB4XDTAwMDEwMTAwMDAwMFoX\n\
DTAxMDEwMTAwMDAwMFowIjEgMB4GA1UEAwwXcG9udGljZWxsbyBleHBpcmVkIGxl\n\
YWYwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQsrF4wwqn2OVhOIWzcSjtwYyqn\n\
eondVRzJR1uWr0WXdLLb9nNyhHx8UNAbVND/kYRz6gwKFaDPtThYSW2K9XsJox4w\n\
HDAPBgNVHREECDAGhwR/AAABMAkGA1UdEwQCMAAwCgYIKoZIzj0EAwIDSAAwRQIh\n\
AMKj50iVto3Vz6C4eVhoHN4i5GEkaPa3aZ10s5m3X50wAiBoVpOzL4aAfA+7I2Ee\n\
/B/wR7pG0MzPwZ8vGGC7CTMG9g==\n\
-----END CERTIFICATE-----\n\
";
const OLD_KEY: &str = "\
-----BEGIN PRIVATE KEY-----\n\
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgjaUXAFEQ9bRnazqG\n\
JzO+ZaYImdB2IgrGMXrW9Vd8AdqhRANCAAQsrF4wwqn2OVhOIWzcSjtwYyqneond\n\
VRzJR1uWr0WXdLLb9nNyhHx8UNAbVND/kYRz6gwKFaDPtThYSW2K9XsJ\n\
-----END PRIVATE KEY-----\n\
";

struct Server {
    url: String,
    hits: Arc<AtomicUsize>,
    _runtime: Runtime,
}

impl Server {
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

// The server gets its own provider, so no process default hides a client without one.
fn serve_on(listener: TcpListener, leaf: &Pem) -> Server {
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
    let hits = Arc::new(AtomicUsize::new(0));
    let theirs = hits.clone();
    let ping = move || {
        theirs.fetch_add(1, Ordering::SeqCst);
        async { envelope::ok(None, serde_json::Value::Null).to_string() }
    };
    let router = axum::Router::new().route("/rest/ping", post(ping));
    let url = format!("https://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let runtime = Runtime::new().unwrap();
    let server = {
        let _inside = runtime.enter();
        let config = RustlsConfig::from_config(Arc::new(config));
        axum_server::from_tcp_rustls(listener, config).unwrap()
    };
    runtime.spawn(server.serve(router.into_make_service()));
    Server {
        url,
        hits,
        _runtime: runtime,
    }
}

fn serve(leaf: &Pem) -> Server {
    serve_on(TcpListener::bind("127.0.0.1:0").unwrap(), leaf)
}

fn closed_port() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap()
}

fn leaf(ca: &Pem, name: &str) -> Pem {
    make_leaf(ca, &[name.to_owned()]).unwrap()
}

// The file the bridge writes.
fn file(version: u32, urls: &[&str], ca: &str) -> Vec<u8> {
    serde_json::to_vec(&Bridges {
        version,
        instance: "0123abcd".to_owned(),
        urls: urls.iter().map(|url| url.to_string()).collect(),
        ca_pem: ca.to_owned(),
        api_key: KEY.to_owned(),
        playlists: vec!["pl-x".to_owned()],
    })
    .unwrap()
}

fn load(bytes: &[u8]) -> Result<Pairing, SyncError> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("pairing.json");
    fs::write(&path, bytes).unwrap();
    load_pairing(&path)
}

fn paired(urls: &[&str], ca: &str) -> Http {
    Http::new(&load(&file(1, urls, ca)).unwrap()).unwrap()
}

#[track_caller]
fn refused(http: &Http, reason: &str) {
    match http.ping() {
        Err(SyncError::Source(message)) => assert!(message.contains(reason), "{message}"),
        other => panic!("not a Source error: {other:?}"),
    }
}

#[test]
fn a_paired_client_connects() {
    let ca = make_ca().unwrap();
    let server = serve(&leaf(&ca, "127.0.0.1"));
    paired(&[&server.url], &ca.cert).ping().unwrap();
    assert_eq!(server.hits(), 1);
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}

// Every CA from make_ca has one name, so another one's leaf shows as a bad signature.
#[test]
fn another_ca_is_refused() {
    let ca = make_ca().unwrap();
    let server = serve(&leaf(&make_ca().unwrap(), "127.0.0.1"));
    refused(&paired(&[&server.url], &ca.cert), "BadSignature");
    assert_eq!(server.hits(), 0);
}

#[test]
fn the_second_address_is_tried() {
    let ca = make_ca().unwrap();
    let pem = leaf(&ca, "127.0.0.1");
    let first = closed_port();
    let good = serve(&pem);
    let http = paired(&[&format!("https://{first}"), &good.url], &ca.cert);
    http.ping().unwrap();
    let back = serve_on(TcpListener::bind(first).unwrap(), &pem);
    http.ping().unwrap();
    assert_eq!((good.hits(), back.hits()), (2, 0));
    // And when the good one goes away, the search comes round to the first again.
    drop(good);
    http.ping().unwrap();
    assert_eq!(back.hits(), 1);
}

#[test]
fn a_wrong_certificate_stops_the_search() {
    let ca = make_ca().unwrap();
    let good = serve(&leaf(&ca, "127.0.0.1"));
    let wrong = [
        (leaf(&make_ca().unwrap(), "127.0.0.1"), "BadSignature"),
        (leaf(&ca, "other.invalid"), "not valid for name"),
    ];
    for (pem, reason) in &wrong {
        let bad = serve(pem);
        refused(&paired(&[&bad.url, &good.url], &ca.cert), reason);
        assert_eq!((bad.hits(), good.hits()), (0, 0), "{reason}");
    }
    let old = serve(&Pem {
        cert: OLD_LEAF.to_owned(),
        key: OLD_KEY.to_owned(),
    });
    refused(&paired(&[&old.url], OLD_CA), "expired");
    assert_eq!(old.hits(), 0);
}

#[test]
fn plain_http_is_refused() {
    let ca = make_ca().unwrap().cert;
    let plain = "http://127.0.0.1:1";
    for urls in [vec![plain], vec!["https://127.0.0.1:1", plain]] {
        let pairing = load(&file(1, &urls, &ca)).unwrap();
        assert!(Http::new(&pairing).is_err(), "{urls:?}");
    }
}

#[test]
fn version_2_is_refused() {
    let ca = make_ca().unwrap().cert;
    assert!(load(&file(2, &["https://127.0.0.1:1"], &ca)).is_err());
}

#[test]
fn a_cut_file_is_refused() {
    let ca = make_ca().unwrap().cert;
    let whole = file(1, &["https://127.0.0.1:1"], &ca);
    assert!(load(&whole).is_ok());
    assert!(load(&whole[..whole.len() / 2]).is_err());
}

#[test]
fn no_urls_is_refused() {
    let ca = make_ca().unwrap().cert;
    assert!(load(&file(1, &[], &ca)).is_err());
    let mut pairing = load(&file(1, &["https://127.0.0.1:1"], &ca)).unwrap();
    pairing.urls.clear();
    assert!(Http::new(&pairing).is_err());
}
