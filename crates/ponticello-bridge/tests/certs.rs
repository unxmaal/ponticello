use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::{Arc, Once};
use std::time::Duration;

use axum::routing::get;
use axum_server::tls_rustls::RustlsConfig;
use ponticello_bridge::certs::{ensure, make_ca, make_leaf, Pem};
use tokio::runtime::Runtime;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn install_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        provider.install_default().unwrap();
    });
}

/// Serves `leaf` on 127.0.0.1 and asks it with an agent that trusts only `ca`.
fn ask(leaf: &Pem, ca: &str) -> Result<String, ureq::Error> {
    install_provider();
    let runtime = Runtime::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!(
        "https://127.0.0.1:{}/",
        listener.local_addr().unwrap().port()
    );
    let config = runtime
        .block_on(RustlsConfig::from_pem(
            leaf.cert.clone().into_bytes(),
            leaf.key.clone().into_bytes(),
        ))
        .unwrap();
    let router = axum::Router::new().route("/", get(|| async { "hello" }));
    let server = {
        let _inside = runtime.enter();
        axum_server::from_tcp_rustls(listener, config).unwrap()
    };
    runtime.spawn(server.serve(router.into_make_service()));
    let root = Certificate::from_pem(ca.as_bytes()).unwrap();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(vec![root])))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    agent.get(&url).call()?.body_mut().read_to_string()
}

fn snapshot(dir: &Path) -> BTreeMap<String, (u64, Vec<u8>)> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let inode = entry.metadata().unwrap().ino();
            (name, (inode, fs::read(entry.path()).unwrap()))
        })
        .collect()
}

#[test]
fn a_paired_client_connects() {
    let ca = make_ca().unwrap();
    let leaf = make_leaf(&ca, &names(&["127.0.0.1"])).unwrap();
    assert_eq!(ask(&leaf, &ca.cert).unwrap(), "hello");
}

#[test]
fn another_ca_is_refused() {
    let ca = make_ca().unwrap();
    let other = make_ca().unwrap();
    let leaf = make_leaf(&ca, &names(&["127.0.0.1"])).unwrap();
    let error = format!("{:?}", ask(&leaf, &other.cert).unwrap_err());
    assert!(error.contains("InvalidCertificate"), "{error}");
}

#[test]
fn a_name_not_in_the_leaf_is_refused() {
    let ca = make_ca().unwrap();
    let leaf = make_leaf(&ca, &names(&["mac.local"])).unwrap();
    let error = format!("{:?}", ask(&leaf, &ca.cert).unwrap_err());
    assert!(error.contains("NotValidForName"), "{error}");
}

#[test]
fn ensure_keeps_the_ca() {
    let dir = tempfile::tempdir().unwrap();
    let (ca, leaf) = ensure(dir.path(), &names(&["mac.local"])).unwrap();
    let (ca_again, leaf_again) = ensure(dir.path(), &names(&["127.0.0.1"])).unwrap();
    assert_eq!(ca_again, ca);
    assert_ne!(leaf_again.cert, leaf.cert);
    assert_eq!(ask(&leaf_again, &ca).unwrap(), "hello");
}

#[test]
fn ensure_keeps_a_good_leaf() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = names(&["mac.local", "127.0.0.1"]);
    let first = ensure(dir.path(), &wanted).unwrap();
    let before = snapshot(dir.path());
    let second = ensure(dir.path(), &wanted).unwrap();
    assert_eq!(second, first);
    assert_eq!(snapshot(dir.path()), before);
}

#[test]
fn what_it_writes_is_private() {
    let dir = tempfile::tempdir().unwrap();
    ensure(dir.path(), &names(&["mac.local"])).unwrap();
    let written: Vec<String> = snapshot(dir.path()).into_keys().collect();
    assert_eq!(
        written,
        ["ca.key", "ca.pem", "leaf.key", "leaf.names", "leaf.pem"]
    );
    for name in written {
        let mode = fs::metadata(dir.path().join(&name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}

#[test]
fn a_broken_ca_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    ensure(dir.path(), &names(&["mac.local"])).unwrap();
    fs::write(dir.path().join("ca.pem"), "rubbish").unwrap();
    let before = snapshot(dir.path());
    assert!(ensure(dir.path(), &names(&["mac.local"])).is_err());
    assert_eq!(fs::read(dir.path().join("ca.pem")).unwrap(), b"rubbish");
    assert_eq!(snapshot(dir.path()), before);
}
