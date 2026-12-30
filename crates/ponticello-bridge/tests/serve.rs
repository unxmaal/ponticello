use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Once};
use std::thread;
use std::time::Duration;

use plist::Value as Plist;
use ponticello_bridge::agent::launch_agent;
use ponticello_bridge::certs::make_ca;
use ponticello_bridge::ledger::{Ledger, Mark};
use ponticello_bridge::pairing::Pairing;
use ponticello_proto::listen::{End, Listen};
use serde_json::{json, Value};
use tempfile::TempDir;
use ureq::config::IpFamily;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

const BIN: &str = env!("CARGO_BIN_EXE_ponticello-bridge");
const UUID: &str = "11111111-2222-3333-4444-555555555555";
const LISTS: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"],["BBBBBBBBBBBBBBBB","Ärzte"]]"#;
const DEADLINE: Duration = Duration::from_secs(30);

struct Mac {
    _dir: TempDir,
    base: PathBuf,
    state: PathBuf,
    root: PathBuf,
    osascript: PathBuf,
}

// One playlist as music.js prints it; `files` tracks have a file, `lost` none, `cloud` are not files.
fn playlist(root: &Path, pid: &str, name: &str, files: usize, lost: usize, cloud: usize) -> String {
    let count = files + lost + cloud;
    let pids: Vec<String> = (0..count)
        .map(|i| format!("{}{i:015}", &pid[..1]))
        .collect();
    let mut found = serde_json::Map::new();
    for (i, track) in pids.iter().take(files).enumerate() {
        let path = root.join(format!("{}{i}.mp3", &pid[..1]));
        fs::write(&path, b"sound").unwrap();
        found.insert(track.clone(), json!(path));
    }
    let class: Vec<&str> = (0..count)
        .map(|i| {
            if i < files + lost {
                "fileTrack"
            } else {
                "sharedTrack"
            }
        })
        .collect();
    let empty = vec![""; count];
    json!({"pid": pid, "name": name, "files": found, "tracks": {
        "pid": pids, "name": empty, "artist": empty, "album": empty, "albumArtist": empty,
        "track": vec![1; count], "disc": vec![1; count], "seconds": vec![1.5; count],
        "size": vec![5; count], "kind": empty, "class": class,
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
    let first = playlist(&root, "AAAAAAAAAAAAAAAA", "Y2 Sync", 3, 2, 1);
    let second = playlist(&root, "BBBBBBBBBBBBBBBB", "Ärzte", 1, 0, 0);
    let body = format!(
        "case \"$4 $5\" in\n\
         'list ') cat <<'END'\n{LISTS}\nEND\n;;\n\
         'playlist AAAAAAAAAAAAAAAA') cat <<'END'\n{first}\nEND\n;;\n\
         'playlist BBBBBBBBBBBBBBBB') cat <<'END'\n{second}\nEND\n;;\n\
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
        .args(["--playlist", "Y2 Sync", "--playlist", "Ärzte"])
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

    fn with_stand_ins(&self, what: &str) -> Command {
        let mut command = self.command(what);
        command
            .arg("--state")
            .arg(&self.state)
            .arg("--osascript")
            .arg(&self.osascript)
            .args(["--volume-uuid", UUID]);
        command
    }

    fn serve(&self) -> Running {
        start(&mut self.with_stand_ins("serve"), &self.base)
    }

    fn doctor(&self) -> Output {
        self.with_stand_ins("doctor").output().unwrap()
    }

    fn pairing(&self) -> Pairing {
        serde_json::from_slice(&fs::read(self.state.join("pairing.json")).unwrap()).unwrap()
    }

    fn edit_config(&self, old: &str, new: &str) {
        let path = self.state.join("config.toml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(old), "{text}");
        fs::write(&path, text.replace(old, new)).unwrap();
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(&self.state)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        files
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

    // For one that has to give up by itself: its exit code and what it said.
    fn gives_up(mut self) -> (Option<i32>, String) {
        let last = loop {
            match self.lines.recv_timeout(DEADLINE) {
                Ok(line) if line.starts_with("listening") => break Some(line),
                Ok(line) => self.printed.push_str(&line),
                Err(RecvTimeoutError::Disconnected) => break None,
                Err(RecvTimeoutError::Timeout) => break Some("still running".to_owned()),
            }
        };
        assert_eq!(last, None, "it did not give up");
        let code = self.child.wait().unwrap().code();
        (code, self.errors())
    }
}

fn ask(pairing: &Pairing, host: &str, port: u16, method: &str) -> Value {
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
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .ip_family(IpFamily::Ipv4Only)
        .timeout_global(Some(DEADLINE))
        .build()
        .into();
    let body = agent
        .post(format!("https://{host}:{port}/rest/{method}"))
        .send_form([("apiKey", pairing.api_key.as_str())])
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    let mut reply: Value = serde_json::from_str(&body).unwrap();
    reply["subsonic-response"].take()
}

fn code(output: &Output, code: i32) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn line<'a>(printed: &'a str, start: &str) -> &'a str {
    let found = printed.lines().find(|line| line.starts_with(start));
    assert_eq!(found.map(|_| start), Some(start), "{printed}");
    found.unwrap()
}

fn arguments(plist: &str) -> Vec<String> {
    let value: Plist = plist::from_bytes(plist.as_bytes()).unwrap();
    value.as_dictionary().unwrap()["ProgramArguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_string().unwrap().to_owned())
        .collect()
}

#[test]
fn serve_answers_a_paired_client() {
    let mac = mac();
    let pairing = mac.pairing();
    let mut server = mac.serve();
    let port = server.port();
    assert_eq!(ask(&pairing, "127.0.0.1", port, "ping")["status"], "ok");
    let lists = ask(&pairing, "127.0.0.1", port, "getPlaylists");
    assert_eq!(
        lists["playlists"]["playlist"][0]["name"], "Y2 Sync",
        "{lists}"
    );
    assert_eq!(lists["playlists"]["playlist"][0]["songCount"], 3, "{lists}");

    // The port is taken.
    mac.edit_config("127.0.0.1:0", &format!("127.0.0.1:{port}"));
    let (exit, errors) = mac.serve().gives_up();
    assert_eq!(exit, Some(1), "{errors}");
    assert!(errors.contains(&format!("127.0.0.1:{port}")), "{errors}");
    assert!(!errors.contains("panicked"), "{errors}");

    let printed = server.stop();
    assert!(!printed.contains(&pairing.api_key), "{printed}");

    // Others can read the config.
    let config = mac.state.join("config.toml");
    for mode in [0o640, 0o604] {
        fs::set_permissions(&config, fs::Permissions::from_mode(mode)).unwrap();
        let (exit, errors) = mac.serve().gives_up();
        assert_eq!(exit, Some(2), "{mode:o}: {errors}");
        assert!(errors.contains("config.toml"), "{errors}");
    }
}

#[test]
fn serve_uses_a_new_leaf_when_names_change() {
    let mac = mac();
    let pairing = mac.pairing();
    let mut server = mac.serve();
    let port = server.port();
    assert_eq!(ask(&pairing, "127.0.0.1", port, "ping")["status"], "ok");
    server.stop();

    mac.edit_config(r#"["127.0.0.1"]"#, r#"["127.0.0.1", "localhost"]"#);
    let mut server = mac.serve();
    let port = server.port();
    for host in ["127.0.0.1", "localhost"] {
        assert_eq!(ask(&pairing, host, port, "ping")["status"], "ok", "{host}");
    }
    server.stop();

    // A new CA would end the pairing, so none is made here.
    fs::remove_file(mac.state.join("ca.pem")).unwrap();
    fs::remove_file(mac.state.join("ca.key")).unwrap();
    let (exit, errors) = mac.serve().gives_up();
    assert_eq!(exit, Some(1), "{errors}");
    assert!(!mac.state.join("ca.pem").exists());
}

#[test]
fn doctor_says_what_is_wrong() {
    let gone = mac();
    fs::remove_dir_all(&gone.root).unwrap();
    let printed = code(&gone.doctor(), 1);
    let drive = line(&printed, "drive: ");
    assert!(drive.contains(gone.root.to_str().unwrap()), "{drive}");

    let denied = mac();
    script(
        &denied.osascript,
        "echo 'execution error: Not authorized to send Apple events to Music. (-1743)' >&2\nexit 1",
    );
    let printed = code(&denied.doctor(), 1);
    let music = line(&printed, "music: ");
    let place = "System Settings, Privacy & Security, Automation";
    assert!(music.contains(place), "{music}");
    assert_eq!(line(&printed, "drive: "), "drive: ok");

    let strange = mac();
    fs::write(strange.state.join("ca.pem"), make_ca().unwrap().cert).unwrap();
    let printed = code(&strange.doctor(), 1);
    assert_ne!(line(&printed, "certificates: "), "certificates: ok");

    let doubtful = mac();
    let instance = doubtful.pairing().instance;
    let ledger = Ledger::open(&doubtful.state.join("ledger.db"), &instance).unwrap();
    let listen = Listen {
        id: "0".repeat(32),
        track: format!("tr-{instance}-A000000000000000"),
        started: 1,
        ended: 2,
        duration_ms: 1000,
        left_at_ms: 1000,
        end: End::Finished,
    };
    ledger.add(std::slice::from_ref(&listen)).unwrap();
    ledger.mark(&[listen.id], Mark::Doubt).unwrap();
    drop(ledger);
    let printed = code(&doubtful.doctor(), 0);
    let history = line(&printed, "history: ");
    assert!(history.starts_with("history: 1 "), "{history}");
}

#[test]
fn doctor_is_quiet_when_well() {
    let mac = mac();
    let before = mac.files();
    let printed = code(&mac.doctor(), 0);
    assert_eq!(
        printed.lines().collect::<Vec<_>>(),
        [
            "drive: ok",
            "music: ok",
            "certificates: ok",
            "playlist Y2 Sync: 3 entries, 2 held, 1 skipped",
            "playlist Ärzte: 1 entries, 0 held, 0 skipped",
        ]
    );
    assert_eq!(mac.files(), before);
}

#[test]
fn doctor_never_shows_the_key() {
    let mac = mac();
    let output = mac.doctor();
    let printed = code(&output, 0);
    line(&printed, "drive: ");
    let key = mac.pairing().api_key;
    assert!(!printed.contains(&key), "{printed}");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!errors.contains(&key), "{errors}");
}

#[test]
fn agent_prints_a_plist() {
    let mac = mac();
    let before = mac.files();
    let mut agent = mac.command("agent");
    // A relative folder, as launchd starts in another one.
    agent.args(["--state", "state"]).current_dir(&mac.base);
    let printed = code(&agent.output().unwrap(), 0);
    let log = mac.state.join("bridge.log");
    let expected = launch_agent(Path::new(BIN), &mac.state, &log);
    assert_eq!(printed.trim_end(), expected.trim_end());
    assert_eq!(mac.files(), before);

    let printed = code(&mac.command("agent").output().unwrap(), 0);
    let usual = mac.base.join("Library/Application Support/ponticello");
    assert_eq!(arguments(&printed)[3], usual.to_str().unwrap());
    assert!(!mac.base.join("Library").exists());

    let words = arguments(&expected);
    let mut command = Command::new(&words[0]);
    command
        .args(&words[1..])
        .env("HOME", &mac.base)
        .current_dir("/");
    let mut server = start(&mut command, &mac.base);
    server.port();
    server.stop();
}
