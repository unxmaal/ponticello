use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Once};
use std::thread;
use std::time::Duration;

use ponticello_bridge::pairing::Pairing;
use serde_json::{json, Value};
use tempfile::TempDir;
use ureq::config::IpFamily;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

const BIN: &str = env!("CARGO_BIN_EXE_ponticello-bridge");
const UUID: &str = "11111111-2222-3333-4444-555555555555";
const PID: &str = "A000000000000000";
const DEADLINE: Duration = Duration::from_secs(30);
// The smallest the bridge takes for a JPEG: its start and its end.
const JPEG: [u8; 4] = [0xff, 0xd8, 0xff, 0xd9];

struct Mac {
    _dir: TempDir,
    base: PathBuf,
    state: PathBuf,
}

fn program(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

// A temporary home with stand-ins for osascript, sips and open.
fn mac() -> Mac {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let root = base.join("music");
    fs::create_dir(&root).unwrap();
    let file = root.join("one.mp3");
    fs::write(&file, b"sound").unwrap();
    fs::write(base.join("made.jpg"), JPEG).unwrap();
    let list = json!({"pid": "AAAAAAAAAAAAAAAA", "name": "Y2 Sync", "files": {PID: file},
        "tracks": {"pid": [PID], "name": ["One"], "artist": [""], "album": [""],
        "albumArtist": [""], "track": [1], "disc": [1], "seconds": [200.0], "size": [5],
        "kind": [""], "class": ["fileTrack"]}});
    // Two pictures and a video.
    let album = json!({"id": "A1", "name": "Y2", "items": {"id": ["P1", "P2", "V1"],
        "filename": ["IMG_1.JPG", "two.png", "clip.MOV"], "taken": [0, 0, 0],
        "width": [10, 10, 10], "height": [10, 10, 10], "size": [1, 2, 3]}});
    let at = base.display();
    program(
        &base.join("osascript"),
        &format!(
            "cat >/dev/null\nshift 3\necho \"$*\" >>'{at}/calls'\n\
             if [ -e '{at}/broken' ]; then echo \"boom {at}/IMG_1.JPG\" >&2; exit 1; fi\n\
             case \"$1\" in\n\
             list) echo '[[\"AAAAAAAAAAAAAAAA\",\"Y2 Sync\"]]';;\n\
             playlist) cat <<'END'\n{list}\nEND\n;;\n\
             albums) echo '[[\"A1\",\"Y2\",3],[\"B2\",\"Ärzte\",0]]';;\n\
             album) cat <<'END'\n{album}\nEND\n;;\n\
             export) printf picture >\"$3/given.jpeg\"; echo '{{}}';;\n\
             *) exit 1;;\nesac"
        ),
    );
    program(
        &base.join("sips"),
        &format!(
            "if [ \"$1\" = -g ]; then printf '  pixelWidth: 10\\n  pixelHeight: 10\\n'; exit 0; fi\n\
             for out; do :; done\ncp '{at}/made.jpg' \"$out\""
        ),
    );
    program(&base.join("open"), "exit 0");
    let mac = Mac {
        _dir: dir,
        base,
        state,
    };
    let output = mac
        .command("setup")
        .arg("--state")
        .arg(&mac.state)
        .args(["--volume-uuid", UUID])
        .args(["--playlist", "Y2 Sync"])
        .args(["--listen", "127.0.0.1:0", "--name", "127.0.0.1"])
        .arg("--root")
        .arg(&root)
        .output()
        .unwrap();
    code(&output, 0);
    mac
}

impl Mac {
    fn command(&self, what: &str) -> Command {
        let mut command = Command::new(BIN);
        // So that a lost --state cannot reach the real folder.
        command
            .env("HOME", &self.base)
            .arg(what)
            .arg("--osascript")
            .arg(self.base.join("osascript"));
        command
    }

    // With all three stand-ins, so that nothing of this Mac is run.
    fn with_stand_ins(&self, what: &str) -> Command {
        let mut command = self.command(what);
        command
            .arg("--sips")
            .arg(self.base.join("sips"))
            .arg("--open")
            .arg(self.base.join("open"));
        command
    }

    fn run(&self, what: &str) -> Command {
        let mut command = self.with_stand_ins(what);
        command
            .arg("--state")
            .arg(&self.state)
            .args(["--volume-uuid", UUID]);
        command
    }

    fn serve(&self) -> Running {
        let mut child = self
            .run("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(File::create(self.base.join("errors")).unwrap())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Running {
            child,
            lines,
            port: 0,
        };
        let line = server.lines.recv_timeout(DEADLINE).unwrap_or_default();
        let (before, port) = line.rsplit_once(':').unwrap_or_default();
        let errors = self.errors();
        assert_eq!(before, "listening on 127.0.0.1", "{errors}");
        server.port = port.parse().unwrap();
        server
    }

    fn errors(&self) -> String {
        fs::read_to_string(self.base.join("errors")).unwrap()
    }

    fn pairing(&self) -> Pairing {
        serde_json::from_slice(&fs::read(self.state.join("pairing.json")).unwrap()).unwrap()
    }

    fn config(&self) -> String {
        fs::read_to_string(self.state.join("config.toml")).unwrap()
    }

    // At the top: a line at the end would belong to the last root.
    fn choose_an_album(&self) {
        let text = format!("photo_albums = [\"A1\"]\n{}", self.config());
        fs::write(self.state.join("config.toml"), text).unwrap();
    }

    fn post(&self, server: &Running, method: &str, form: &[(&str, &str)]) -> Vec<u8> {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            provider.install_default().unwrap();
        });
        let pairing = self.pairing();
        let ca = Certificate::from_pem(pairing.ca_pem.as_bytes()).unwrap();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::Specific(Arc::new(vec![ca])))
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .ip_family(IpFamily::Ipv4Only)
            .timeout_global(Some(DEADLINE))
            .build()
            .into();
        let mut fields = vec![("apiKey", pairing.api_key.as_str())];
        fields.extend_from_slice(form);
        agent
            .post(format!("https://127.0.0.1:{}/rest/{method}", server.port))
            .send_form(fields)
            .unwrap()
            .body_mut()
            .read_to_vec()
            .unwrap()
    }

    fn photos(&self, server: &Running) -> Value {
        let body = self.post(server, "ponticelloPhotos", &[]);
        let mut reply: Value = serde_json::from_slice(&body).unwrap();
        reply["subsonic-response"].take()
    }

    // The commands osascript was given, without their arguments.
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.base.join("calls"))
            .unwrap()
            .lines()
            .filter_map(|line| line.split(' ').next())
            .map(str::to_owned)
            .collect()
    }

    fn photo_calls(&self) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|call| ["albums", "album", "export"].contains(&call.as_str()));
        calls
    }
}

