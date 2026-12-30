use ponticello_bridge::config::{Config, RootConfig};
use ponticello_bridge::gallery::Gallery;
use ponticello_bridge::library::LibraryError;
use ponticello_bridge::photobook::{Item, PhotoBook, RawAlbum};
use ponticello_bridge::roots::{RootError, Roots};
use ponticello_bridge::routes::{router, App};
use ponticello_bridge::source::Source;
use ponticello_bridge::volumes::Volumes;
use ponticello_proto::hex::sha256_hex;
use ponticello_proto::photos::photo_id;
use ponticello_testkit::fake_library::FakeLibrary;
use serde_json::{json, Value};
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use ureq::http::Response;
use ureq::{Agent, Body};

const KEY: &str = "the-right-key";
const INSTANCE: &str = "0a1b2c3d";
const PICTURE: &[u8] = b"the bytes of one picture";

struct Fake;

impl Volumes for Fake {
    fn uuid(&self, _path: &Path) -> Result<String, RootError> {
        Ok("11111111-2222-3333-4444-555555555555".to_string())
    }
}

#[derive(Default)]
struct Asked {
    calls: usize,
    fail: Option<String>,
}

#[derive(Clone, Default)]
struct Book(Arc<Mutex<Asked>>);

impl Book {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().expect("book")
    }

    fn call(&self) -> Result<(), LibraryError> {
        let mut asked = self.asked();
        asked.calls += 1;
        match &asked.fail {
            Some(why) => Err(LibraryError::Failed(why.clone())),
            None => Ok(()),
        }
    }
}

impl PhotoBook for Book {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.call()?;
        Ok(vec![("A1".to_string(), "Y2".to_string())])
    }

    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError> {
        self.call()?;
        Ok(RawAlbum {
            id: id.to_string(),
            name: "Y2".to_string(),
            items: vec![Item {
                id: "P1".to_string(),
                filename: "IMG_1.JPG".to_string(),
                taken: 0,
                width: 10,
                height: 10,
                size: 100,
            }],
        })
    }

    fn export(&self, _item: &str, folder: &Path) -> Result<PathBuf, LibraryError> {
        self.call()?;
        let made = folder.join("export-test.jpg");
        fs::write(&made, PICTURE).expect("picture");
        Ok(made)
    }
}

struct Server {
    url: String,
    agent: Agent,
    book: Book,
    dir: TempDir,
    _runtime: Runtime,
}

