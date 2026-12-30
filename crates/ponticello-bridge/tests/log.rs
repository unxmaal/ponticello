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
const LISTS: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"]]"#;
const DEADLINE: Duration = Duration::from_secs(30);

struct Mac {
    _dir: TempDir,
    base: PathBuf,
    state: PathBuf,
    root: PathBuf,
    osascript: PathBuf,
}

// A playlist with no tracks, as music.js prints it.
fn playlist(pid: &str, name: &str) -> String {
    json!({"pid": pid, "name": name, "files": {}, "tracks": {
        "pid": [], "name": [], "artist": [], "album": [], "albumArtist": [],
        "track": [], "disc": [], "seconds": [], "size": [], "kind": [], "class": [],
    }})
    .to_string()
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\ncat >/dev/null\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

// A temporary home with a stand-in for osascript, set up with port 0.
fn mac() -> Mac {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let root = base.join("music");
    let osascript = base.join("osascript");
    fs::create_dir(&root).unwrap();
    let first = playlist("AAAAAAAAAAAAAAAA", "Y2 Sync");
    let body = format!(
        "case \"$4 $5\" in\n\
         'list ') cat <<'END'\n{LISTS}\nEND\n;;\n\
         'playlist AAAAAAAAAAAAAAAA') cat <<'END'\n{first}\nEND\n;;\n\
         *) exit 1;;\nesac"
    );
    script(&osascript, &body);
    let mac = Mac {
        _dir: dir,
        base,
        state,
        root,
        osascript,
    };
    let output = mac
        .command("setup")
        .args(["--playlist", "Y2 Sync"])
        .args(["--listen", "127.0.0.1:0", "--name", "127.0.0.1"])
        .arg("--root")
        .arg(&mac.root)
        .arg("--state")
        .arg(&mac.state)
        .arg("--osascript")
        .arg(&mac.osascript)
        .args(["--volume-uuid", UUID])
        .output()
        .unwrap();
    code(&output, 0);
    mac
}

impl Mac {
    fn command(&self, what: &str) -> Command {
        let mut command = Command::new(BIN);
        // So that a lost --state cannot reach the real folder.
        command.env("HOME", &self.base).arg(what);
        command
    }

    fn serve(&self) -> Running {
        let mut command = self.command("serve");
        command
            .arg("--state")
            .arg(&self.state)
            .arg("--osascript")
            .arg(&self.osascript)
            .args(["--volume-uuid", UUID]);
        start(&mut command, &self.base)
    }

    fn pairing(&self) -> Pairing {
        serde_json::from_slice(&fs::read(self.state.join("pairing.json")).unwrap()).unwrap()
    }
}

// A process of ours; it is stopped when this is dropped, also by a failing test.
struct Running {
    child: Child,
    lines: Receiver<String>,
    printed: String,
    errors: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(command: &mut Command, base: &Path) -> Running {
    let errors = tempfile::NamedTempFile::new_in(base)
        .unwrap()
        .into_temp_path()
        .keep()
        .unwrap();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(File::create(&errors).unwrap())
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
    Running {
        child,
        lines,
        printed: String::new(),
        errors,
    }
}

impl Running {
    fn errors(&self) -> String {
        fs::read_to_string(&self.errors).unwrap()
    }

    fn port(&mut self) -> u16 {
        let line = self.lines.recv_timeout(DEADLINE).unwrap_or_default();
        self.printed.push_str(&line);
        let (before, port) = line.rsplit_once(':').unwrap_or_default();
        assert_eq!(before, "listening on 127.0.0.1", "{}", self.errors());
        port.parse().unwrap()
    }

    // Everything it printed, after it is stopped.
    fn stop(mut self) -> String {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        while let Ok(line) = self.lines.recv_timeout(DEADLINE) {
            self.printed.push_str(&line);
        }
        format!("{}{}", self.printed, self.errors())
    }
}

fn agent(pairing: &Pairing) -> ureq::Agent {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        provider.install_default().unwrap();
    });
    let ca = Certificate::from_pem(pairing.ca_pem.as_bytes()).unwrap();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(vec![ca])))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .ip_family(IpFamily::Ipv4Only)
        .timeout_global(Some(DEADLINE))
        .build()
        .into()
}

// A ping with the key in the form, as the player sends it.
fn ping(pairing: &Pairing, port: u16) -> Value {
    let body = agent(pairing)
        .post(format!("https://127.0.0.1:{port}/rest/ping"))
        .send_form([("apiKey", pairing.api_key.as_str())])
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    serde_json::from_str(&body).unwrap()
}

// A GET with the path as given.
fn get(pairing: &Pairing, port: u16, path: &str) -> String {
    agent(pairing)
        .get(format!("https://127.0.0.1:{port}{path}"))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap()
}

fn code(output: &Output, code: i32) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn each_call_is_one_line() {
    let mac = mac();
    let pairing = mac.pairing();
    let mut server = mac.serve();
    let port = server.port();
    assert_eq!(ping(&pairing, port)["subsonic-response"]["status"], "ok");

    let errors = server.errors();
    let lines: Vec<&str> = errors.lines().collect();
    assert_eq!(lines.len(), 1, "{errors}");
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    assert_eq!(words.len(), 3, "{errors}");
    assert_eq!(words[0], "ping", "{errors}");
    assert_eq!(words[1], "ok", "{errors}");
    assert!(words[2].ends_with("ms"), "{errors}");
    assert!(
        words[2][..words[2].len() - 2].parse::<u64>().is_ok(),
        "{errors}"
    );
    drop(server);
}

#[test]
fn a_key_in_the_query_is_not_logged() {
    let mac = mac();
    let pairing = mac.pairing();
    let mut server = mac.serve();
    let port = server.port();
    get(&pairing, port, "/rest/ping?apiKey=hunter2");

    let printed = server.stop();
    let lines: Vec<&str> = printed
        .lines()
        .filter(|line| line.contains("ping"))
        .collect();
    assert_eq!(lines.len(), 1, "{printed}");
    assert!(!printed.contains("hunter2"), "{printed}");
}

#[test]
fn a_line_break_in_a_method_is_escaped() {
    let mac = mac();
    let pairing = mac.pairing();
    let mut server = mac.serve();
    let port = server.port();
    get(&pairing, port, "/rest/a%0Ab");

    let errors = server.errors();
    let lines: Vec<&str> = errors.lines().collect();
    assert_eq!(lines.len(), 1, "{errors}");
    assert!(lines[0].starts_with("a\\nb "), "{errors}");
    drop(server);
}
