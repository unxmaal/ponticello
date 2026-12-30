use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ponticello_proto::envelope;
use ponticello_sync::http::Http;
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_testkit::fault_server::{FaultServer, Reply, Request};
use tempfile::TempDir;

const SIZE: usize = 4170;
const REV: &str = "4170-7";

struct Fixture {
    server: FaultServer,
    http: Http,
    dir: TempDir,
    part: PathBuf,
    waits: Arc<Mutex<Vec<Duration>>>,
}

fn setup() -> Fixture {
    let server = FaultServer::start().unwrap();
    let mut http = Http::plain(&server.url(), "key").unwrap();
    let waits = Arc::new(Mutex::new(Vec::new()));
    let seen = waits.clone();
    http.set_wait(Box::new(move |wait, _| seen.lock().unwrap().push(wait)));
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("song.part");
    Fixture {
        server,
        http,
        dir,
        part,
        waits,
    }
}

impl Fixture {
    fn rev_file(&self) -> PathBuf {
        self.dir.path().join("song.part.rev")
    }

    // what an earlier attempt left behind
    fn leave(&self, bytes: usize, rev: &str) {
        fs::write(&self.part, song(bytes)).unwrap();
        fs::write(self.rev_file(), rev).unwrap();
    }

    fn track(&self, rev: &str) -> TrackInfo {
        TrackInfo {
            id: "tr-y".to_owned(),
            rev: rev.to_owned(),
            title: "One".to_owned(),
            artist: "A".to_owned(),
            album: "X".to_owned(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 100,
            size: SIZE as u64,
            suffix: "mp3".to_owned(),
        }
    }

    fn download(&self, rev: &str, cancel: &AtomicBool) -> Result<(), SyncError> {
        let track = self.track(rev);
        self.http.download(&track, &self.part, cancel, &mut |_| {})
    }

    fn get(&self) -> Result<(), SyncError> {
        self.download(REV, &AtomicBool::new(false))
    }

    fn part(&self) -> Vec<u8> {
        fs::read(&self.part).unwrap()
    }

    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap().clone()
    }

    fn ranges(&self) -> Vec<Option<String>> {
        let range = |r: &Request| r.header("range").map(str::to_owned);
        self.server.requests().iter().map(range).collect()
    }
}

fn song(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i % 251) as u8).collect()
}

fn whole() -> Reply {
    Reply::new(200)
        .header("Content-Type", "audio/mpeg")
        .header("Content-Length", "4170")
        .body(song(SIZE))
}

fn rest(from: usize) -> Reply {
    Reply::new(206)
        .header("Content-Type", "audio/mpeg")
        .header("Content-Range", &format!("bytes {from}-4169/4170"))
        .header("Content-Length", &(SIZE - from).to_string())
        .body(song(SIZE).split_off(from))
}

fn from_1000() -> Option<String> {
    Some("bytes=1000-".to_owned())
}

#[test]
fn a_part_file_is_continued() {
    let f = setup();
    f.leave(1000, REV);
    f.server.push(rest(1000));
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.part(), song(SIZE));
    assert_eq!(f.ranges(), vec![from_1000()]);
    let requests = f.server.requests();
    assert_eq!(requests[0].header("if-range"), Some("\"4170-7\""));
}

#[test]
fn a_whole_reply_starts_again() {
    let f = setup();
    f.leave(1000, REV);
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.part(), song(SIZE));
}

#[test]
fn a_wrong_content_range_starts_again() {
    let f = setup();
    f.leave(1000, REV);
    f.server.push(rest(900));
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.part(), song(SIZE));
    assert_eq!(f.ranges(), vec![from_1000(), None]);
    assert!(f.waits().is_empty());
}

#[test]
fn no_real_rev_no_resume() {
    let f = setup();
    f.leave(1000, "size-4170");
    f.server.push(whole());
    assert_eq!(f.download("size-4170", &AtomicBool::new(false)), Ok(()));
    assert_eq!(f.ranges(), vec![None]);
}

#[test]
fn a_part_that_is_too_long_starts_again() {
    let f = setup();
    f.leave(5000, REV);
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.part(), song(SIZE));
    // nor is a part of another rev, or of no known rev, continued
    f.leave(1000, "4170-6");
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    fs::write(&f.part, song(1000)).unwrap();
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.ranges(), vec![None, None, None]);
}

