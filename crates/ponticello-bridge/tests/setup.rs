use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ponticello_bridge::config::{parse_config, RootConfig};
use ponticello_bridge::pairing::Pairing;
use ponticello_proto::hex::sha256_hex;
use tempfile::TempDir;

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const ONE: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"],["BBBBBBBBBBBBBBBB","Ärzte"]]"#;
const TWO: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"],["CCCCCCCCCCCCCCCC","Y2 Sync"]]"#;
const FILES: [&str; 7] = [
    "ca.key",
    "ca.pem",
    "config.toml",
    "leaf.key",
    "leaf.names",
    "leaf.pem",
    "pairing.json",
];

struct Mac {
    dir: TempDir,
    state: PathBuf,
    root: PathBuf,
    osascript: PathBuf,
}

// A stand-in for osascript that only answers `list`.
fn mac(list: &str) -> Mac {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let root = dir.path().join("music");
    let osascript = dir.path().join("osascript");
    fs::create_dir(&root).unwrap();
    let script = format!(
        "#!/bin/sh\ncat >/dev/null\n[ \"$4\" = list ] || exit 1\ncat <<'END'\n{list}\nEND\n"
    );
    fs::write(&osascript, script).unwrap();
    fs::set_permissions(&osascript, fs::Permissions::from_mode(0o755)).unwrap();
    Mac {
        dir,
        state,
        root,
        osascript,
    }
}

impl Mac {
    fn setup(&self, playlist: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ponticello-bridge"))
            // So that a lost --state cannot reach the real folder.
            .env("HOME", self.dir.path())
            .arg("setup")
            .args(["--playlist", playlist])
            .arg("--root")
            .arg(&self.root)
            .args(["--listen", "127.0.0.1:4747", "--name", "127.0.0.1"])
            .arg("--state")
            .arg(&self.state)
            .arg("--osascript")
            .arg(&self.osascript)
            .args(["--volume-uuid", UUID])
            .output()
            .unwrap()
    }

    fn pairing(&self) -> Pairing {
        serde_json::from_slice(&fs::read(self.state.join("pairing.json")).unwrap()).unwrap()
    }
}

fn exit(output: &Output, code: i32) -> String {
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(code), "{errors}");
    errors
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn contents(dir: &Path) -> BTreeMap<String, (u32, Vec<u8>)> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let found = (mode(&entry.path()), fs::read(entry.path()).unwrap());
            (name, found)
        })
        .collect()
}

#[test]
fn setup_writes_everything() {
    let mac = mac(ONE);
    exit(&mac.setup("Y2 Sync"), 0);
    let files = contents(&mac.state);
    assert_eq!(files.keys().collect::<Vec<_>>(), FILES);

    let text = fs::read_to_string(mac.state.join("config.toml")).unwrap();
    let config = parse_config(&text).unwrap();
    assert_eq!(config.listen, "127.0.0.1:4747");
    assert_eq!(config.names, ["127.0.0.1"]);
    assert_eq!(config.playlists, ["AAAAAAAAAAAAAAAA"]);
    assert!(!config.launch_music);
    assert!(!config.write_history);
    assert_eq!(
        config.roots,
        [RootConfig {
            path: mac.root.clone(),
            volume_uuid: UUID.to_owned(),
        }]
    );

    let pairing = mac.pairing();
    assert_eq!(pairing.version, 1);
    assert_eq!(pairing.instance, config.instance);
    assert_eq!(pairing.urls, ["https://127.0.0.1:4747"]);
    assert_eq!(pairing.ca_pem.as_bytes(), files["ca.pem"].1);
    assert_eq!(pairing.api_key.len(), 64);
    assert_eq!(
        sha256_hex(pairing.api_key.as_bytes()),
        config.api_key_sha256
    );
    let id = format!("pl-{}-AAAAAAAAAAAAAAAA", config.instance);
    assert_eq!(pairing.playlists, [id]);
}

#[test]
fn the_folder_is_private() {
    let mac = mac(ONE);
    exit(&mac.setup("Y2 Sync"), 0);
    assert_eq!(mode(&mac.state), 0o700);
    let files = contents(&mac.state);
    assert_eq!(files.len(), FILES.len());
    for (name, (mode, _)) in files {
        assert_eq!(mode, 0o600, "{name}");
    }
}

#[test]
fn an_unknown_playlist_is_refused() {
    let mac = mac(ONE);
    let errors = exit(&mac.setup("Nope"), 2);
    assert!(errors.contains("Y2 Sync"), "{errors}");
    assert!(errors.contains("Ärzte"), "{errors}");
    assert!(!mac.state.exists());
}

#[test]
fn two_playlists_of_one_name_are_refused() {
    let mac = mac(TWO);
    let errors = exit(&mac.setup("Y2 Sync"), 2);
    assert!(errors.contains("AAAAAAAAAAAAAAAA"), "{errors}");
    assert!(errors.contains("CCCCCCCCCCCCCCCC"), "{errors}");
    assert!(!mac.state.exists());
}

#[test]
fn setup_does_not_overwrite() {
    let mac = mac(ONE);
    exit(&mac.setup("Y2 Sync"), 0);
    let before = contents(&mac.state);
    exit(&mac.setup("Y2 Sync"), 2);
    assert_eq!(contents(&mac.state), before);
    // Either file alone still holds the instance and the key or its hash.
    for gone in ["config.toml", "pairing.json"] {
        let path = mac.state.join(gone);
        let kept = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let without = contents(&mac.state);
        exit(&mac.setup("Ärzte"), 2);
        assert_eq!(contents(&mac.state), without, "without {gone}");
        fs::write(&path, kept).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn the_key_is_not_printed() {
    let mac = mac(ONE);
    let output = mac.setup("Y2 Sync");
    exit(&output, 0);
    let key = mac.pairing().api_key;
    for printed in [&output.stdout, &output.stderr] {
        let printed = String::from_utf8_lossy(printed);
        assert!(!printed.contains(&key), "{printed}");
    }
}
