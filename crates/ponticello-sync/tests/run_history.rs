use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ponticello_proto::listen::{End, Listen, Receipt};
use ponticello_proto::wire::{Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::history::History;
use ponticello_sync::model::{Event, Policy, Sink, SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_sync::run::{run, Job, Report};
use ponticello_testkit::fake_provider::FakeProvider;
use tempfile::TempDir;

const LIST: &str = "pl-1";

fn bytes(name: &str) -> Vec<u8> {
    format!("the song called {name};").into_bytes()
}

fn song(name: &str) -> Song {
    Song {
        id: format!("tr-{name}"),
        is_dir: false,
        title: name.to_owned(),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        display_album_artist: String::new(),
        track: 1,
        disc_number: 1,
        duration: 61,
        size: bytes(name).len() as u64,
        suffix: "mp3".to_owned(),
        content_type: "audio/mpeg".to_owned(),
        ponticello_rev: Some("1".to_owned()),
    }
}

fn source(generation: &str, names: &[&str]) -> FakeProvider {
    let content = vec![Playlist {
        info: PlaylistInfo {
            id: LIST.to_owned(),
            name: "Road".to_owned(),
            song_count: names.len() as u32,
            duration: 0,
            created: "2026-12-26T21:05:56Z".to_owned(),
            changed: "2026-12-26T21:05:56Z".to_owned(),
        },
        entry: names.iter().map(|name| song(name)).collect(),
        ponticello: Some(SnapshotInfo {
            generation: generation.to_owned(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 3,
        }),
    }];
    let files = names
        .iter()
        .map(|name| (format!("tr-{name}"), bytes(name)))
        .collect();
    FakeProvider::new(content, files)
}

fn listen(n: u32) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: "tr-a".to_owned(),
        started: 1_798_000_000 + i64::from(n),
        ended: 1_798_000_060 + i64::from(n),
        duration_ms: 61_000,
        left_at_ms: 61_000,
        end: End::Finished,
    }
}

fn listens(numbers: std::ops::RangeInclusive<u32>) -> Vec<Listen> {
    numbers.map(listen).collect()
}

struct Quiet;

impl Sink for Quiet {
    fn event(&self, _event: Event) {}
}

struct Card {
    dir: TempDir,
}

impl Card {
    fn new() -> Card {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("card")).unwrap();
        Card { dir }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("card")
    }

    fn history_file(&self) -> PathBuf {
        self.dir.path().join("history.db")
    }

    fn history(&self) -> History {
        History::open(&self.history_file()).unwrap()
    }

    fn add(&self, listens: &[Listen]) {
        let mut history = self.history();
        for listen in listens {
            history.add(listen).unwrap();
        }
    }

    fn run(&self, provider: &dyn Provider, history: Option<&Path>) -> Result<Report, SyncError> {
        let root = self.root();
        let state_file = self.dir.path().join("state.db");
        let playlists = [LIST.to_owned()];
        let job = Job {
            root: &root,
            state_file: &state_file,
            instance: "0123abcd",
            playlists: &playlists,
            policy: Policy {
                free_bytes: 1_000_000,
                reserve_bytes: 0,
                budget_bytes: None,
                removals_confirmed: true,
            },
            history,
        };
        run(&job, provider, &AtomicBool::new(false), &Quiet)
    }

    fn sync(&self, provider: &dyn Provider) -> Result<Report, SyncError> {
        self.run(provider, Some(&self.history_file()))
    }
}

fn tree(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.insert(path.clone(), Vec::new());
            found.extend(tree(&path));
        } else {
            found.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    found
}

fn sends(provider: &FakeProvider) -> Vec<String> {
    let log = provider.log();
    log.into_iter()
        .filter(|call| call.starts_with("listens"))
        .collect()
}

/// Answers for the first listen of a call only.
struct Forgetful {
    inner: FakeProvider,
    calls: Cell<usize>,
}

impl Provider for Forgetful {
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

    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError> {
        self.calls.set(self.calls.get() + 1);
        assert!(self.calls.get() < 5, "the sync asks for ever");
        Ok(Receipt {
            stored: listens.iter().take(1).map(|l| l.id.clone()).collect(),
            refused: Vec::new(),
        })
    }
}

#[test]
fn listens_go_before_the_playlists() {
    let card = Card::new();
    // No trusted clock: it waits, and the others still go.
    card.history()
        .add_undated(&listen(9), "boot", 1_000, 2_000)
        .unwrap();
    card.add(&listens(1..=2));
    let provider = source("1", &["a"]);

    let report = card.sync(&provider).unwrap();

    assert_eq!(provider.log()[..3], ["ping", "listens 2", "playlists"]);
    assert_eq!(provider.listens(), listens(1..=2));
    assert_eq!(report.listens_sent, 2);
    assert_eq!(card.history().undated().unwrap(), 1);
}

