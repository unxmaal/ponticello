use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::client::danger::ServerCertVerifier;
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::sign::CertifiedKey;
use rustls::RootCertStore;

#[derive(Debug, Clone, PartialEq)]
pub struct Pem {
    pub cert: String,
    pub key: String,
}

fn text(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

#[allow(deprecated)]
fn provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub fn make_ca() -> Result<Pem, String> {
    let mut params = CertificateParams::new(Vec::new()).map_err(text)?;
    params
        .distinguished_name
        .push(DnType::CommonName, "ponticello CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let key = KeyPair::generate().map_err(text)?;
    let cert = params.self_signed(&key).map_err(text)?;
    Ok(Pem {
        cert: cert.pem(),
        key: key.serialize_pem(),
    })
}

pub fn make_leaf(ca: &Pem, names: &[String]) -> Result<Pem, String> {
    let ca_key = KeyPair::from_pem(&ca.key).map_err(text)?;
    let issuer = Issuer::from_ca_cert_pem(&ca.cert, ca_key).map_err(text)?;
    let mut params = CertificateParams::new(names.to_vec()).map_err(text)?;
    params
        .distinguished_name
        .push(DnType::CommonName, "ponticello bridge");
    let key = KeyPair::generate().map_err(text)?;
    let cert = params.signed_by(&key, &issuer).map_err(text)?;
    Ok(Pem {
        cert: cert.pem(),
        key: key.serialize_pem(),
    })
}

fn der(pem: &str) -> Result<CertificateDer<'static>, String> {
    CertificateDer::from_pem_slice(pem.as_bytes()).map_err(text)
}

fn key_fits(pair: &Pem) -> Result<(), String> {
    let key = PrivateKeyDer::from_pem_slice(pair.key.as_bytes()).map_err(text)?;
    CertifiedKey::from_der(vec![der(&pair.cert)?], key, &provider()).map_err(text)?;
    Ok(())
}

/// Whether a client that trusts only `ca` would accept `leaf` under every name.
fn serves(leaf: &Pem, ca: &str, names: &[String]) -> Result<(), String> {
    key_fits(leaf)?;
    let mut roots = RootCertStore::empty();
    roots.add(der(ca)?).map_err(text)?;
    let verifier =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::new(provider()))
            .build()
            .map_err(text)?;
    let cert = der(&leaf.cert)?;
    for name in names {
        let name = ServerName::try_from(name.as_str()).map_err(text)?;
        verifier
            .verify_server_cert(&cert, &[], &name, &[], UnixTime::now())
            .map_err(text)?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn write_private(dir: &Path, name: &str, contents: &str) -> Result<(), String> {
    let temp = dir.join(format!(".{name}.tmp"));
    let write = || -> std::io::Result<()> {
        match fs::remove_file(&temp) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, dir.join(name))?;
        File::open(dir)?.sync_all()
    };
    write().map_err(|error| format!("{}: {error}", dir.join(name).display()))
}

/// The CA is what the player was paired with: it is made once and never replaced.
fn ensure_ca(dir: &Path) -> Result<Pem, String> {
    match (read(&dir.join("ca.pem"))?, read(&dir.join("ca.key"))?) {
        (Some(cert), Some(key)) => {
            let ca = Pem { cert, key };
            key_fits(&ca).map_err(|error| format!("ca.pem and ca.key: {error}"))?;
            Ok(ca)
        }
        (None, None) => {
            let ca = make_ca()?;
            write_private(dir, "ca.key", &ca.key)?;
            write_private(dir, "ca.pem", &ca.cert)?;
            Ok(ca)
        }
        _ => Err(format!(
            "{}: only one of ca.pem and ca.key is there",
            dir.display()
        )),
    }
}

pub fn ensure(dir: &Path, names: &[String]) -> Result<(String, Pem), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .and_then(|()| fs::set_permissions(dir, Permissions::from_mode(0o700)))
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    let ca = ensure_ca(dir)?;
    let wanted = names.join("\n");
    // A leaf can always be made again, so one that cannot be read is replaced.
    let kept = (|| {
        let leaf = Pem {
            cert: read(&dir.join("leaf.pem")).ok()??,
            key: read(&dir.join("leaf.key")).ok()??,
        };
        let same = read(&dir.join("leaf.names")).ok()?? == wanted;
        (same && serves(&leaf, &ca.cert, names).is_ok()).then_some(leaf)
    })();
    let leaf = match kept {
        Some(leaf) => leaf,
        None => {
            let leaf = make_leaf(&ca, names)?;
            write_private(dir, "leaf.key", &leaf.key)?;
            write_private(dir, "leaf.pem", &leaf.cert)?;
            write_private(dir, "leaf.names", &wanted)?;
            leaf
        }
    };
    Ok((ca.cert, leaf))
}
