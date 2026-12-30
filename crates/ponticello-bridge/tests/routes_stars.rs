use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::stars::StarBook;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::stars::Star;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::Agent;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const KEY: &str = "the-right-key";
const INSTANCE: &str = "0a1b2c3d";
const LIST: &str = "AAAAAAAAAAAAAAAA";
const SONG: &str = "1111111111111111";
const ONE: &str = "tr-0a1b2c3d-1111111111111111";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

#[derive(Default)]
struct Asked {
    reads: usize,
    fail: Option<String>,
}

#[derive(Clone, Default)]
struct Book(Arc<Mutex<Asked>>);

impl Book {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().expect("book")
    }
}

impl StarBook for Book {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError> {
        let mut asked = self.asked();
        asked.reads += 1;
        match &asked.fail {
            Some(why) => Err(LibraryError::Failed(why.clone())),
            None => Ok(BTreeMap::from([(SONG.to_string(), 80)])),
        }
    }

    fn set(&self, _wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        Ok(Vec::new())
    }
}

struct Server {
    url: String,
    agent: Agent,
    book: Book,
    dir: TempDir,
    _runtime: Runtime,
}

fn serve() -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    let media = dir.path().join("media");
    std::fs::create_dir(&media).expect("root");
    let path = media.join("one.mp3");
    std::fs::write(&path, b"abc").expect("file");
    let library = FakeLibrary::new(vec![RawPlaylist {
        pid: LIST.to_string(),
        name: "List".to_string(),
        tracks: vec![RawTrack {
            pid: SONG.to_string(),
            name: "Song".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            album_artist: String::new(),
            track: 1,
            disc: 1,
            seconds: 2.0,
            size: 3,
            kind: "MPEG audio file".to_string(),
            class: "fileTrack".to_string(),
            location: Some(path.display().to_string()),
        }],
    }]);
    let media = RootConfig {
        path: media,
        volume_uuid: UUID.to_string(),
    };
    let config = Config {
        instance: INSTANCE.to_string(),
        listen: "127.0.0.1:4747".to_string(),
        names: Vec::new(),
        playlists: vec![LIST.to_string()],
        api_key_sha256: sha256_hex(KEY.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: Vec::new(),
        roots: vec![media.clone()],
    };
    let roots = Arc::new(Roots::new(vec![media], Box::new(Fake)));
    let ledger = Ledger::open(&dir.path().join("ledger.db"), INSTANCE).expect("ledger");
    let book = Book::default();
    let source = Source::new(
        Box::new(library),
        roots.clone(),
        &config,
        dir.path().join("snapshot.json"),
        Box::new(|| 1_000),
    )
    .with_history(ledger, None, Box::new(|| {}))
    .with_stars(Box::new(book.clone()), false);
    let app = router(Arc::new(App {
        source,
        roots,
        config,
        gallery: None,
    }));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("non-blocking");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let runtime = Runtime::new().expect("runtime");
    runtime.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
        axum::serve(listener, app).await.expect("serve");
    });
    let agent = Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let server = Server {
        url,
        agent,
        book,
        dir,
        _runtime: runtime,
    };
    let got = server.call("getPlaylists", &[]);
    assert_eq!(got["status"], "ok", "{got}");
    server
}

impl Server {
    // The status, and what is inside the frame when there is one.
    fn post(&self, method: &str, form: &[(&str, &str)]) -> (u16, Value) {
        let sent = self
            .agent
            .post(format!("{}/rest/{method}", self.url))
            .send_form(form.iter().copied());
        // A body over the limit can be cut off before it is all sent.
        assert_eq!(sent.as_ref().err().map(ToString::to_string), None);
        let mut response = sent.expect("reply");
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().expect("body");
        let mut reply: Value = serde_json::from_str(&text).unwrap_or_default();
        (status, reply["subsonic-response"].take())
    }

    fn call(&self, method: &str, form: &[(&str, &str)]) -> Value {
        let mut all = vec![("apiKey", KEY)];
        all.extend_from_slice(form);
        let (status, reply) = self.post(method, &all);
        assert_eq!(status, 200, "{method}");
        reply
    }

