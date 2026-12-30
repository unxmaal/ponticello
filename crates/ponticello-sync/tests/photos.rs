use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::photos::{Album, Photo, Photos};
use ponticello_proto::wire::{Playlist, PlaylistInfo};
use ponticello_sync::model::{Event, Refusal, Sink, SyncError, TrackInfo};
use ponticello_sync::photos::{sync_photos, PhotoReport};
use ponticello_sync::provider::Provider;
use tempfile::TempDir;

const A: &str = "Y2/2008-06-14 153012 IMG_0412 ~1a2b3c4d.jpg";
const B: &str = "Y2/undated cat ~2b3c4d5e.jpg";
const C: &str = "Trip/2010-01-02 030405 sea ~3c4d5e6f.jpg";
const A_BYTES: &[u8] = b"first picture";
const B_BYTES: &[u8] = b"the second picture";
const C_BYTES: &[u8] = b"third";

#[derive(Default)]
struct Fake {
    // one reply for each request; the last one is repeated
    replies: RefCell<Vec<Photos>>,
    asked: RefCell<usize>,
    fetched: RefCell<Vec<String>>,
    cut: Option<&'static str>,
}

fn bytes_of(id: &str) -> &'static [u8] {
    match &id[id.len() - 16..][..2] {
        "1a" => A_BYTES,
        "2b" => B_BYTES,
        _ => C_BYTES,
    }
}

impl Provider for Fake {
    fn ping(&self) -> Result<(), SyncError> {
        unreachable!()
    }
    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        unreachable!()
    }
    fn playlist(&self, _id: &str) -> Result<Playlist, SyncError> {
        unreachable!()
    }
    fn send_listens(&self, _listens: &[Listen]) -> Result<Receipt, SyncError> {
        unreachable!()
    }
    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        self.fetched.borrow_mut().push(track.id.clone());
        let bytes = bytes_of(&track.id);
        assert_eq!(track.size, bytes.len() as u64);
        // appends, so that a part left from before spoils the picture
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(part)
            .unwrap();
        if self.cut == Some(track.id.as_str()) {
            file.write_all(&bytes[..3]).unwrap();
            return Err(SyncError::Unreachable("cut".to_owned()));
        }
        file.write_all(bytes).unwrap();
        Ok(())
    }
    fn photos(&self) -> Result<Photos, SyncError> {
        *self.asked.borrow_mut() += 1;
        let mut replies = self.replies.borrow_mut();
        if replies.len() > 1 {
            return Ok(replies.remove(0));
        }
        Ok(replies[0].clone())
    }
}

struct OldMac;

impl Provider for OldMac {
    fn ping(&self) -> Result<(), SyncError> {
        unreachable!()
    }
    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        unreachable!()
    }
    fn playlist(&self, _id: &str) -> Result<Playlist, SyncError> {
        unreachable!()
    }
    fn send_listens(&self, _listens: &[Listen]) -> Result<Receipt, SyncError> {
        unreachable!()
    }
    fn download(
        &self,
        _track: &TrackInfo,
        _part: &Path,
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        unreachable!()
    }
}

#[derive(Default)]
struct Events {
    seen: RefCell<Vec<Event>>,
    stop: AtomicBool,
    stop_at_first: bool,
}

impl Sink for Events {
    fn event(&self, event: Event) {
        self.seen.borrow_mut().push(event);
        if self.stop_at_first {
            self.stop.store(true, Ordering::SeqCst);
        }
    }
}

fn photo(hex: &str, name: &str, taken: &str, bytes: &[u8]) -> Photo {
    Photo {
        id: format!("ph-0123abcd-{hex}00000000"),
        name: name.to_owned(),
        taken: taken.to_owned(),
        size: bytes.len() as u64,
        rev: "r1".to_owned(),
    }
}

fn a() -> Photo {
    photo("1a2b3c4d", "IMG_0412.HEIC", "2008-06-14 153012", A_BYTES)
}

fn b() -> Photo {
    photo("2b3c4d5e", "cat.png", "", B_BYTES)
}

fn c() -> Photo {
    photo("3c4d5e6f", "sea.jpg", "2010-01-02 030405", C_BYTES)
}

