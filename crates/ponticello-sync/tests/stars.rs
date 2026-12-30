use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ponticello_proto::envelope;
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::stars::{Given, Star, Stars};
use ponticello_proto::wire::{Playlist, PlaylistInfo};
use ponticello_sync::http::Http;
use ponticello_sync::model::{SyncError, TrackInfo};
use ponticello_sync::provider::Provider;
use ponticello_sync::stars::exchange;
use ponticello_sync::state::{Intent, State};
use ponticello_testkit::fault_server::{FaultServer, Reply};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

const INSTANCE: &str = "0a1b2c3d";
const A: &str = "Music/a.mp3";
const B: &str = "Music/b.mp3";
const OLD: &str = "Music/old.mp3";
const FIRST: &str = "tr-0a1b2c3d-0000000000000001";
const SECOND: &str = "tr-0a1b2c3d-0000000000000002";
const THIRD: &str = "tr-0a1b2c3d-0000000000000003";
const KEY: &str = "5ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e75ec12e70";

// Keeps what it was sent and answers as told; `None` is a failure.
struct Told {
    sent: RefCell<Vec<Vec<Star>>>,
    given: Option<Vec<Given>>,
}

impl Told {
    fn new(given: &[(&str, u32)]) -> Told {
        let given = given
            .iter()
            .map(|&(track, rating)| Given {
                track: track.to_owned(),
                rating,
            })
            .collect();
        Told {
            sent: RefCell::new(Vec::new()),
            given: Some(given),
        }
    }

    fn failing() -> Told {
        Told {
            sent: RefCell::new(Vec::new()),
            given: None,
        }
    }

    // The one request, in order of track.
    fn sent(&self) -> Vec<Star> {
        let sent = self.sent.borrow();
        assert_eq!(sent.len(), 1);
        let mut stars = sent[0].clone();
        stars.sort_by(|a, b| a.track.cmp(&b.track));
        stars
    }
}

impl Provider for Told {
    fn ping(&self) -> Result<(), SyncError> {
        unimplemented!()
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        unimplemented!()
    }

    fn playlist(&self, _id: &str) -> Result<Playlist, SyncError> {
        unimplemented!()
    }

    fn download(
        &self,
        _track: &TrackInfo,
        _part: &Path,
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        unimplemented!()
    }

    fn send_listens(&self, _listens: &[Listen]) -> Result<Receipt, SyncError> {
        unimplemented!()
    }

    fn stars(&self, player: &[Star]) -> Result<Stars, SyncError> {
        self.sent.borrow_mut().push(player.to_vec());
        match &self.given {
            Some(given) => Ok(Stars {
                given: given.clone(),
                written: 1,
                waiting: 2,
            }),
            None => Err(SyncError::Source("no".to_owned())),
        }
    }
}

struct Card {
    dir: TempDir,
    state: State,
}

impl Card {
    fn new() -> Card {
        let dir = tempdir().unwrap();
        let state = State::open(&dir.path().join("state.db"), INSTANCE).unwrap();
        Card { dir, state }
    }

    fn put(&mut self, id: &str, rel_path: &str) {
        let intent = Intent::Commit {
            track: TrackInfo {
                id: id.to_owned(),
                rev: "1-1".to_owned(),
                title: "Song".to_owned(),
                artist: "Artist".to_owned(),
                album: "Album".to_owned(),
                album_artist: String::new(),
                track: 1,
                disc: 1,
                seconds: 200,
                size: 1,
                suffix: "mp3".to_owned(),
            },
            rel_path: rel_path.to_owned(),
            fingerprint: "f".to_owned(),
            replaces: None,
        };
        let n = self.state.begin(&intent).unwrap();
        self.state.finish(n).unwrap();
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("stars.jsonl")
    }

    fn out(&self) -> PathBuf {
        self.dir.path().join("given.jsonl")
    }

    fn write(&self, lines: &[Value]) {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(self.file(), text).unwrap();
    }

    fn exchange(&self, provider: &dyn Provider) -> Result<Stars, SyncError> {
        exchange(&self.file(), &self.out(), &self.state, provider)
    }

    fn written(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.out()).unwrap();
        assert!(text.is_empty() || text.ends_with('\n'));
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

// A card with one song, FIRST at A.
fn one_song() -> Card {
    let mut card = Card::new();
    card.put(FIRST, A);
    card
}

fn line(path: &str, rating: u32, mac: u32) -> Value {
    json!({ "path": path, "rating": rating, "mac": mac })
}

fn star(track: &str, rating: u32, mac: u32) -> Star {
    Star {
        track: track.to_owned(),
        rating,
        mac,
    }
}

#[test]
fn entries_go_out_by_track() {
    let card = one_song();
    card.write(&[line(A, 80, 60)]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60)]);
}

#[test]
fn paths_ignore_case() {
    let mut card = one_song();
    card.put(SECOND, B);
    card.write(&[line("MUSIC/A.MP3", 80, 60), line("music/B.mp3", 40, 20)]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60), star(SECOND, 40, 20)]);
}

#[test]
fn no_mac_is_0() {
    let mut card = one_song();
    card.put(SECOND, B);
    card.write(&[
        json!({ "path": A, "rating": 80, "mac": null }),
        json!({ "path": B, "rating": 40 }),
    ]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 0), star(SECOND, 40, 0)]);
}

#[test]
fn a_strange_path_is_left_out() {
    let card = one_song();
    card.write(&[line("Music/strange.mp3", 20, 0), line(A, 80, 60)]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60)]);
}

