use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::http::Response;
use ureq::{Agent, Body};

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const KEY: &str = "the-right-key";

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
    _dir: TempDir,
}

fn serve() -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = RootConfig {
        path: dir.path().to_path_buf(),
        volume_uuid: UUID.to_string(),
    };
    let config = Config {
        instance: "0a1b2c3d".to_string(),
        listen: "127.0.0.1:4747".to_string(),
        names: Vec::new(),
        playlists: vec!["AAAAAAAAAAAAAAAA".to_string()],
        api_key_sha256: sha256_hex(KEY.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: Vec::new(),
        roots: vec![root.clone()],
    };
    let roots = Arc::new(Roots::new(vec![root], Box::new(Fake)));
    let source = Source::new(
        Box::new(FakeLibrary::new(Vec::new())),
        roots.clone(),
        &config,
        dir.path().join("snapshot.json"),
        Box::new(|| 0),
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
        _runtime: runtime,
        _dir: dir,
    }
}

impl Server {
    fn get(&self, path: &str) -> Response<Body> {
        let url = format!("{}{path}", self.url);
        self.agent.get(&url).call().expect("reply")
    }

    fn post(&self, path: &str, form: &[(&str, &str)]) -> Response<Body> {
        let url = format!("{}{path}", self.url);
        self.agent
            .post(&url)
            .send_form(form.iter().copied())
            .expect("reply")
    }
}

// The frame of a reply, which is HTTP 200 even for an error.
fn frame(mut response: Response<Body>) -> Value {
    assert_eq!(response.status().as_u16(), 200);
    let body = response.body_mut().read_to_string().expect("body");
    let mut reply: Value = serde_json::from_str(&body).expect("json");
    reply["subsonic-response"].take()
}

#[test]
fn ping_works_with_get_and_post() {
    let server = serve();
    for path in ["/rest/ping", "/rest/ping.view"] {
        let got = frame(server.get(&format!("{path}?apiKey={KEY}")));
        assert_eq!(got["status"], "ok", "GET {path}: {got}");
        let got = frame(server.post(path, &[("apiKey", KEY)]));
        assert_eq!(got["status"], "ok", "POST {path}: {got}");
    }
}

#[test]
fn ping_without_a_key_is_error_10() {
    let got = frame(serve().get("/rest/ping"));
    assert_eq!(got["status"], "failed");
    assert_eq!(got["error"]["code"], 10);
}

#[test]
fn extensions_need_no_key() {
    let got = frame(serve().get("/rest/getOpenSubsonicExtensions"));
    assert_eq!(got["status"], "ok");
    let expected = json!([
        {"name": "apiKeyAuthentication", "versions": [1]},
        {"name": "formPost", "versions": [1]},
        {"name": "ponticelloSnapshot", "versions": [1]},
        {"name": "ponticelloHistory", "versions": [1]},
        {"name": "ponticelloFingerprints", "versions": [1]},
    ]);
    assert_eq!(got["openSubsonicExtensions"], expected);
}

#[test]
fn an_unknown_method_is_an_error_frame() {
    let got = frame(serve().get("/rest/deletePlaylist"));
    assert_eq!(got["status"], "failed");
    assert_eq!(got["error"]["code"], 0);
}

#[test]
fn the_form_wins_over_the_query() {
    let got = frame(serve().post("/rest/ping?apiKey=wrong", &[("apiKey", KEY)]));
    assert_eq!(got["status"], "ok", "{got}");
}

#[test]
fn a_large_form_is_refused() {
    let large = "a".repeat(100 * 1024);
    let response = serve().post("/rest/ping", &[("apiKey", &large)]);
    assert_eq!(response.status().as_u16(), 413);
}

#[test]
fn other_paths_are_404() {
    assert_eq!(serve().get("/").status().as_u16(), 404);
}