    fn send(&self, stars: &[Star]) -> Value {
        let text = serde_json::to_string(stars).expect("stars");
        self.call("ponticelloStars", &[("stars", &text)])
    }

    // The control of a refusal: the same list, sent as it should be, is answered.
    fn answers(&self) {
        let got = self.send(&[star(ONE.to_string())]);
        assert_eq!(got["status"], "ok", "{got}");
    }
}

fn star(track: String) -> Star {
    Star {
        track,
        rating: 0,
        mac: 0,
    }
}

fn taken() -> Value {
    json!({"given": [{"track": ONE, "rating": 80}], "written": 0, "waiting": 0})
}

#[test]
fn stars_come_back() {
    let server = serve();
    let got = server.send(&[star(ONE.to_string())]);
    assert_eq!(got["stars"], taken(), "{got}");
}

#[test]
fn get_is_refused() {
    let server = serve();
    server.answers();
    let text = serde_json::to_string(&[star(ONE.to_string())]).expect("stars");
    for method in ["ponticelloStars", "ponticelloStars.view"] {
        let mut response = server
            .agent
            .get(format!("{}/rest/{method}", server.url))
            .query("apiKey", KEY)
            .query("stars", &text)
            .call()
            .expect("reply");
        let body = response.body_mut().read_to_string().expect("body");
        let got: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(got["subsonic-response"]["error"]["code"], 0, "{got}");
    }
    assert_eq!(server.book.asked().reads, 1);
}

#[test]
fn the_key_comes_first() {
    let server = serve();
    let good = serde_json::to_string(&[star(ONE.to_string())]).expect("stars");
    for text in [good.as_str(), "not a list"] {
        let form = [("apiKey", "wrong"), ("stars", text)];
        let (_, got) = server.post("ponticelloStars", &form);
        assert_eq!(got["error"]["code"], 44, "{got}");
    }
    assert_eq!(server.book.asked().reads, 0);
}

#[test]
fn a_list_that_does_not_read_is_refused() {
    let server = serve();
    server.answers();
    let text = r#"[{"track":"a","rating":"PRIVATE-WORDS","mac":0}]"#;
    let got = server.call("ponticelloStars", &[("stars", text)]);
    assert_eq!(got["error"]["code"], 0, "{got}");
    assert!(!got.to_string().contains("PRIVATE"), "{got}");
    assert_eq!(server.book.asked().reads, 1);
}

#[test]
fn a_long_list_fits() {
    let server = serve();
    // The song the server has comes last, so an answer for it means all was read.
    let stars: Vec<Star> = (0..24_999u64)
        .map(|n| make_id(IdKind::Track, INSTANCE, &format!("{n:016X}")))
        .chain([ONE.to_string()])
        .map(|track| Star {
            track,
            rating: 100,
            mac: 100,
        })
        .map(|mut star| {
            if star.track == ONE {
                (star.rating, star.mac) = (0, 0);
            }
            star
        })
        .collect();
    assert_eq!(stars.len(), 25_000);
    let text = serde_json::to_string(&stars).expect("stars");
    for method in ["ponticelloStars", "ponticelloStars.view"] {
        let got = server.call(method, &[("stars", &text)]);
        assert_eq!(got["stars"], taken(), "{method}: {}", got["error"]);
    }
}

#[test]
fn other_methods_keep_their_limit() {
    let server = serve();
    let long = "x".repeat(20 * 1024);
    for method in ["ping", "ping.view"] {
        let (status, _) = server.post(method, &[("apiKey", KEY), ("more", &long)]);
        assert_eq!(status, 413, "{method}");
    }
}

#[test]
fn music_silent_is_an_error() {
    let server = serve();
    server.answers();
    let folder = server.dir.path().display().to_string();
    server.book.asked().fail = Some(format!("cannot read {folder}/media/one.mp3"));
    let got = server.call("ponticelloStars", &[("stars", "[]")]);
    assert_eq!(got["error"]["code"], 0, "{got}");
    assert!(!got.to_string().contains(&folder), "{got}");
    assert_eq!(server.book.asked().reads, 2);
}