fn serve(with_gallery: bool) -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    let media = RootConfig {
        path: dir.path().to_path_buf(),
        volume_uuid: "11111111-2222-3333-4444-555555555555".to_string(),
    };
    let config = Config {
        instance: INSTANCE.to_string(),
        listen: "127.0.0.1:4747".to_string(),
        names: Vec::new(),
        playlists: vec!["AAAAAAAAAAAAAAAA".to_string()],
        api_key_sha256: sha256_hex(KEY.as_bytes()),
        launch_music: false,
        write_history: false,
        write_stars: false,
        photo_albums: vec!["A1".to_string()],
        roots: vec![media.clone()],
    };
    let roots = Arc::new(Roots::new(vec![media], Box::new(Fake)));
    let source = Source::new(
        Box::new(FakeLibrary::new(Vec::new())),
        roots.clone(),
        &config,
        dir.path().join("snapshot.json"),
        Box::new(|| 1_000),
    );
    let book = Book::default();
    let gallery = with_gallery.then(|| {
        Gallery::new(
            Box::new(book.clone()),
            config.photo_albums.clone(),
            INSTANCE,
            dir.path().join("photos"),
            Box::new(|| 1_000),
        )
    });
    let app = router(Arc::new(App {
        source,
        roots,
        config,
        gallery,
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
    Server {
        url,
        agent,
        book,
        dir,
        _runtime: runtime,
    }
}

fn frame(mut response: Response<Body>) -> Value {
    let text = response.body_mut().read_to_string().expect("body");
    let mut reply: Value = serde_json::from_str(&text).unwrap_or_default();
    reply["subsonic-response"].take()
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> &'a str {
    response
        .headers()
        .get(name)
        .map_or("", |value| value.to_str().expect("header"))
}

fn id() -> String {
    photo_id(INSTANCE, "P1", "IMG_1.JPG", 0, 10, 10, 100)
}

impl Server {
    fn post(&self, method: &str, form: &[(&str, &str)]) -> Response<Body> {
        self.agent
            .post(format!("{}/rest/{method}", self.url))
            .send_form(form.iter().copied())
            .expect("reply")
    }

    fn photos(&self) -> Value {
        frame(self.post("ponticelloPhotos", &[("apiKey", KEY)]))
    }

    fn download(&self, id: &str, headers: &[(&str, &str)]) -> Response<Body> {
        let mut request = self.agent.post(format!("{}/rest/download", self.url));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request
            .send_form([("apiKey", KEY), ("id", id)])
            .expect("reply")
    }

    // The file the gallery made, as its size and time say it.
    fn rev(&self) -> String {
        let hex = id().rsplit('-').next().expect("hex").to_string();
        let file = self.dir.path().join("photos").join(format!("{hex}.jpg"));
        let meta = fs::metadata(file).expect("made");
        format!("{}-{}", meta.len(), meta.mtime())
    }

    // The control of a refusal: the same server answers when asked as it should be.
    fn answers(&self) {
        let got = self.photos();
        assert_eq!(got["status"], "ok", "{got}");
    }
}

#[test]
fn photos_are_listed() {
    let server = serve(true);
    let got = server.photos();
    assert_eq!(got["status"], "ok", "{got}");
    let photo = json!({"id": id(), "name": "IMG_1.JPG", "taken": "",
        "size": PICTURE.len(), "rev": server.rev()});
    assert_eq!(
        got["photos"],
        json!({"albums": [{"id": "A1", "name": "Y2", "photos": [photo]}],
            "pending": 0, "failed": []})
    );
    let view = frame(server.post("ponticelloPhotos.view", &[("apiKey", KEY)]));
    assert_eq!(view["photos"], got["photos"], "{view}");
}

#[test]
fn get_is_refused() {
    let server = serve(true);
    for method in ["ponticelloPhotos", "ponticelloPhotos.view"] {
        let response = server
            .agent
            .get(format!("{}/rest/{method}", server.url))
            .query("apiKey", KEY)
            .call()
            .expect("reply");
        let got = frame(response);
        assert_eq!(got["error"]["code"], 0, "{got}");
    }
    assert_eq!(server.book.asked().calls, 0);
    server.answers();
}

#[test]
fn the_key_comes_first() {
    let server = serve(true);
    let wrong = [("apiKey", "wrong")];
    let got = frame(server.post("ponticelloPhotos", &wrong));
    assert_eq!(got["error"]["code"], 44, "{got}");
    let got = frame(server.post("download", &[("apiKey", "wrong"), ("id", &id())]));
    assert_eq!(got["error"]["code"], 44, "{got}");
    assert_eq!(server.book.asked().calls, 0);
    server.answers();
    assert!(server.book.asked().calls > 0);
    // Also once the picture is there to be had.
    let got = frame(server.post("download", &[("apiKey", "wrong"), ("id", &id())]));
    assert_eq!(got["error"]["code"], 44, "{got}");
}

#[test]
fn a_photo_is_downloaded() {
    let server = serve(true);
    server.answers();
    let mut response = server.download(&id(), &[]);
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(header(&response, "content-type"), "image/jpeg");
    assert_eq!(header(&response, "etag"), format!("\"{}\"", server.rev()));
    let body = response.body_mut().read_to_vec().expect("body");
    assert_eq!(body, PICTURE);
}

#[test]
fn a_range_works() {
    let server = serve(true);
    server.answers();
    let etag = format!("\"{}\"", server.rev());
    let mut response = server.download(&id(), &[("Range", "bytes=2-"), ("If-Range", &etag)]);
    assert_eq!(response.status().as_u16(), 206);
    let size = PICTURE.len();
    assert_eq!(
        header(&response, "content-range"),
        format!("bytes 2-{}/{size}", size - 1)
    );
    let body = response.body_mut().read_to_vec().expect("body");
    assert_eq!(body, &PICTURE[2..]);
}

#[test]
fn a_strange_photo_is_not_found() {
    let server = serve(true);
    server.answers();
    assert_eq!(server.download(&id(), &[]).status().as_u16(), 200);
    assert_eq!(
        header(&server.download(&id(), &[]), "content-type"),
        "image/jpeg"
    );
    fs::write(server.dir.path().join("secret.jpg"), "secret").expect("file");
    let other = format!("ph-{INSTANCE}-0000000000000000");
    for strange in [other.as_str(), "ph-../secret", "ph-"] {
        let got = frame(server.download(strange, &[]));
        assert_eq!(got["error"]["code"], 70, "{strange}: {got}");
    }
}

#[test]
fn a_failing_book_is_an_error() {
    let server = serve(true);
    server.answers();
    let folder = server.dir.path().display().to_string();
    server.book.asked().fail = Some(format!("cannot read {folder}/IMG_1.JPG"));
    let got = server.photos();
    assert_eq!(got["error"]["code"], 0, "{got}");
    assert_eq!(
        got["error"]["message"], "the photos cannot be read",
        "{got}"
    );
    assert!(!got.to_string().contains(&folder), "{got}");
    assert!(!got.to_string().contains("IMG_1"), "{got}");
}

#[test]
fn without_photos_there_are_none() {
    let server = serve(false);
    let got = server.photos();
    assert_eq!(got["status"], "ok", "{got}");
    assert_eq!(
        got["photos"],
        json!({"albums": [], "pending": 0, "failed": []})
    );
    let got = frame(server.download(&id(), &[]));
    assert_eq!(got["error"]["code"], 70, "{got}");
    assert_eq!(server.book.asked().calls, 0);
}
