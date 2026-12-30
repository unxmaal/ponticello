use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Once};
use std::thread;
use std::time::Duration;

use ponticello_bridge::pairing::Pairing;
use ponticello_proto::stars::Star;
use serde_json::{json, Value};
use tempfile::TempDir;
use ureq::config::IpFamily;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

const BIN: &str = env!("CARGO_BIN_EXE_ponticello-bridge");
const UUID: &str = "11111111-2222-3333-4444-555555555555";
const PID: &str = "A000000000000000";
const DEADLINE: Duration = Duration::from_secs(30);

struct Mac {
    _dir: TempDir,
    base: PathBuf,
    state: PathBuf,
    osascript: PathBuf,
    log: PathBuf,
}

// A temporary home with a stand-in for osascript that logs its arguments.
fn mac() -> Mac {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let root = base.join("music");
    let osascript = base.join("osascript");
    let log = base.join("calls");
    fs::create_dir(&root).unwrap();
    let file = root.join("one.mp3");
    fs::write(&file, b"sound").unwrap();
    let list = json!({"pid": "AAAAAAAAAAAAAAAA", "name": "Y2 Sync", "files": {PID: file},
        "tracks": {"pid": [PID], "name": ["One"], "artist": [""], "album": [""],
        "albumArtist": [""], "track": [1], "disc": [1], "seconds": [200.0], "size": [5],
        "kind": [""], "class": ["fileTrack"]}});
    let body = format!(
        "#!/bin/sh\ncat >/dev/null\nshift 3\necho \"$*\" >>'{log}'\ncase \"$1\" in\n\
         list) echo '[[\"AAAAAAAAAAAAAAAA\",\"Y2 Sync\"]]';;\n\
         playlist) cat <<'END'\n{list}\nEND\n;;\n\
         read) echo '{{\"pid\":[\"{PID}\"],\"rating\":[60]}}';;\n\
         set) echo '[\"{PID}\"]';;\n\
         *) exit 1;;\nesac\n",
        log = log.display(),
    );
    fs::write(&osascript, body).unwrap();
    fs::set_permissions(&osascript, fs::Permissions::from_mode(0o755)).unwrap();
    let mac = Mac {
        _dir: dir,
        base,
        state,
        osascript,
        log,
    };
    let output = mac
        .with_stand_ins("setup")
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
    fn with_stand_ins(&self, what: &str) -> Command {
        let mut command = Command::new(BIN);
        // So that a lost --state cannot reach the real folder.
        command
            .env("HOME", &self.base)
            .arg(what)
            .arg("--state")
            .arg(&self.state)
            .arg("--osascript")
            .arg(&self.osascript)
            .args(["--volume-uuid", UUID]);
        command
    }

    fn serve(&self) -> Running {
        let mut child = self
            .with_stand_ins("serve")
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
        let errors = fs::read_to_string(self.base.join("errors")).unwrap();
        assert_eq!(before, "listening on 127.0.0.1", "{errors}");
        server.port = port.parse().unwrap();
        server
    }

    fn pairing(&self) -> Pairing {
        serde_json::from_slice(&fs::read(self.state.join("pairing.json")).unwrap()).unwrap()
    }

    fn config(&self) -> String {
        fs::read_to_string(self.state.join("config.toml")).unwrap()
    }

    // At the top: a line at the end would belong to the last root.
    fn turn_writing_on(&self) {
        let text = format!("write_stars = true\n{}", self.config());
        fs::write(self.state.join("config.toml"), text).unwrap();
    }

    // Reads the playlists as a sync does, then sends one star changed on the player.
    fn send_star(&self, server: &Running) -> Value {
        let reply = self.ask(server, "getPlaylists", &[]);
        assert_eq!(reply["status"], "ok", "{reply}");
        let star = Star {
            track: self.track(),
            rating: 100,
            mac: 60,
        };
        let text = serde_json::to_string(&[star]).unwrap();
        let mut reply = self.ask(server, "ponticelloStars", &[("stars", &text)]);
        assert_eq!(reply["status"], "ok", "{reply}");
        reply["stars"].take()
    }

    fn track(&self) -> String {
        format!("tr-{}-{PID}", self.pairing().instance)
    }

    fn ask(&self, server: &Running, method: &str, form: &[(&str, &str)]) -> Value {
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
        let body = agent
            .post(format!("https://127.0.0.1:{}/rest/{method}", server.port))
            .send_form(fields)
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        let mut reply: Value = serde_json::from_str(&body).unwrap();
        reply["subsonic-response"].take()
    }

    fn calls(&self, command: &str) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap()
            .lines()
            .filter(|line| line.split(' ').next() == Some(command))
            .map(str::to_owned)
            .collect()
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
fn off_by_default() {
    let mac = mac();
    assert!(!mac.config().contains("write_stars"), "{}", mac.config());
    let server = mac.serve();
    assert_eq!(
        mac.send_star(&server),
        json!({"given": [], "written": 0, "waiting": 1})
    );
    assert_eq!(mac.calls("read").len(), 1);
    assert_eq!(mac.calls("set"), Vec::<String>::new());
}

#[test]
fn on_when_configured() {
    let mac = mac();
    mac.turn_writing_on();
    let server = mac.serve();
    assert_eq!(
        mac.send_star(&server),
        json!({"given": [{"track": mac.track(), "rating": 100}], "written": 1, "waiting": 0})
    );
    assert_eq!(mac.calls("set"), [format!("set {PID} 60 100")]);
}

#[test]
fn doctor_counts_the_waiting() {
    let mac = mac();
    let server = mac.serve();
    mac.send_star(&server);
    drop(server);
    let printed = code(&mac.with_stand_ins("doctor").output().unwrap(), 0);
    let lines: Vec<&str> = printed
        .lines()
        .filter(|line| line.starts_with("stars: "))
        .collect();
    assert_eq!(lines, ["stars: 1 waiting, writing off"], "{printed}");
}