#[test]
fn sixty_go_in_three_calls() {
    let card = Card::new();
    card.add(&listens(1..=60));
    let provider = source("1", &["a"]);

    let report = card.sync(&provider).unwrap();

    assert_eq!(sends(&provider), ["listens 25", "listens 25", "listens 10"]);
    assert_eq!(report.listens_sent, 60);
    assert_eq!(provider.listens(), listens(1..=60));
    assert_eq!(card.history().unsent(100).unwrap(), vec![]);
}

#[test]
fn sent_ones_are_not_sent_again() {
    let card = Card::new();
    card.add(&listens(1..=2));
    let provider = source("1", &["a"]);

    card.sync(&provider).unwrap();
    assert_eq!(sends(&provider), ["listens 2"]);
    let second = card.sync(&provider).unwrap();

    assert_eq!(sends(&provider), ["listens 2"]);
    assert_eq!(second.listens_sent, 0);
    assert_eq!(card.history().all().unwrap(), listens(1..=2));
}

fn has(card: &Card, name: &str) -> bool {
    tree(&card.root()).values().any(|held| *held == bytes(name))
}

#[test]
fn a_failure_does_not_stop_the_sync() {
    let card = Card::new();
    card.run(&source("1", &["a"]), None).unwrap();
    card.add(&listens(1..=2));
    let provider = source("2", &["b"]);
    provider.fail_listens(1);

    let result = card.sync(&provider);

    let report = Report {
        added: 1,
        removed: 1,
        playlists: 1,
        kept: Vec::new(),
        deferred: Vec::new(),
        stale: false,
        listens_sent: 0,
        listens_refused: 0,
        listens_unapplied: 3,
        listens_failed: true,
    };
    assert_eq!(result, Ok(report.clone()));
    assert!(has(&card, "b") && !has(&card, "a"));
    assert_eq!(card.history().unsent(10).unwrap(), listens(1..=2));

    // A receipt that leaves a listen out: only the one it names is sent.
    let forgetful = Forgetful {
        inner: source("3", &["c"]),
        calls: Cell::new(0),
    };

    let result = card.sync(&forgetful);

    let report = Report {
        listens_sent: 1,
        ..report
    };
    assert_eq!(result, Ok(report));
    assert_eq!(forgetful.calls.get(), 1);
    assert!(has(&card, "c"));
    assert_eq!(card.history().unsent(10).unwrap(), listens(2..=2));
}

#[test]
fn the_next_sync_sends_them() {
    let card = Card::new();
    card.add(&listens(1..=2));
    let provider = source("1", &["a"]);
    provider.fail_listens(1);

    let first = card.sync(&provider);
    assert!(
        matches!(&first, Ok(report) if report.listens_failed && report.listens_sent == 0),
        "{first:?}"
    );

    let second = card.sync(&provider).unwrap();
    assert_eq!((second.listens_sent, second.listens_failed), (2, false));
    card.sync(&provider).unwrap();

    assert_eq!(sends(&provider), ["listens 2", "listens 2"]);
    assert_eq!(provider.listens(), listens(1..=2));
    assert_eq!(card.history().unsent(10).unwrap(), vec![]);
}

#[test]
fn a_broken_history_does_not_stop_the_sync() {
    let card = Card::new();
    fs::write(card.history_file(), b"not a database").unwrap();
    let provider = source("1", &["a"]);

    let result = card.sync(&provider);

    assert!(
        matches!(&result, Ok(report) if report.listens_failed && report.added == 1),
        "{result:?}"
    );
    assert!(has(&card, "a"));
    assert_eq!(sends(&provider), Vec::<String>::new());
    assert_eq!(fs::read(card.history_file()).unwrap(), b"not a database");
}

#[test]
fn refused_ones_do_not_block() {
    let card = Card::new();
    card.add(&listens(1..=30));
    let provider = source("1", &["a"]);
    provider.refuse_listen(&listen(1).id);
    provider.refuse_listen(&listen(2).id);

    let first = card.sync(&provider).unwrap();
    assert_eq!(sends(&provider), ["listens 25", "listens 5"]);
    assert_eq!(provider.listens(), listens(3..=30));
    assert_eq!(
        (
            first.listens_sent,
            first.listens_refused,
            first.listens_failed
        ),
        (28, 2, false)
    );

    let second = card.sync(&provider).unwrap();
    assert_eq!(sends(&provider), ["listens 25", "listens 5"]);
    assert_eq!((second.listens_sent, second.listens_refused), (0, 0));
    assert_eq!(card.history().all().unwrap(), listens(1..=30));
}

#[test]
fn no_history_sends_none() {
    let card = Card::new();
    card.add(&listens(1..=2));
    let provider = source("1", &["a"]);

    let report = card.run(&provider, None).unwrap();

    assert_eq!(sends(&provider), Vec::<String>::new());
    assert_eq!(report.listens_sent, 0);
    assert_eq!(card.history().unsent(10).unwrap(), listens(1..=2));
}

#[test]
fn unapplied_is_reported() {
    let card = Card::new();

    let with = card.sync(&source("1", &["a"])).unwrap();
    let without = card.run(&source("1", &["a"]), None).unwrap();

    assert_eq!(with.listens_unapplied, 3);
    assert_eq!(without.listens_unapplied, 3);
}
