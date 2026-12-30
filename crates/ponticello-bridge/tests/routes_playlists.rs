use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::library::{LibraryError, RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::Agent;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const KEY: &str = "the-right-key";
const FIRST: &str = "pl-0a1b2c3d-AAAAAAAAAAAAAAAA";
const SECOND: &str = "pl-0a1b2c3d-BBBBBBBBBBBBBBBB";
const ONE: &str = "tr-0a1b2c3d-1111111111111111";
const TWO: &str = "tr-0a1b2c3d-2222222222222222";
const HELD: &str = "tr-0a1b2c3d-3333333333333333";
const SHARED: &str = "tr-0a1b2c3d-4444444444444444";
const OTHER: &str = "tr-0a1b2c3d-5555555555555555";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

struct Server {
    url: String,
    agent: Agent,
    library: FakeLibrary,
    now: Arc<AtomicI64>,
    root: PathBuf,
    _runtime: Runtime,
    _dir: TempDir,
}

fn track(pid: &str, name: &str, location: Option<&Path>) -> RawTrack {
    RawTrack {
        pid: pid.to_string(),
        name: name.to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        album_artist: String::new(),
        track: 1,
        disc: 1,
        seconds: 2.0,
        size: 3,
        kind: "MPEG audio file".to_string(),
        class: "fileTrack".to_string(),
        location: location.map(|path| path.display().to_string()),
    }
}

fn list(pid: &str, name: &str, tracks: Vec<RawTrack>) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_string(),
        name: name.to_string(),
        tracks,
    }
}

fn serve() -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("media");
    std::fs::create_dir(&root).expect("root");
    let file = |name: &str| {
        let path = root.join(name);
        std::fs::write(&path, b"abc").expect("file");
        path
    };
    let one = file("one.mp3");
    let two = file("two.mp3");
    let other = file("other.mp3");
    let mut shared = track("4444444444444444", "Shared", None);
    shared.class = "sharedTrack".to_string();
    let library = FakeLibrary::new(vec![
        list(
            "AAAAAAAAAAAAAAAA",
            "First",
            vec![
                track("2222222222222222", "Two", Some(&two)),
                track("3333333333333333", "Held", None),
                track("1111111111111111", "One", Some(&one)),
                shared,
                track("2222222222222222", "Two", Some(&two)),
            ],
        ),
        list(
            "BBBBBBBBBBBBBBBB",
            "Second",
            vec![track("1111111111111111", "One", Some(&one))],
        ),
        list(
            "CCCCCCCCCCCCCCCC",
            "Not allowed",
            vec![track("5555555555555555", "Other", Some(&other))],
        ),
    ]);
    let media = RootConfig {
        path: root.clone(),
        volume_uuid: UUID.to_string(),
    };
    let config = Config {
        instance: "0a1b2c3d".to_string(),
        listen: "127.0.0.1:4747".to_string(),
        names: Vec::new(),
        playlists: vec![
            "AAAAAAAAAAAAAAAA".to_string(),
            "BBBBBBBBBBBBBBBB".to_string(),
        ],
        api_key_sha256: sha256_hex(KEY.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: Vec::new(),
        roots: vec![media.clone()],
    };
    let roots = Arc::new(Roots::new(vec![media], Box::new(Fake)));
    let now = Arc::new(AtomicI64::new(1_000));
    let clock = now.clone();
    let source = Source::new(
        Box::new(library.clone()),
        roots.clone(),
        &config,
        dir.path().join("snapshot.json"),
        Box::new(move || clock.load(Ordering::SeqCst)),
    );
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
        library,
        now,
        root,
        _runtime: runtime,
        _dir: dir,
    }
}

impl Server {
    fn text(&self, method: &str, id: Option<&str>) -> String {
        let url = format!("{}/rest/{method}", self.url);
        let mut form = vec![("apiKey", KEY)];
        if let Some(id) = id {
            form.push(("id", id));
        }
        let mut response = self.agent.post(&url).send_form(form).expect("reply");
        assert_eq!(response.status().as_u16(), 200);
        response.body_mut().read_to_string().expect("body")
    }

    fn call(&self, method: &str, id: Option<&str>) -> Value {
        let mut reply: Value = serde_json::from_str(&self.text(method, id)).expect("json");
        reply["subsonic-response"].take()
    }
}

