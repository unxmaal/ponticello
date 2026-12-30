use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::library::{RawPlaylist, RawTrack};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::Value;
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::http::Response;
use ureq::{Agent, Body};

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const KEY: &str = "the-right-key";
const ONE: &str = "tr-0a1b2c3d-1111111111111111";
const BIG: &str = "tr-0a1b2c3d-2222222222222222";
const OTHER: &str = "tr-0a1b2c3d-5555555555555555";
const LENGTH: usize = 4170;
const GIGABYTE: u64 = 1 << 30;

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok(UUID.to_string())
    }
}

struct Server {
    url: String,
    agent: Agent,
    root: PathBuf,
    outside: PathBuf,
    _runtime: Runtime,
    _dir: TempDir,
}

fn bytes(length: usize, salt: usize) -> Vec<u8> {
    (0..length).map(|i| ((i + salt) % 251) as u8).collect()
}

fn track(pid: &str, location: &Path) -> RawTrack {
    RawTrack {
        pid: pid.to_string(),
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
        location: Some(location.display().to_string()),
    }
}

fn list(pid: &str, tracks: Vec<RawTrack>) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_string(),
        name: "List".to_string(),
        tracks,
    }
}

// A server that has already read its playlist.
fn serve() -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("media");
    std::fs::create_dir(&root).expect("root");
    let outside = dir.path().join("outside.mp3");
    std::fs::write(&outside, b"outside secret").expect("outside");
    let one = root.join("one.mp3");
    std::fs::write(&one, bytes(LENGTH, 0)).expect("one");
    let other = root.join("other.mp3");
    std::fs::write(&other, b"other").expect("other");
    let big = root.join("big.mp3");
    std::fs::File::create(&big)
        .and_then(|file| file.set_len(GIGABYTE))
        .expect("big");
    let library = FakeLibrary::new(vec![
        list(
            "AAAAAAAAAAAAAAAA",
            vec![
                track("1111111111111111", &one),
                track("2222222222222222", &big),
            ],
        ),
        list("CCCCCCCCCCCCCCCC", vec![track("5555555555555555", &other)]),
    ]);
    let media = RootConfig {
        path: root.clone(),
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
        roots: vec![media.clone()],
    };
    let roots = Arc::new(Roots::new(vec![media], Box::new(Fake)));
    let source = Source::new(
        Box::new(library),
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
    let server = Server {
        url,
        agent,
        root,
        outside,
        _runtime: runtime,
        _dir: dir,
    };
    let got = frame(&read(server.post("getPlaylists", None, &[])).2);
    assert_eq!(got["status"], "ok", "{got}");
    server
}

impl Server {
    fn post(&self, method: &str, id: Option<&str>, headers: &[(&str, &str)]) -> Response<Body> {
        let mut request = self.agent.post(&format!("{}/rest/{method}", self.url));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut form = vec![("apiKey", KEY)];
        if let Some(id) = id {
            form.push(("id", id));
        }
        request.send_form(form).expect("reply")
    }

    fn get(&self, id: &str, headers: &[(&str, &str)]) -> Response<Body> {
        let url = format!("{}/rest/download", self.url);
        let mut request = self.agent.get(&url).query("apiKey", KEY).query("id", id);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.call().expect("reply")
    }

    fn download(&self, id: &str, headers: &[(&str, &str)]) -> (u16, Head, Vec<u8>) {
        read(self.post("download", Some(id), headers))
    }
}

struct Head(ureq::http::HeaderMap);

impl Head {
    fn get(&self, name: &str) -> &str {
        self.0
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    }
}

fn read(mut response: Response<Body>) -> (u16, Head, Vec<u8>) {
    let status = response.status().as_u16();
    let head = Head(response.headers().clone());
    let body = response.body_mut().read_to_vec().expect("body");
    (status, head, body)
}

fn frame(body: &[u8]) -> Value {
    let mut reply: Value = serde_json::from_slice(body).unwrap_or_default();
    reply["subsonic-response"].take()
}

fn quoted_rev(server: &Server) -> String {
    let got = frame(&read(server.post("getSong", Some(ONE), &[])).2);
    format!(
        "\"{}\"",
        got["song"]["ponticelloRev"].as_str().expect("rev")
    )
}

fn resident_kilobytes() -> u64 {
    let out = Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("rss")
}

fn prints(server: &Server, ids: &str) -> Value {
    let url = format!("{}/rest/ponticelloFingerprints", server.url);
    let form = [("apiKey", KEY), ("ids", ids)];
    frame(&read(server.agent.post(&url).send_form(form).expect("reply")).2)
}

