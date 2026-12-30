use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use ponticello_bridge::certs::make_ca;
use ponticello_bridge::pairing::{new_key, urls, Pairing};
use ponticello_proto::listen::{End, Listen, Receipt};
use ponticello_proto::wire::{Playlist, PlaylistInfo};
use ponticello_sync::history::History;
use ponticello_sync::model::{Event, Policy, Sink, SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::tempdir;

/// A source that answers, until it is given the listens.
struct Ends {
    inner: FakeProvider,
    with: SyncError,
}

impl Provider for Ends {
    fn ping(&self) -> Result<(), SyncError> {
        self.inner.ping()
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        self.inner.playlists()
    }

    fn playlist(&self, id: &str) -> Result<Playlist, SyncError> {
        self.inner.playlist(id)
    }

    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        self.inner.download(track, part, cancel, progress)
    }

    fn send_listens(&self, _listens: &[Listen]) -> Result<Receipt, SyncError> {
        Err(self.with.clone())
    }
}

struct Quiet;

impl Sink for Quiet {
    fn event(&self, _event: Event) {}
}

// One sync with one listen waiting: its end, and what the source was asked.
fn ends(with: SyncError) -> (Result<Report, SyncError>, Vec<String>) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("card");
    fs::create_dir(&root).unwrap();
    let history = dir.path().join("history.db");
    let listen = Listen {
        id: "0123456789abcdef0123456789abcdef".to_owned(),
        track: "tr-a".to_owned(),
        started: 1,
        ended: 2,
        duration_ms: 1,
        left_at_ms: 1,
        end: End::Finished,
    };
    History::open(&history).unwrap().add(&listen).unwrap();
    let provider = Ends {
        inner: FakeProvider::new(Vec::new(), BTreeMap::new()),
        with,
    };
    let job = Job {
        root: &root,
        state_file: &dir.path().join("state.db"),
        instance: "0123abcd",
        playlists: &[],
        policy: Policy {
            free_bytes: 1_000_000,
            reserve_bytes: 0,
            budget_bytes: None,
            removals_confirmed: false,
        },
        history: Some(&history),
    };
    let result = run(&job, &provider, &AtomicBool::new(false), &Quiet);
    let unsent = History::open(&history).unwrap().unsent(10).unwrap();
    assert_eq!(unsent, [listen]);
    (result, provider.inner.log())
}

#[test]
fn no_mac_is_still_unreachable() {
    let gone = SyncError::Unreachable("gone".to_owned());
    assert_eq!(ends(gone.clone()), (Err(gone), vec!["ping".to_owned()]));

    // Also when the listens cannot even be taken in.
    let home = tempdir().unwrap();
    let card = tempdir().unwrap();
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let pairing = Pairing {
        version: 1,
        instance: "0123abcd".to_owned(),
        urls: urls(&["127.0.0.1".to_owned()], port),
        ca_pem: make_ca().unwrap().cert,
        api_key: new_key().unwrap(),
        playlists: Vec::new(),
    };
    let at = |name: &str| home.path().join(name);
    fs::write(at("pairing.json"), serde_json::to_vec(&pairing).unwrap()).unwrap();
    fs::write(at("history.db"), b"not a database").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ponticello-pull"))
        .arg("--pairing")
        .arg(at("pairing.json"))
        .arg("--root")
        .arg(card.path())
        .arg("--state")
        .arg(at("state.db"))
        .arg("--history")
        .arg(at("history.db"))
        .arg("--listens")
        .arg(at("listens.jsonl"))
        .args(["--boot", "a", "--boot-ms", "1"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{err}");
}

#[test]
fn a_refused_key_is_still_refused() {
    for end in [SyncError::RefusedKey, SyncError::Cancelled] {
        assert_eq!(ends(end.clone()), (Err(end), vec!["ping".to_owned()]));
    }
}