fn album(name: &str, photos: Vec<Photo>) -> Album {
    Album {
        id: name.to_owned(),
        name: name.to_owned(),
        photos,
    }
}

fn reply(albums: Vec<Album>, pending: u32) -> Photos {
    Photos {
        albums,
        pending,
        failed: Vec::new(),
    }
}

fn with_failed(albums: Vec<Album>, failed: &[&str]) -> Photos {
    Photos {
        failed: failed.iter().map(|id| (*id).to_owned()).collect(),
        ..reply(albums, 0)
    }
}

fn all() -> Photos {
    reply(
        vec![album("Y2", vec![a(), b()]), album("Trip", vec![c()])],
        0,
    )
}

fn only_a() -> Photos {
    reply(vec![album("Y2", vec![a()])], 0)
}

fn fake(replies: Vec<Photos>) -> Fake {
    Fake {
        replies: RefCell::new(replies),
        ..Fake::default()
    }
}

struct Card {
    dir: TempDir,
    folder: PathBuf,
}

impl Card {
    fn new() -> Card {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Photos/Mac");
        fs::create_dir_all(&folder).unwrap();
        Card { dir, folder }
    }

    fn sync_with(
        &self,
        provider: &dyn Provider,
        free: u64,
        events: &Events,
    ) -> Result<PhotoReport, SyncError> {
        sync_photos(&self.folder, provider, &|| free, 100, &events.stop, events)
    }

    fn sync(&self, provider: &dyn Provider) -> Result<PhotoReport, SyncError> {
        self.sync_with(provider, 1_000_000, &Events::default())
    }

    fn give(&self, photos: Photos) -> PhotoReport {
        self.sync(&fake(vec![photos])).unwrap()
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.folder.join(rel)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::create_dir_all(self.path(rel).parent().unwrap()).unwrap();
        fs::write(self.path(rel), bytes).unwrap();
    }

