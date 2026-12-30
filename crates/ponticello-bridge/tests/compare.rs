use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_ponticello-bridge");
const UUID: &str = "11111111-2222-3333-4444-555555555555";
const ROCK: &str = "AAAAAAAAAAAAAAAA";

struct Mac {
    _dir: TempDir,
    base: PathBuf,
    state: PathBuf,
    osascript: PathBuf,
    rules: PathBuf,
    log: PathBuf,
}

// One track of the stand-in library.
#[derive(Clone)]
struct Track {
    pid: String,
    title: String,
    rating: u32,
    plays: u32,
    last_play: Option<i64>,
    skips: u32,
    last_skip: Option<i64>,
}

fn track(n: usize, rating: u32) -> Track {
    Track {
        pid: format!("{n:016X}"),
        title: format!("T{n:02}"),
        rating,
        plays: 0,
        last_play: None,
        skips: 0,
        last_skip: None,
    }
}

fn facts(tracks: &[Track]) -> Value {
    let n = tracks.len();
    let empty = vec![""; n];
    json!({
        "pid": tracks.iter().map(|t| &t.pid).collect::<Vec<_>>(),
        "name": tracks.iter().map(|t| &t.title).collect::<Vec<_>>(),
        "artist": empty, "album": empty, "albumArtist": empty, "genre": empty, "kind": empty,
        "year": vec![2000; n], "seconds": vec![100.0; n], "size": vec![5; n],
        "rating": tracks.iter().map(|t| t.rating).collect::<Vec<_>>(),
        "plays": tracks.iter().map(|t| t.plays).collect::<Vec<_>>(),
        "skips": tracks.iter().map(|t| t.skips).collect::<Vec<_>>(),
        "lastPlay": tracks.iter().map(|t| t.last_play).collect::<Vec<_>>(),
        "lastSkip": tracks.iter().map(|t| t.last_skip).collect::<Vec<_>>(),
        "added": vec![0; n], "favorite": vec![false; n], "checked": vec![true; n],
    })
}

// A playlist of file tracks, then `cloud` members that are none.
fn playlist(pid: &str, tracks: &[Track], cloud: usize) -> Value {
    let mut pids: Vec<String> = tracks.iter().map(|t| t.pid.clone()).collect();
    pids.extend((0..cloud).map(|i| format!("C{i:015}")));
    let n = pids.len();
    let empty = vec![""; n];
    let class: Vec<&str> = (0..n)
        .map(|i| {
            if i < tracks.len() {
                "fileTrack"
            } else {
                "sharedTrack"
            }
        })
        .collect();
    json!({"pid": pid, "name": "Rock", "files": {}, "tracks": {
        "pid": pids, "name": empty, "artist": empty, "album": empty, "albumArtist": empty,
        "track": vec![1; n], "disc": vec![1; n], "seconds": vec![100.0; n], "size": vec![5; n],
        "kind": empty, "class": class,
    }})
}

fn rating_80() -> Value {
    json!({"number": {"field": "rating", "op": "is", "value": 80}})
}

// A temporary home, set up, with a stand-in for osascript that logs what it is asked.
fn mac(library: &[Track], playlists: &[(&str, Value)], rule: Value) -> Mac {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let root = base.join("music");
    let osascript = base.join("osascript");
    let rules = base.join("rules.json");
    let log = base.join("calls");
    fs::create_dir(&root).unwrap();
    let lists = json!([
        {"id": "best", "name": "Best Of", "rule": rule},
        {"id": "other", "name": "Another", "rule": rating_80()},
    ]);
    fs::write(&rules, lists.to_string()).unwrap();
    let mut cases = String::new();
    for (pid, reply) in playlists {
        cases.push_str(&format!(
            "'playlist {pid}') cat <<'END'\n{reply}\nEND\n;;\n"
        ));
    }
    let body = format!(
        "#!/bin/sh\ncat >/dev/null\nshift 3\necho \"$*\" >>'{log}'\ncase \"$*\" in\n\
         list) echo '[[\"{ROCK}\",\"Rock\"]]';;\n\
         facts) cat <<'END'\n{facts}\nEND\n;;\n\
         {cases}\
         *) echo 'execution error: Error: Can'\\''t get object. (-1728)' >&2; exit 1;;\nesac\n",
        log = log.display(),
        facts = facts(library),
    );
    fs::write(&osascript, body).unwrap();
    fs::set_permissions(&osascript, fs::Permissions::from_mode(0o755)).unwrap();
    let mac = Mac {
        _dir: dir,
        base,
        state,
        osascript,
        rules,
        log,
    };
    let output = mac
        .command("setup")
        .args(["--playlist", "Rock"])
        .args(["--listen", "127.0.0.1:0", "--name", "127.0.0.1"])
        .args(["--volume-uuid", UUID])
        .arg("--root")
        .arg(&root)
        .output()
        .unwrap();
    code(&output, 0);
    fs::remove_file(&mac.log).unwrap();
    mac
}