// A process of ours; it is stopped when this is dropped, also by a failing test.
struct Running {
    child: Child,
    lines: Receiver<String>,
    port: u16,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn code(output: &Output, code: i32) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn configured_albums_are_served() {
    let mac = mac();
    mac.choose_an_album();
    let server = mac.serve();
    let got = mac.photos(&server);
    assert_eq!(got["status"], "ok", "{got}");
    let album = &got["photos"]["albums"][0];
    assert_eq!(album["name"], "Y2", "{got}");
    let names: Vec<&Value> = album["photos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|photo| &photo["name"])
        .collect();
    assert_eq!(names, ["IMG_1.JPG", "two.png"]);
    let id = album["photos"][0]["id"].as_str().unwrap();
    assert!(
        id.starts_with(&format!("ph-{}-", mac.pairing().instance)),
        "{id}"
    );
    assert_eq!(mac.post(&server, "download", &[("id", id)]), JPEG);
    let folder = fs::metadata(mac.state.join("photos")).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    // What Photos says when it fails can name a picture; the log must not.
    fs::write(mac.base.join("broken"), "").unwrap();
    let got = mac.photos(&server);
    assert_eq!(got["error"]["code"], 0, "{got}");
    let errors = mac.errors();
    assert!(
        errors.contains("cannot read the photos: Failed\n"),
        "{errors}"
    );
    assert!(!errors.contains("IMG_1"), "{errors}");
    assert!(!errors.contains(mac.base.to_str().unwrap()), "{errors}");
}

#[test]
fn a_config_without_albums_still_loads() {
    let mac = mac();
    let config = mac.config();
    assert!(!config.contains("photo_albums"), "{config}");
    let server = mac.serve();
    let got = mac.photos(&server);
    assert_eq!(
        got["photos"],
        json!({"albums": [], "pending": 0, "failed": []}),
        "{got}"
    );
    drop(server);
    code(&mac.run("doctor").output().unwrap(), 0);
    assert_eq!(mac.photo_calls(), Vec::<String>::new());
    assert!(!mac.state.join("photos").exists());
    assert_eq!(mac.config(), config);
}

#[test]
fn albums_are_printed() {
    let mac = mac();
    let printed = code(&mac.with_stand_ins("albums").output().unwrap(), 0);
    assert_eq!(printed, "A1\tY2\nB2\tÄrzte\n");
}

#[test]
fn doctor_tells_of_photos() {
    let mac = mac();
    mac.choose_an_album();
    // What an export of a running bridge would have there.
    let export = mac.state.join("photos/export-1-0");
    fs::create_dir_all(&export).unwrap();
    let printed = code(&mac.run("doctor").output().unwrap(), 0);
    let lines: Vec<&str> = printed
        .lines()
        .filter(|line| line.starts_with("photos: "))
        .collect();
    assert_eq!(lines, ["photos: Y2, 2 pictures"], "{printed}");
    assert_eq!(mac.photo_calls(), ["album"]);
    assert!(export.is_dir());

    fs::write(mac.base.join("broken"), "").unwrap();
    let output = mac.run("doctor").output().unwrap();
    let printed = code(&output, 1);
    let lines: Vec<&str> = printed
        .lines()
        .filter(|line| line.starts_with("photos: "))
        .collect();
    assert_eq!(lines, ["photos: Photos does not answer"], "{printed}");
}