    // every file and folder under the managed folder
    fn listing(&self) -> Vec<String> {
        fn walk(base: &Path, at: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(at).unwrap() {
                let entry = entry.unwrap();
                let rel = entry.path().strip_prefix(base).unwrap().to_owned();
                found.push(rel.to_str().unwrap().to_owned());
                if entry.file_type().unwrap().is_dir() {
                    walk(base, &entry.path(), found);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.folder, &self.folder, &mut found);
        found.sort();
        found
    }
}

fn report(added: usize, removed: usize, failed: usize) -> PhotoReport {
    PhotoReport {
        added,
        removed,
        failed,
    }
}

#[test]
fn pictures_arrive() {
    let card = Card::new();
    assert_eq!(card.give(all()), report(3, 0, 0));
    assert_eq!(card.listing(), ["Trip", C, "Y2", A, B]);
    assert_eq!(fs::read(card.path(A)).unwrap(), A_BYTES);
    assert_eq!(fs::read(card.path(B)).unwrap(), B_BYTES);
    assert_eq!(fs::read(card.path(C)).unwrap(), C_BYTES);
}

#[test]
fn the_second_time_nothing_happens() {
    let card = Card::new();
    card.give(all());
    let again = fake(vec![all()]);
    assert_eq!(card.sync(&again).unwrap(), report(0, 0, 0));
    assert!(again.fetched.borrow().is_empty());
    assert_eq!(card.listing(), ["Trip", C, "Y2", A, B]);
}

#[test]
fn a_picture_that_left_is_removed() {
    let card = Card::new();
    card.give(all());
    let less = reply(vec![album("Y2", vec![a()]), album("Trip", vec![c()])], 0);
    assert_eq!(card.give(less), report(0, 1, 0));
    assert_eq!(card.listing(), ["Trip", C, "Y2", A]);
}

#[test]
fn its_empty_album_goes_too() {
    let card = Card::new();
    card.give(all());
    assert_eq!(card.give(only_a()), report(0, 2, 0));
    assert_eq!(card.listing(), ["Y2", A]);
    assert!(card.folder.is_dir());
}

#[test]
fn pending_asks_again() {
    let card = Card::new();
    let provider = fake(vec![
        reply(vec![], 3),
        reply(vec![album("Y2", vec![a()])], 1),
        all(),
    ]);
    assert_eq!(card.sync(&provider).unwrap(), report(3, 0, 0));
    assert_eq!(*provider.asked.borrow(), 3);
}

#[test]
fn pending_that_stays_stops() {
    let card = Card::new();
    card.give(all());
    fs::remove_file(card.path(A)).unwrap();
    let waiting = reply(vec![album("Y2", vec![a()])], 3);
    let provider = fake(vec![waiting.clone(), waiting, all()]);
    assert_eq!(card.sync(&provider).unwrap(), report(1, 0, 3));
    assert_eq!(*provider.asked.borrow(), 2);
    assert_eq!(card.listing(), ["Trip", C, "Y2", A, B]);
}

#[test]
fn a_failed_one_stops_no_removals() {
    let card = Card::new();
    card.give(all());
    let albums = vec![album("Y2", vec![a()]), album("Trip", vec![c()])];
    let failed = with_failed(albums, &["ph-0123abcd-9999999900000000"]);
    assert_eq!(card.give(failed), report(0, 1, 1));
    assert_eq!(card.listing(), ["Trip", C, "Y2", A]);
}

#[test]
fn a_failed_one_that_is_there_stays() {
    let card = Card::new();
    card.give(all());
    // the last two are not ids, though they hold the digits of B
    let failed = [
        c().id,
        "ph-0123abcd-2b3c4d5e".to_owned(),
        "2b3c4d5e00000000".to_owned(),
    ];
    let failed: Vec<&str> = failed.iter().map(String::as_str).collect();
    let got = card.give(with_failed(vec![album("Y2", vec![a()])], &failed));
    assert_eq!(got, report(0, 1, 3));
    assert_eq!(card.listing(), ["Trip", C, "Y2", A]);
    assert_eq!(fs::read(card.path(C)).unwrap(), C_BYTES);
}

#[test]
fn strange_files_stay() {
    let card = Card::new();
    card.give(all());
    let strange = [
        "Trip/._2010-01-02 030405 sea ~3c4d5e6f.jpg",
        "Trip/cover.png",
        "Trip/holiday.jpg",
        "Trip/x ~12345678.png",
    ];
    for name in strange {
        card.put(name, b"theirs");
    }
    assert_eq!(card.give(only_a()), report(0, 2, 0));
    let mut left = vec!["Trip"];
    left.extend(strange);
    left.extend(["Y2", A]);
    assert_eq!(card.listing(), left);
}

#[test]
fn a_wrong_size_is_fetched_again() {
    let card = Card::new();
    card.give(all());
    fs::write(card.path(A), b"short").unwrap();
    assert_eq!(card.give(all()), report(1, 0, 0));
    assert_eq!(fs::read(card.path(A)).unwrap(), A_BYTES);
}

#[test]
fn a_missing_folder_is_storage() {
    let card = Card::new();
    fs::remove_dir(&card.folder).unwrap();
    let got = card.sync(&fake(vec![all()]));
    assert!(matches!(got, Err(SyncError::Storage(_))), "{got:?}");
    assert!(!card.folder.exists());
}

#[test]
fn a_link_is_not_followed() {
    let card = Card::new();
    let elsewhere = card.dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let theirs = elsewhere.join("old ~12345678.jpg");
    fs::write(&theirs, b"theirs").unwrap();
    symlink(&elsewhere, card.path("Y2")).unwrap();
    for photos in [all(), reply(vec![], 0)] {
        let got = card.sync(&fake(vec![photos]));
        assert!(matches!(got, Err(SyncError::Storage(_))), "{got:?}");
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(card.listing(), ["Y2"]);
    }
    // nor the managed folder itself
    fs::remove_file(card.path("Y2")).unwrap();
    fs::remove_dir(&card.folder).unwrap();
    symlink(&elsewhere, &card.folder).unwrap();
    let got = card.sync(&fake(vec![reply(vec![], 0)]));
    assert!(matches!(got, Err(SyncError::Storage(_))), "{got:?}");
    assert!(theirs.exists());
}

#[test]
fn no_space_fetches_nothing() {
    let card = Card::new();
    card.give(only_a());
    let more = reply(vec![album("Trip", vec![b(), c()])], 0);
    let provider = fake(vec![more]);
    let needed = (B_BYTES.len() + C_BYTES.len()) as u64 + 100;
    let got = card.sync_with(&provider, needed - 1, &Events::default());
    let refused = Refusal::NoSpace {
        needed,
        free: needed - 1,
    };
    assert_eq!(got, Err(SyncError::Refused(refused)));
    assert!(provider.fetched.borrow().is_empty());
    assert_eq!(card.listing(), ["Y2", A]);
}

#[test]
fn cancel_stops_between_two() {
    let card = Card::new();
    let provider = fake(vec![all()]);
    let events = Events {
        stop_at_first: true,
        ..Events::default()
    };
    let got = card.sync_with(&provider, 1_000_000, &events);
    assert_eq!(got, Err(SyncError::Cancelled));
    assert_eq!(provider.fetched.borrow().len(), 1);
    assert_eq!(card.listing(), ["Y2", A]);
    assert_eq!(fs::read(card.path(A)).unwrap(), A_BYTES);
}

#[test]
fn a_cut_download_leaves_no_picture() {
    let card = Card::new();
    let cut = Fake {
        cut: Some("ph-0123abcd-1a2b3c4d00000000"),
        ..fake(vec![only_a()])
    };
    assert!(matches!(card.sync(&cut), Err(SyncError::Unreachable(_))));
    let part = format!("{A}.part");
    assert_eq!(card.listing(), ["Y2", part.as_str()]);
    // what a download over HTTP leaves beside its part
    card.put(&format!("{A}.part.rev"), b"r1");
    card.put("Gone/undated dog ~4d5e6f70.jpg.part", b"abc");
    assert_eq!(card.give(only_a()), report(1, 0, 0));
    assert_eq!(card.listing(), ["Y2", A]);
    assert_eq!(fs::read(card.path(A)).unwrap(), A_BYTES);
}

#[test]
fn an_old_mac_is_an_error() {
    let card = Card::new();
    card.put(A, A_BYTES);
    let got = card.sync(&OldMac);
    assert!(matches!(got, Err(SyncError::Source(_))), "{got:?}");
    assert_eq!(card.listing(), ["Y2", A]);
}

#[test]
fn an_album_name_cannot_leave() {
    let card = Card::new();
    card.give(reply(vec![album("../x", vec![a()])], 0));
    let inside = "_x/2008-06-14 153012 IMG_0412 ~1a2b3c4d.jpg";
    assert_eq!(card.listing(), ["_x", inside]);
    assert!(!card.dir.path().join("Photos/x").exists());
    // nor can an id, whose start is part of the name
    let mut bad = a();
    bad.id = "ph-0123abcd-/../../x".to_owned();
    let got = card.sync(&fake(vec![reply(vec![album("Y2", vec![bad])], 0)]));
    assert!(matches!(got, Err(SyncError::Source(_))), "{got:?}");
    assert_eq!(card.listing(), ["_x", inside]);
}

#[test]
fn a_strange_date_is_refused() {
    for taken in [
        "../../x",
        "2008-06-14",
        "2008-06-14 15301x",
        "2008/06/14 153012",
    ] {
        let card = Card::new();
        card.give(only_a());
        let mut bad = b();
        bad.taken = taken.to_owned();
        let provider = fake(vec![reply(vec![album("Trip", vec![c(), bad])], 0)]);
        let got = card.sync(&provider);
        assert!(matches!(got, Err(SyncError::Source(_))), "{taken}: {got:?}");
        assert!(provider.fetched.borrow().is_empty());
        assert_eq!(card.listing(), ["Y2", A]);
    }
}

#[test]
fn progress_is_told() {
    let card = Card::new();
    let events = Events::default();
    let two = reply(vec![album("Y2", vec![a(), b()])], 0);
    card.sync_with(&fake(vec![two]), 1_000_000, &events)
        .unwrap();
    assert_eq!(
        *events.seen.borrow(),
        [
            Event::Photos { done: 1, of: 2 },
            Event::Photos { done: 2, of: 2 }
        ]
    );
}