#[test]
fn a_complete_part_starts_again() {
    let f = setup();
    f.leave(SIZE, REV);
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.ranges(), vec![None]);
}

#[test]
fn the_rev_file_goes() {
    let f = setup();
    f.leave(1000, "4170-6");
    f.server.push(whole());
    assert_eq!(f.get(), Ok(()));
    assert!(!f.rev_file().exists());
}

#[test]
fn no_rev_file_while_it_runs() {
    let f = setup();
    f.leave(1000, REV);
    for from in [1000, 1500, 2000, 2500] {
        f.server.push(rest(from).cut_after(500));
    }
    let track = f.track(REV);
    let mut there = Vec::new();
    let got = f
        .http
        .download(&track, &f.part, &AtomicBool::new(false), &mut |_| {
            there.push(f.rev_file().exists())
        });
    assert!(matches!(got, Err(SyncError::Unreachable(_))), "{got:?}");
    assert!(there.len() >= 4 && !there.contains(&true), "{there:?}");
    assert_eq!(f.part(), song(3000));
    assert_eq!(fs::read_to_string(f.rev_file()).unwrap(), REV);
}

#[test]
fn a_break_is_tried_again() {
    let f = setup();
    f.server.push(whole().cut_after(1000));
    f.server.push(rest(1000));
    assert_eq!(f.get(), Ok(()));
    assert_eq!(f.part(), song(SIZE));
    assert_eq!(f.ranges(), vec![None, from_1000()]);
    assert!(!f.rev_file().exists());
}

#[test]
fn it_gives_up_after_four() {
    let f = setup();
    for _ in 0..4 {
        f.server.push(whole().cut_after(1000));
    }
    f.server.push(whole());
    let got = f.get();
    assert!(matches!(got, Err(SyncError::Unreachable(_))), "{got:?}");
    assert_eq!(f.server.requests().len(), 4);
    let seconds = [1, 2, 4].map(Duration::from_secs);
    assert_eq!(f.waits(), seconds);
    // what arrived stays, with its rev, for another day
    assert_eq!(f.part(), song(1000));
    assert_eq!(fs::read_to_string(f.rev_file()).unwrap(), REV);
}

#[test]
fn an_error_frame_is_not_tried_again() {
    let f = setup();
    let body = serde_json::to_vec(&envelope::failed(70, "No such song")).unwrap();
    f.server.push(
        Reply::new(200)
            .header("Content-Type", "application/json")
            .header("Content-Length", &body.len().to_string())
            .body(body),
    );
    f.server.push(whole());
    let got = f.get();
    assert!(matches!(got, Err(SyncError::Source(_))), "{got:?}");
    assert_eq!(f.server.requests().len(), 1);
}

#[test]
fn cancel_while_waiting() {
    let mut f = setup();
    let cancel = Arc::new(AtomicBool::new(false));
    let theirs = cancel.clone();
    f.http
        .set_wait(Box::new(move |_, _| theirs.store(true, Ordering::SeqCst)));
    f.server.push(whole().cut_after(1000));
    f.server.push(rest(1000));
    assert_eq!(f.download(REV, &cancel), Err(SyncError::Cancelled));
    // requests go out on a thread, so give a stray one the time to arrive
    thread::sleep(Duration::from_millis(200));
    assert_eq!(f.server.requests().len(), 1);
    // a cancelled call leaves what it has for another day
    assert_eq!(fs::read_to_string(f.rev_file()).unwrap(), REV);
    // the real wait of one second ends as soon as it is cancelled
    let server = FaultServer::start().unwrap();
    f.http = Http::plain(&server.url(), "key").unwrap();
    server.push(whole().cut_after(1000));
    let cancel = Arc::new(AtomicBool::new(false));
    let theirs = cancel.clone();
    let user = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        theirs.store(true, Ordering::SeqCst);
    });
    let start = Instant::now();
    assert_eq!(f.download(REV, &cancel), Err(SyncError::Cancelled));
    assert!(start.elapsed() < Duration::from_millis(800));
    user.join().unwrap();
}