#[test]
fn fingerprints_are_of_the_allowed_songs_and_equal_the_players_own() {
    let server = serve();
    let got = prints(
        &server,
        &format!(r#"["{BIG}","{ONE}","{OTHER}","tr-none"]"#),
    );
    let prints = got["fingerprints"].as_array().expect("a list");
    let ids: Vec<_> = prints.iter().map(|print| &print["id"]).collect();
    assert_eq!(ids, [ONE, BIG], "{got}");
    for (print, name) in prints.iter().zip(["one.mp3", "big.mp3"]) {
        let mut file = std::fs::File::open(server.root.join(name)).expect("open");
        let size = file.metadata().expect("size").len();
        let own = ponticello_proto::fingerprint::fingerprint(&mut file, size).expect("own");
        assert_eq!(print["fingerprint"], own, "{name}");
        let rev = print["rev"].as_str().expect("rev");
        assert!(rev.starts_with(&format!("{size}-")), "{rev}");
    }
}

#[test]
fn a_song_that_is_gone_has_no_fingerprint_and_too_many_are_refused() {
    let server = serve();
    std::fs::remove_file(server.root.join("one.mp3")).expect("remove");
    let got = prints(&server, &format!(r#"["{ONE}"]"#));
    assert_eq!(
        (&got["status"], &got["fingerprints"]),
        (&"ok".into(), &serde_json::json!([]))
    );
    let many = serde_json::to_string(&vec![ONE; 51]).expect("ids");
    assert_eq!(prints(&server, &many)["status"], "failed");
    assert_eq!(prints(&server, "no list")["status"], "failed");
}

#[test]
fn bytes_are_the_same() {
    let server = serve();
    let rev = quoted_rev(&server);
    for (status, head, body) in [server.download(ONE, &[]), read(server.get(ONE, &[]))] {
        assert_eq!(status, 200);
        assert_eq!(head.get("content-length"), "4170");
        assert_eq!(head.get("content-type"), "audio/mpeg");
        assert_eq!(head.get("accept-ranges"), "bytes");
        assert_eq!(head.get("etag"), rev);
        assert!(body == bytes(LENGTH, 0), "{} bytes", body.len());
    }
}

#[test]
fn resume_gives_the_rest() {
    let server = serve();
    let rev = quoted_rev(&server);
    let headers = [("Range", "bytes=1000-"), ("If-Range", rev.as_str())];
    for (status, head, body) in [
        server.download(ONE, &headers),
        read(server.get(ONE, &headers)),
    ] {
        assert_eq!(status, 206);
        assert_eq!(head.get("content-range"), "bytes 1000-4169/4170");
        assert_eq!(head.get("content-length"), "3170");
        assert_eq!(head.get("etag"), rev);
        assert!(body == bytes(LENGTH, 0)[1000..], "{} bytes", body.len());
    }
}

#[test]
fn a_changed_file_is_sent_whole() {
    let server = serve();
    let old = quoted_rev(&server);
    std::fs::write(server.root.join("one.mp3"), bytes(5000, 7)).expect("change");
    let headers = [("Range", "bytes=1000-"), ("If-Range", old.as_str())];
    let (status, head, body) = server.download(ONE, &headers);
    assert_eq!(status, 200);
    assert_eq!(head.get("content-length"), "5000");
    assert!(
        head.get("etag").starts_with("\"5000-"),
        "{}",
        head.get("etag")
    );
    assert!(body == bytes(5000, 7), "{} bytes", body.len());
}

#[test]
fn past_the_end_is_416() {
    let server = serve();
    let (status, head, body) = server.download(ONE, &[("Range", "bytes=4170-")]);
    assert_eq!(status, 416);
    assert_eq!(head.get("content-range"), "bytes */4170");
    assert!(body.is_empty());
}

#[test]
fn a_track_outside_the_playlists_is_70() {
    let server = serve();
    let got = frame(&server.download(OTHER, &[]).2);
    assert_eq!(got["error"]["code"], 70, "{got}");
}

#[test]
fn a_path_as_id_is_70() {
    let server = serve();
    let real = server.root.join("one.mp3").display().to_string();
    for id in ["../../etc/passwd", "/etc/passwd", real.as_str()] {
        let got = frame(&server.download(id, &[]).2);
        assert_eq!(got["error"]["code"], 70, "{id}: {got}");
    }
}

#[test]
fn a_file_swapped_for_a_link_is_refused() {
    let server = serve();
    let one = server.root.join("one.mp3");
    std::fs::remove_file(&one).expect("remove");
    std::os::unix::fs::symlink(&server.outside, &one).expect("link");
    let (status, _, body) = server.download(ONE, &[]);
    assert_eq!(status, 200);
    let got = frame(&body);
    assert_eq!(
        got["status"],
        "failed",
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert!(!String::from_utf8_lossy(&body).contains("outside"), "{got}");
}

#[test]
fn drive_gone_is_an_error_frame() {
    let server = serve();
    std::fs::remove_dir_all(&server.root).expect("remove the root");
    let (status, head, body) = server.download(ONE, &[]);
    assert_eq!(status, 200);
    assert_eq!(head.get("content-type"), "application/json");
    let got = frame(&body);
    assert_eq!(got["error"]["code"], 0, "{got}");
    assert!(!String::from_utf8_lossy(&body).contains("media/"), "{got}");
}

#[test]
fn no_key_no_bytes() {
    let server = serve();
    let url = format!("{}/rest/download", server.url);
    let response = server
        .agent
        .post(&url)
        .header("Range", "bytes=1000-")
        .send_form([("id", ONE)])
        .expect("reply");
    let (status, head, body) = read(response);
    assert_eq!(status, 200);
    assert_eq!(head.get("content-type"), "application/json");
    assert_eq!(frame(&body)["error"]["code"], 10);
}

#[test]
fn a_big_file_is_streamed() {
    let server = serve();
    let before = resident_kilobytes();
    let mut response = server.post("download", Some(BIG), &[]);
    assert_eq!(response.status().as_u16(), 200);
    let length = response.headers().get("content-length");
    assert_eq!(length.and_then(|v| v.to_str().ok()), Some("1073741824"));
    let mut first = vec![1; 64 * 1024];
    let got = response.body_mut().as_reader().read_exact(&mut first);
    assert!(got.is_ok(), "{got:?}");
    assert!(first.iter().all(|&byte| byte == 0));
    // A server that reads the file whole holds a gigabyte by now.
    let grown = resident_kilobytes().saturating_sub(before);
    assert!(grown < 512 * 1024, "grew by {grown} KB");
    drop(response);
    let ping = frame(&read(server.post("ping", None, &[])).2);
    assert_eq!(ping["status"], "ok", "{ping}");
}