fn entry_ids(reply: &Value) -> Vec<String> {
    reply["playlist"]["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|song| song["id"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn playlists_lists_the_allowed_ones() {
    let server = serve();
    let got = server.call("getPlaylists", None);
    assert_eq!(got["status"], "ok", "{got}");
    let lists = got["playlists"]["playlist"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let ids: Vec<_> = lists.iter().map(|list| list["id"].clone()).collect();
    assert_eq!(ids, [json!(FIRST), json!(SECOND)]);
    assert_eq!(lists[0]["name"], "First");
    assert_eq!(lists[0]["songCount"], 3);
    assert!(
        lists.iter().all(|list| list.get("entry").is_none()),
        "{got}"
    );
}

#[test]
fn playlist_has_songs_in_order() {
    let server = serve();
    server.call("getPlaylists", None);
    let got = server.call("getPlaylist", Some(FIRST));
    assert_eq!(entry_ids(&got), [TWO, ONE, TWO], "{got}");
    assert_eq!(got["playlist"]["id"], FIRST);
}

#[test]
fn playlist_carries_the_snapshot() {
    let server = serve();
    server.call("getPlaylists", None);
    let got = server.call("getPlaylist", Some(FIRST));
    let info = &got["playlist"]["ponticello"];
    assert_eq!(info["generation"].as_str().map(str::len), Some(16), "{got}");
    assert_eq!(info["asOf"], 1_000);
    assert_eq!(info["stale"], false);
    assert_eq!(
        info["held"],
        json!([{"id": HELD, "title": "Held", "reason": "noLocation", "position": 1}])
    );
    assert_eq!(
        info["skipped"],
        json!([{"id": SHARED, "title": "Shared", "reason": "notAFile", "position": 3}])
    );
}

#[test]
fn stale_is_passed_on() {
    let server = serve();
    server.call("getPlaylists", None);
    server.library.fail_with(LibraryError::Timeout);
    server.now.store(1_100, Ordering::SeqCst);
    let lists = server.call("getPlaylists", None);
    assert_eq!(lists["status"], "ok", "{lists}");
    let got = server.call("getPlaylist", Some(FIRST));
    assert_eq!(got["playlist"]["ponticello"]["stale"], true, "{got}");
    assert_eq!(got["playlist"]["ponticello"]["asOf"], 1_000);
}

#[test]
fn playlist_before_playlists_is_an_error() {
    let server = serve();
    let got = server.call("getPlaylist", Some(FIRST));
    assert_eq!(got["error"]["code"], 0, "{got}");
    let message = got["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("call getPlaylists first"), "{got}");
    assert_eq!(server.library.calls(), 0);
}

#[test]
fn an_unknown_playlist_is_70() {
    let server = serve();
    server.call("getPlaylists", None);
    let got = server.call("getPlaylist", Some("pl-0a1b2c3d-CCCCCCCCCCCCCCCC"));
    assert_eq!(got["error"]["code"], 70, "{got}");
}

#[test]
fn no_id_is_10() {
    let server = serve();
    server.call("getPlaylists", None);
    for method in ["getPlaylist", "getSong"] {
        let got = server.call(method, None);
        assert_eq!(got["error"]["code"], 10, "{method}: {got}");
    }
}

#[test]
fn drive_gone_is_an_error() {
    let server = serve();
    std::fs::remove_dir_all(&server.root).expect("remove the root");
    let got = server.call("getPlaylists", None);
    assert_eq!(got["error"]["code"], 0, "{got}");
    let message = got["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("drive"), "{got}");
}

#[test]
fn no_reply_shows_a_path() {
    let server = serve();
    // The temporary folder's own name, so no spelling of the path slips through.
    let secret = server
        .root
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .expect("name")
        .to_string();
    let inside = server.root.join("one.mp3").display().to_string();
    let mut replies = Vec::new();
    server
        .library
        .fail_with(LibraryError::Failed(inside.clone()));
    replies.push(server.text("getPlaylists", None));
    server.library.heal();
    replies.push(server.text("getPlaylist", Some(FIRST)));
    replies.push(server.text("getPlaylists", None));
    replies.push(server.text("getPlaylist", Some(FIRST)));
    replies.push(server.text("getPlaylist", Some(&inside)));
    replies.push(server.text("getPlaylist", None));
    replies.push(server.text("getSong", Some(ONE)));
    replies.push(server.text("getSong", Some(OTHER)));
    server.library.fail_with(LibraryError::Failed(inside));
    server.now.store(1_100, Ordering::SeqCst);
    replies.push(server.text("getPlaylists", None));
    replies.push(server.text("getPlaylist", Some(FIRST)));
    std::fs::remove_dir_all(&server.root).expect("remove the root");
    replies.push(server.text("getPlaylists", None));
    server.library.heal();
    replies.push(server.text("getPlaylists", None));
    for reply in replies {
        assert!(!reply.contains(&secret), "{reply}");
    }
}

#[test]
fn song_is_found() {
    let server = serve();
    server.call("getPlaylists", None);
    let got = server.call("getSong", Some(ONE));
    assert_eq!(got["song"]["id"], ONE, "{got}");
    assert_eq!(got["song"]["title"], "One");
    assert_eq!(got["song"]["size"], 3);
    assert_eq!(got["song"]["contentType"], "audio/mpeg");
}

#[test]
fn a_song_outside_the_playlists_is_70() {
    let server = serve();
    server.call("getPlaylists", None);
    let got = server.call("getSong", Some(OTHER));
    assert_eq!(got["error"]["code"], 70, "{got}");
}
