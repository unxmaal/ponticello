//! `probe CA.pem URL`: one SQLite database and one HTTPS request, to prove the libraries on the player.

use std::error::Error;
use std::io::Read;
use std::sync::Arc;
use std::time::Instant;

use ureq::tls::{Certificate, RootCerts, TlsConfig};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(ca_file), Some(url), None) = (args.next(), args.next(), args.next()) else {
        return Err("usage: probe CA.pem URL".into());
    };

    let db = rusqlite::Connection::open_in_memory()?;
    let version: String = db.query_row("select sqlite_version()", [], |row| row.get(0))?;
    println!("sqlite {version}");

    let pem = std::fs::read(ca_file)?;
    let ca = Certificate::from_pem(&pem)?;
    // rustls deprecates ring for lacking post-quantum key exchange; the runbook picks ring.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::new_with_certs(&[ca]))
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().tls_config(tls).build());

    let start = Instant::now();
    let response = agent.get(&url).call()?;
    let status = response.status();
    let mut body = response.into_body().into_reader();
    let mut chunk = [0u8; 16 * 1024];
    let mut size = 0u64;
    loop {
        let read = body.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        size += read as u64;
    }
    println!(
        "https {status}, {size} bytes in {} ms",
        start.elapsed().as_millis()
    );
    Ok(())
}
