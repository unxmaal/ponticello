use ponticello_bridge::changes::Facts;
use ponticello_bridge::counts::Counts;
use ponticello_bridge::library::LibraryError;
use ponticello_bridge::osa::MusicApp;
use ponticello_proto::listen::Outcome;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

const PID: &str = "1111111111111111";
const OTHER: &str = "2222222222222222";
const ONE: &str =
    r#"{"1111111111111111":{"plays":1,"lastPlay":1798318800,"skips":0,"lastSkip":null}}"#;
const ARGS: &str = "for a in \"$@\"; do printf '[%s]\\n' \"$a\"; done > \"$DIR/args\"";

// The body may use $DIR for the temporary folder.
fn app(body: &str) -> (TempDir, MusicApp) {
    let dir = tempfile::tempdir().expect("temp dir");
    let program = dir.path().join("osascript");
    let script = format!("#!/bin/sh\nDIR='{}'\n{body}\n", dir.path().display());
    fs::write(&program, script).expect("script");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    let music = MusicApp {
        program,
        timeout: Duration::from_secs(20),
        launch: false,
    };
    (dir, music)
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("file")
}

fn facts_of_one() -> Facts {
    Facts {
        plays: 1,
        last_play: Some(1_798_318_800),
        skips: 0,
        last_skip: None,
    }
}

#[test]
fn facts_are_parsed() {
    let (dir, music) = app(&format!(
        "cat > \"$DIR/input\"\n{ARGS}\nprintf '%s\\n' '{ONE}'"
    ));
    let found = music.facts(&[PID.to_string()]).expect("facts");
    assert_eq!(
        found.into_iter().collect::<Vec<_>>(),
        vec![(PID.to_string(), facts_of_one())]
    );
    assert_eq!(read(dir.path(), "input"), include_str!("../src/history.js"));
    assert_eq!(
        read(dir.path(), "args"),
        format!("[-l]\n[JavaScript]\n[-]\n[facts]\n[{PID}]\n")
    );
}

#[test]
fn a_missing_track_is_absent() {
    let (_dir, music) = app(&format!("printf '%s\\n' '{ONE}'"));
    let found = music
        .facts(&[PID.to_string(), OTHER.to_string()])
        .expect("facts");
    assert_eq!(found.len(), 1);
    assert_eq!(found.get(PID), Some(&facts_of_one()));
    assert_eq!(found.get(OTHER), None);
}

#[test]
fn set_passes_the_values() {
    let (dir, music) = app(&format!("cat > \"$DIR/input\"\n{ARGS}\necho '{{}}'"));
    music.set(PID, Outcome::Play, 7, 300).expect("set");
    assert_eq!(
        read(dir.path(), "args"),
        format!("[-l]\n[JavaScript]\n[-]\n[set]\n[{PID}]\n[play]\n[7]\n[300]\n")
    );
    assert_eq!(read(dir.path(), "input"), include_str!("../src/history.js"));
}

#[test]
fn a_skip_is_called_skip() {
    let (dir, music) = app(&format!("{ARGS}\necho '{{}}'"));
    music.set(PID, Outcome::Skip, 7, 300).expect("set");
    assert_eq!(
        read(dir.path(), "args"),
        format!("[-l]\n[JavaScript]\n[-]\n[set]\n[{PID}]\n[skip]\n[7]\n[300]\n")
    );
}

#[test]
fn setting_nothing_is_an_error() {
    let (dir, music) = app("echo run >> \"$DIR/runs\"\necho '{}'");
    let answer = music.set(PID, Outcome::Nothing, 7, 300);
    assert!(matches!(answer, Err(LibraryError::Failed(_))), "{answer:?}");
    assert!(!dir.path().join("runs").exists(), "the program ran");
}

#[test]
fn a_failure_reads_standard_error() {
    let (_dir, music) = app("echo 'execution error: not authorized (-1743)' >&2\nexit 1");
    assert_eq!(
        music.facts(&[PID.to_string()]),
        Err(LibraryError::NotAllowed)
    );
    assert_eq!(
        music.set(PID, Outcome::Play, 7, 300),
        Err(LibraryError::NotAllowed)
    );
}

#[test]
fn many_pids_are_split() {
    // Each run writes its arguments after "-" on one line and answers for its first pid.
    let (dir, music) = app(concat!(
        "shift 3\n",
        "echo \"$@\" >> \"$DIR/runs\"\n",
        "printf '{\"%s\":{\"plays\":1,\"lastPlay\":null,\"skips\":0,\"lastSkip\":null}}' \"$2\""
    ));
    let pids: Vec<String> = (0..450).map(|i| format!("{i:016X}")).collect();
    let found = music.facts(&pids).expect("facts");
    let runs = read(dir.path(), "runs");
    let mut asked = Vec::new();
    let mut lines = 0;
    for line in runs.lines() {
        let mut words = line.split(' ');
        assert_eq!(words.next(), Some("facts"));
        let chunk: Vec<String> = words.map(str::to_string).collect();
        assert!(chunk.len() <= 200, "{} pids in one run", chunk.len());
        asked.extend(chunk);
        lines += 1;
    }
    assert_eq!(lines, 3);
    assert_eq!(asked, pids);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        [&pids[0], &pids[200], &pids[400]]
    );
}
