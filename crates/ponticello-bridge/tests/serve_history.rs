use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Once};
use std::thread;
use std::time::{Duration, Instant};

use ponticello_bridge::config::parse_config;
use ponticello_bridge::ledger::Ledger;
use ponticello_bridge::pairing::Pairing;
use ponticello_proto::listen::{End, Listen};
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
fn mac(extra: &[&str]) -> Mac {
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
    let written = base.join("written").display().to_string();
    let body = format!(
        "#!/bin/sh\ncat >/dev/null\nshift 3\necho \"$*\" >>'{log}'\ncase \"$1\" in\n\
         list) echo '[[\"AAAAAAAAAAAAAAAA\",\"Y2 Sync\"]]';;\n\
         playlist) cat <<'END'\n{list}\nEND\n;;\n\
         facts) if [ -f '{written}' ]; then read count at <'{written}'; else count=0; at=null; fi\n\
         echo \"{{\\\"{PID}\\\":{{\\\"plays\\\":$count,\\\"lastPlay\\\":$at,\\\"skips\\\":0,\\\"lastSkip\\\":null}}}}\";;\n\
         set) echo \"$4 $5\" >'{written}';;\n\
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
        .args(extra)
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

    fn write_history(&self) -> bool {
        let text = fs::read_to_string(self.state.join("config.toml")).unwrap();
        parse_config(&text).unwrap().write_history
    }

    fn listen(&self) -> Listen {
        Listen {
            id: "1".repeat(32),
            track: format!("tr-{}-{PID}", self.pairing().instance),
            started: 1000,
            ended: 1200,
            duration_ms: 200_000,
            left_at_ms: 200_000,
            end: End::Finished,
        }
    }

    fn send_listen(&self, server: &Running) {
        let listen = self.listen();
        let text = serde_json::to_string(&[&listen]).unwrap();
        let reply = self.ask(server, "ponticelloListens", &[("listens", &text)]);
        assert_eq!(reply["listens"]["stored"], json!([listen.id]), "{reply}");
    }

    fn refresh(&self, server: &Running) {
        let reply = self.ask(server, "getPlaylists", &[]);
        assert_eq!(reply["status"], "ok", "{reply}");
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

    fn doctor_history(&self) -> String {
        let printed = code(&self.with_stand_ins("doctor").output().unwrap(), 0);
        let lines: Vec<&str> = printed
            .lines()
            .filter(|line| line.starts_with("history: "))
            .collect();
        assert_eq!(lines.len(), 1, "{printed}");
        lines[0].to_owned()
    }

    fn pending(&self) -> Vec<Listen> {
        let ledger = Ledger::open(&self.state.join("ledger.db"), &self.pairing().instance);
        ledger.unwrap().pending().unwrap()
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
fn setup_leaves_writing_off() {
    assert!(!mac(&[]).write_history());
    assert!(mac(&["--write-history"]).write_history());
}

#[test]
fn serve_keeps_listens() {
    let mac = mac(&[]);
    let server = mac.serve();
    mac.send_listen(&server);
    drop(server);
    let server = mac.serve();
    mac.refresh(&server);
    drop(server);
    assert_eq!(mac.pending(), [mac.listen()]);
    assert_eq!(
        mac.doctor_history(),
        "history: 1 waiting, 0 in doubt, writing off"
    );
}

#[test]
fn writing_off_never_calls_set() {
    let mac = mac(&[]);
    for _ in 0..2 {
        let server = mac.serve();
        mac.send_listen(&server);
        mac.refresh(&server);
    }
    assert!(!mac.calls("playlist").is_empty());
    assert_eq!(mac.calls("set"), Vec::<String>::new());
}

#[test]
fn writing_on_calls_set() {
    let mac = mac(&["--write-history"]);
    let server = mac.serve();
    mac.send_listen(&server);
    let asked = Instant::now();
    mac.refresh(&server);
    assert!(asked.elapsed() >= Duration::from_secs(5));
    drop(server);
    let server = mac.serve();
    mac.refresh(&server);
    assert_eq!(mac.calls("set"), [format!("set {PID} play 1 1200")]);
}

#[test]
fn doctor_counts_them() {
    for (extra, writing) in [(&[][..], "off"), (&["--write-history"][..], "on")] {
        let mac = mac(extra);
        let ledger = Ledger::open(&mac.state.join("ledger.db"), &mac.pairing().instance).unwrap();
        ledger.add(&[mac.listen()]).unwrap();
        drop(ledger);
        assert_eq!(
            mac.doctor_history(),
            format!("history: 1 waiting, 0 in doubt, writing {writing}")
        );
        assert_eq!(mac.calls("set"), Vec::<String>::new());
    }
}
