use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::counts::Counts;
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::listen::{End, Listen};
use ponticello_testkit::fake_counts::FakeCounts;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::Agent;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const KEY: &str = "the-right-key";
const INSTANCE: &str = "0a1b2c3d";
const FIRST_PID: &str = "AAAAAAAAAAAAAAAA";
const SECOND_PID: &str = "BBBBBBBBBBBBBBBB";
const FIRST: &str = "pl-0a1b2c3d-AAAAAAAAAAAAAAAA";
const SECOND: &str = "pl-0a1b2c3d-BBBBBBBBBBBBBBBB";
const ONE: &str = "tr-0a1b2c3d-1111111111111111";
const TWO: &str = "tr-0a1b2c3d-2222222222222222";

type Pause = Box<dyn Fn() + Send + Sync>;

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

struct Server {
    url: String,
    agent: Agent,
    _runtime: Runtime,
}

// One song in each of the two lists, so that each list has a song only it holds.
fn library(dir: &Path) -> FakeLibrary {
    let list = |pid: &str, song: &str| {
        let path = dir.join("media").join(format!("{song}.mp3"));
        std::fs::write(&path, b"abc").expect("file");
        RawPlaylist {
            pid: pid.to_string(),
            name: pid.to_string(),
            tracks: vec![RawTrack {
                pid: song.to_string(),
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
        }
    };
    std::fs::create_dir_all(dir.join("media")).expect("root");
    FakeLibrary::new(vec![
        list(FIRST_PID, "1111111111111111"),
        list(SECOND_PID, "2222222222222222"),
    ])
}

// Writing is off when `writing` is None.
fn start(dir: &Path, pids: &[&str], library: FakeLibrary, writing: Option<Pause>) -> Server {
    let media = RootConfig {
        path: dir.join("media"),
        volume_uuid: UUID.to_string(),
    };
    let config = Config {
        instance: INSTANCE.to_string(),
        listen: "127.0.0.1:4747".to_string(),
        names: Vec::new(),
        playlists: pids.iter().map(|pid| pid.to_string()).collect(),
        api_key_sha256: sha256_hex(KEY.as_bytes()),
        launch_music: false,
        write_history: writing.is_some(),
        write_stars: false,
        photo_albums: Vec::new(),
        roots: vec![media.clone()],
    };
    let roots = Arc::new(Roots::new(vec![media], Box::new(Fake)));
    let (counts, pause): (Option<Box<dyn Counts>>, Pause) = match writing {
        Some(pause) => (Some(Box::new(FakeCounts::new(BTreeMap::new()))), pause),
        None => (None, Box::new(|| {})),
    };
    let ledger = Ledger::open(&dir.join("ledger.db"), INSTANCE).expect("ledger");
    let source = Source::new(
        Box::new(library),
        roots.clone(),
        &config,
        dir.join("snapshot.json"),
        Box::new(|| 1_000),
    )
    .with_history(ledger, counts, pause);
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
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    Server {
        url,
        agent,
        _runtime: runtime,
    }
}

fn serve() -> (Server, TempDir) {
    let dir = tempfile::tempdir().expect("temp dir");
    let library = library(dir.path());
    let server = start(dir.path(), &[FIRST_PID], library, None);
    (server, dir)
}

fn post(agent: &Agent, url: &str, method: &str, form: &[(&str, &str)]) -> Value {
    let mut response = agent
        .post(format!("{url}/rest/{method}"))
        .send_form(form.iter().copied())
        .expect("reply");
    assert_eq!(response.status().as_u16(), 200);
    let text = response.body_mut().read_to_string().expect("body");
    let mut reply: Value = serde_json::from_str(&text).expect("json");
    reply["subsonic-response"].take()
}

impl Server {
    fn call(&self, method: &str, form: &[(&str, &str)]) -> Value {
        let mut all = vec![("apiKey", KEY)];
        all.extend_from_slice(form);
        post(&self.agent, &self.url, method, &all)
    }

    fn send(&self, listens: &[Listen]) -> Value {
        let text = serde_json::to_string(listens).expect("listens");
        self.call("ponticelloListens", &[("listens", &text)])
    }
}

fn listen(n: u32) -> Listen {
    Listen {
        id: format!("{n:032x}"),
        track: ONE.to_string(),
        started: 100,
        ended: 300,
        duration_ms: 200_000,
        left_at_ms: 200_000,
        end: End::Finished,
    }
}

// Read from the file itself, so a reply cannot hide what was stored.
fn waiting(dir: &TempDir) -> u32 {
    let ledger = Ledger::open(&dir.path().join("ledger.db"), INSTANCE).expect("ledger");
    ledger.tally().expect("tally").0
}

#[test]
fn listens_are_received() {
    let (server, dir) = serve();
    let sent = [listen(1), listen(2)];
    let got = server.send(&sent);
    assert_eq!(
        got["listens"]["stored"],
        json!([sent[0].id, sent[1].id]),
        "{got}"
    );
    assert_eq!(waiting(&dir), 2);
}

#[test]
fn twenty_five_fit() {
    let (server, dir) = serve();
    let sent: Vec<Listen> = (0..25)
        .map(|n| Listen {
            id: format!("{:032x}", u128::MAX - n),
            track: ONE.to_string(),
            started: i64::MIN,
            ended: i64::MIN,
            duration_ms: u64::MAX,
            left_at_ms: u64::MAX,
            end: End::Finished,
        })
        .collect();
    let got = server.send(&sent);
    assert_eq!(
        got["listens"]["stored"].as_array().map(Vec::len),
        Some(25),
        "{got}"
    );
    assert_eq!(waiting(&dir), 25);
}

#[test]
fn twenty_six_are_refused() {
    let (server, dir) = serve();
    let sent: Vec<Listen> = (0..26).map(listen).collect();
    let got = server.send(&sent);
    assert_eq!(got["error"]["code"], 0, "{got}");
    assert_eq!(waiting(&dir), 0);
}

#[test]
fn get_is_refused() {
    let (server, dir) = serve();
    let text = serde_json::to_string(&[listen(1)]).expect("listens");
    let mut response = server
        .agent
        .get(format!("{}/rest/ponticelloListens", server.url))
        .query("apiKey", KEY)
        .query("listens", &text)
        .call()
        .expect("reply");
    let body = response.body_mut().read_to_string().expect("body");
    let got: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(got["subsonic-response"]["error"]["code"], 0, "{got}");
    assert_eq!(waiting(&dir), 0);
}

#[test]
fn not_json_is_an_error() {
    let (server, _dir) = serve();
    let got = server.call("ponticelloListens", &[("listens", "not json")]);
    assert_eq!(got["error"]["code"], 0, "{got}");
}

#[test]
fn no_listens_is_10() {
    let (server, _dir) = serve();
    let got = server.call("ponticelloListens", &[]);
    assert_eq!(got["error"]["code"], 10, "{got}");
}

#[test]
fn no_key_is_10() {
    let (server, dir) = serve();
    let text = serde_json::to_string(&[listen(1)]).expect("listens");
    let got = post(
        &server.agent,
        &server.url,
        "ponticelloListens",
        &[("listens", &text)],
    );
    assert_eq!(got["error"]["code"], 10, "{got}");
    assert_eq!(waiting(&dir), 0);
}

#[test]
fn the_playlist_says_what_waits() {
    let (server, _dir) = serve();
    server.call("getPlaylists", &[]);
    server.send(&[listen(1)]);
    let got = server.call("getPlaylist", &[("id", FIRST)]);
    assert_eq!(got["playlist"]["ponticello"]["unapplied"], 1, "{got}");
}

#[test]
fn a_playlist_does_not_wait_for_the_pause() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (entered, in_pause) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let pause: Pause = Box::new(move || {
        entered.send(()).expect("entered");
        // Ends when the test lets go of `release`, also when the test fails.
        let _ = released.lock().expect("released").recv();
    });
    let library = library(dir.path());
    let server = start(dir.path(), &[FIRST_PID], library, Some(pause));
    // Declared after `server`, so dropped before its runtime waits for the pause.
    let release = release;
    server.call("getPlaylists", &[]);
    server.send(&[listen(1)]);
    let (done, held) = mpsc::channel();
    let (agent, url) = (server.agent.clone(), server.url.clone());
    std::thread::spawn(move || {
        let got = post(&agent, &url, "getPlaylists", &[("apiKey", KEY)]);
        let _ = done.send(got);
    });
    let waiting = in_pause.recv_timeout(Duration::from_secs(10));
    assert!(waiting.is_ok(), "no write, so no pause");
    let got = server.call("getPlaylist", &[("id", FIRST)]);
    assert_eq!(got["status"], "ok", "{got}");
    assert!(held.try_recv().is_err(), "getPlaylists was not held");
    release.send(()).expect("release");
    let got = held
        .recv_timeout(Duration::from_secs(10))
        .expect("answered");
    assert_eq!(got["status"], "ok", "{got}");
}

#[test]
fn a_list_taken_out_of_the_config_is_not_served() {
    let dir = tempfile::tempdir().expect("temp dir");
    let library = library(dir.path());
    let both = [FIRST_PID, SECOND_PID];
    let before = start(dir.path(), &both, library.clone(), None);
    let got = before.call("getPlaylists", &[]);
    assert_eq!(got["status"], "ok", "{got}");
    drop(before);

    library.fail_with(LibraryError::Timeout);
    let server = start(dir.path(), &[FIRST_PID], library, None);
    let got = server.call("getPlaylists", &[]);
    let ids: Vec<&Value> = got["playlists"]["playlist"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|list| &list["id"])
        .collect();
    assert_eq!(ids, [&json!(FIRST)], "{got}");
    let got = server.call("getPlaylist", &[("id", FIRST)]);
    assert_eq!(got["playlist"]["ponticello"]["stale"], true, "{got}");
    let got = server.call("getSong", &[("id", ONE)]);
    assert_eq!(got["song"]["id"], ONE, "{got}");
    for (method, id) in [("getPlaylist", SECOND), ("getSong", TWO), ("download", TWO)] {
        let got = server.call(method, &[("id", id)]);
        assert_eq!(got["error"]["code"], 70, "{method}: {got}");
    }
}