#[test]
fn a_line_that_does_not_read_is_left_out() {
    let mut card = one_song();
    card.put(SECOND, B);
    let good = line(A, 80, 60);
    let no_rating = json!({ "path": B });
    let mut bytes = b"not json\n\xff\xfe\n".to_vec();
    bytes.extend(format!("{no_rating}\n{good}\n").into_bytes());
    fs::write(card.file(), bytes).unwrap();
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60)]);
}

#[test]
fn a_torn_last_line_is_left_out() {
    let mut card = one_song();
    card.put(SECOND, B);
    let text = format!("{}\n{}", line(A, 80, 60), line(B, 40, 0));
    fs::write(card.file(), text).unwrap();
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60)]);
}

#[test]
fn given_becomes_a_line() {
    let card = one_song();
    card.write(&[line(A, 80, 60)]);
    let got = card.exchange(&Told::new(&[(FIRST, 100)])).unwrap();
    assert_eq!((got.written, got.waiting), (1, 2));
    assert_eq!(
        card.written(),
        [json!({ "path": A, "rating": 100, "mac": 100, "was": 80 })]
    );
}

#[test]
fn was_is_null_without_an_entry() {
    let card = one_song();
    card.write(&[]);
    card.exchange(&Told::new(&[(FIRST, 40)])).unwrap();
    assert_eq!(
        card.written(),
        [json!({ "path": A, "rating": 40, "mac": 40, "was": null })]
    );
}

#[test]
fn a_song_not_on_the_card_gets_no_line() {
    let mut card = one_song();
    card.put(SECOND, B);
    let gone = Intent::Remove {
        id: SECOND.to_owned(),
        rel_path: B.to_owned(),
    };
    let n = card.state.begin(&gone).unwrap();
    card.state.finish(n).unwrap();
    card.write(&[line(B, 80, 60)]);
    let provider = Told::new(&[(FIRST, 100), (THIRD, 60)]);
    card.exchange(&provider).unwrap();
    assert_eq!(
        card.written(),
        [json!({ "path": A, "rating": 100, "mac": 100, "was": null })]
    );
}

#[test]
fn an_old_path_counts() {
    let mut card = Card::new();
    card.put(FIRST, OLD);
    card.put(FIRST, A);
    card.write(&[line(OLD, 80, 60)]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 80, 60)]);
    assert_eq!(
        card.written(),
        [json!({ "path": A, "rating": 80, "mac": 60, "was": null })]
    );
}

#[test]
fn the_present_path_wins() {
    let mut card = Card::new();
    card.put(FIRST, OLD);
    card.put(FIRST, A);
    card.write(&[line(OLD, 80, 60), line(A, 20, 10)]);
    let provider = Told::new(&[]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), [star(FIRST, 20, 10)]);
    assert_eq!(card.written(), Vec::<Value>::new());
}

#[test]
fn a_failure_leaves_the_old_file() {
    let card = one_song();
    card.write(&[line(A, 80, 60)]);
    fs::write(card.out(), "old\n").unwrap();
    let got = card.exchange(&Told::failing());
    assert!(matches!(got, Err(SyncError::Source(_))), "{got:?}");
    assert_eq!(fs::read_to_string(card.out()).unwrap(), "old\n");
}

#[test]
fn no_file_is_no_entry() {
    let card = one_song();
    let provider = Told::new(&[(FIRST, 80)]);
    card.exchange(&provider).unwrap();
    assert_eq!(provider.sent(), []);
    assert_eq!(
        card.written(),
        [json!({ "path": A, "rating": 80, "mac": 80, "was": null })]
    );
}

#[test]
fn the_first_file_stays() {
    let card = one_song();
    let text = format!("{}\nnot json\n{}", line(A, 80, 60), line(B, 1, 1));
    fs::write(card.file(), &text).unwrap();
    card.exchange(&Told::new(&[(FIRST, 100)])).unwrap();
    assert_eq!(fs::read_to_string(card.file()).unwrap(), text);
    assert!(card.exchange(&Told::failing()).is_err());
    assert_eq!(fs::read_to_string(card.file()).unwrap(), text);
}

// The value of one field of an urlencoded form.
fn field(body: &[u8], name: &str) -> String {
    let body = std::str::from_utf8(body).unwrap();
    let start = format!("{name}=");
    let raw = body
        .split('&')
        .find_map(|field| field.strip_prefix(&start))
        .unwrap();
    let mut bytes = raw.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            other => other,
        });
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn the_client_sends_stars() {
    let server = FaultServer::start().unwrap();
    let http = Http::plain(&server.url(), KEY).unwrap();
    let reply = Stars {
        given: vec![Given {
            track: SECOND.to_owned(),
            rating: 100,
        }],
        written: 1,
        waiting: 2,
    };
    let value = serde_json::to_value(&reply).unwrap();
    let body = serde_json::to_vec(&envelope::ok(Some("stars"), value)).unwrap();
    server.push(
        Reply::new(200)
            .header("Content-Length", &body.len().to_string())
            .body(body),
    );
    assert_eq!(http.stars(&[star(FIRST, 80, 60)]).unwrap(), reply);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/rest/ponticelloStars");
    let sent: Value = serde_json::from_str(&field(&requests[0].body, "stars")).unwrap();
    assert_eq!(sent, json!([{ "track": FIRST, "rating": 80, "mac": 60 }]));
}