impl Mac {
    fn command(&self, what: &str) -> Command {
        let mut command = Command::new(BIN);
        // So that a lost --state cannot reach the real folder.
        command
            .env("HOME", &self.base)
            .arg(what)
            .arg("--state")
            .arg(&self.state)
            .arg("--osascript")
            .arg(&self.osascript);
        command
    }

    fn compare(&self, list: &str) -> Output {
        self.command("compare")
            .arg("--rules")
            .arg(&self.rules)
            .args(["--list", list, "--playlist", "Rock"])
            .output()
            .unwrap()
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

fn code(output: &Output, code: i32) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn equal_is_exit_0() {
    let library: Vec<Track> = (1..=5)
        .map(|n| track(n, if n <= 3 { 80 } else { 20 }))
        .collect();
    let there = playlist(ROCK, &library[..3], 0);
    let mac = mac(&library, &[(ROCK, there)], rating_80());
    let before = mac.files();
    let printed = code(&mac.compare("best"), 0);
    assert_eq!(printed, "same: 3 tracks\n");
    // It only reads.
    assert_eq!(mac.files(), before);
    let calls = fs::read_to_string(&mac.log).unwrap();
    let mut calls: Vec<&str> = calls.lines().collect();
    calls.sort_unstable();
    assert_eq!(calls, ["facts", "list", "playlist AAAAAAAAAAAAAAAA"]);
}

#[test]
fn a_difference_is_exit_1() {
    // 1 to 22 only here, 23 in both, 24 to 45 only there.
    let mut library: Vec<Track> = (1..=45)
        .map(|n| track(n, if n <= 23 { 80 } else { 20 }))
        .collect();
    library[0] = Track {
        plays: 7,
        last_play: Some(1_000_000_000),
        skips: 2,
        ..library[0].clone()
    };
    library[23] = Track {
        plays: 1,
        skips: 4,
        last_skip: Some(1_000_000_000),
        ..library[23].clone()
    };
    let there = playlist(ROCK, &library[22..], 0);
    let mac = mac(&library, &[(ROCK, there)], rating_80());
    let printed = code(&mac.compare("best"), 1);
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.len(), 42, "{printed}");
    assert_eq!(lines[0], "only here: 22", "{printed}");
    assert_eq!(
        lines[1],
        "  T01 | rating 80 | plays 7 | last play 2001-09-09T01:46:40Z | skips 2 | last skip never"
    );
    assert!(lines[20].starts_with("  T20 |"), "{printed}");
    assert_eq!(lines[21], "only there: 22", "{printed}");
    assert_eq!(
        lines[22],
        "  T24 | rating 20 | plays 1 | last play never | skips 4 | last skip 2001-09-09T01:46:40Z"
    );
    assert!(lines[41].starts_with("  T43 |"), "{printed}");
}

#[test]
fn cloud_tracks_are_left_out() {
    let library: Vec<Track> = (1..=3).map(|n| track(n, 80)).collect();
    let there = playlist(ROCK, &library, 2);
    let mac = mac(&library, &[(ROCK, there)], rating_80());
    let printed = code(&mac.compare("best"), 0);
    assert_eq!(
        printed,
        "left out: 2 members that are no file\nsame: 3 tracks\n"
    );
}

#[test]
fn an_unknown_list_is_exit_2() {
    let mac = mac(&[track(1, 80)], &[], rating_80());
    let output = mac.compare("nope");
    code(&output, 2);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        errors,
        "no list nope; there are:\nbest  Best Of\nother  Another\n"
    );
}

#[test]
fn a_plain_playlist_is_read_from_music() {
    let library: Vec<Track> = (1..=4).map(|n| track(n, 80)).collect();
    let plain = "CCCCCCCCCCCCCCCC";
    let rule = json!({"all": [rating_80(), {"inPlaylist": {"id": plain, "not": false}}]});
    let playlists = [
        (ROCK, playlist(ROCK, &library[1..3], 0)),
        (plain, playlist(plain, &library[1..3], 1)),
    ];
    let mac = mac(&library, &playlists, rule);
    let printed = code(&mac.compare("best"), 0);
    assert_eq!(printed, "same: 2 tracks\n");
}

#[test]
fn a_playlist_nobody_has_is_exit_2() {
    let library = [track(1, 80)];
    let gone = "DDDDDDDDDDDDDDDD";
    let rule = json!({"inPlaylist": {"id": gone, "not": true}});
    let there = playlist(ROCK, &library, 0);
    let mac = mac(&library, &[(ROCK, there)], rule);
    let output = mac.compare("best");
    let printed = code(&output, 2);
    assert_eq!(printed, "");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(errors, format!("no playlist has the ID {gone}\n"));
}
