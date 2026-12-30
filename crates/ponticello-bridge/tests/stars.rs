use ponticello_bridge::library::LibraryError;
use ponticello_bridge::osa::MusicApp;
use ponticello_bridge::stars::StarBook;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

const PID: &str = "1111111111111111";
const OTHER: &str = "2222222222222222";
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

// A stand-in that notes each run and prints one line.
fn printing(line: &str) -> (TempDir, MusicApp) {
    app(&format!(
        "cat > \"$DIR/input\"\n{ARGS}\necho run >> \"$DIR/runs\"\nprintf '%s\\n' '{line}'"
    ))
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("file")
}

fn wish(pid: &str, before: u32, rating: u32) -> (String, u32, u32) {
    (pid.to_string(), before, rating)
}

#[test]
fn stars_are_read() {
    let (dir, music) =
        printing(r#"{"pid":["1111111111111111","2222222222222222"],"rating":[80,0]}"#);
    let found = music.read().expect("stars");
    assert_eq!(
        found.into_iter().collect::<Vec<_>>(),
        vec![(PID.to_string(), 80), (OTHER.to_string(), 0)]
    );
    assert_eq!(
        read(dir.path(), "args"),
        "[-l]\n[JavaScript]\n[-]\n[read]\n"
    );
    assert_eq!(read(dir.path(), "input"), include_str!("../src/stars.js"));
}

#[test]
fn columns_of_two_lengths_are_an_error() {
    for line in [
        r#"{"pid":["1111111111111111","2222222222222222"],"rating":[80]}"#,
        r#"{"pid":["1111111111111111"],"rating":[80,0]}"#,
    ] {
        let (_dir, music) = printing(line);
        let answer = music.read();
        assert!(matches!(answer, Err(LibraryError::Failed(_))), "{answer:?}");
    }
}

#[test]
fn over_100_is_an_error() {
    let (_dir, music) = printing(r#"{"pid":["1111111111111111"],"rating":[101]}"#);
    let answer = music.read();
    assert!(matches!(answer, Err(LibraryError::Failed(_))), "{answer:?}");
}

#[test]
fn set_passes_the_values() {
    let (dir, music) = printing("[]");
    music
        .set(&[wish(PID, 20, 40), wish(OTHER, 60, 80)])
        .expect("set");
    assert_eq!(
        read(dir.path(), "args"),
        format!("[-l]\n[JavaScript]\n[-]\n[set]\n[{PID}]\n[20]\n[40]\n[{OTHER}]\n[60]\n[80]\n")
    );
    assert_eq!(read(dir.path(), "input"), include_str!("../src/stars.js"));
}

#[test]
fn set_returns_what_is_done() {
    let (_dir, music) = printing(r#"["2222222222222222"]"#);
    let done = music
        .set(&[wish(PID, 20, 40), wish(OTHER, 60, 80)])
        .expect("set");
    assert_eq!(done, [OTHER]);
}

#[test]
fn a_pid_nobody_asked_for_is_dropped() {
    let (_dir, music) = printing(r#"["2222222222222222","1111111111111111"]"#);
    let done = music.set(&[wish(PID, 20, 40)]).expect("set");
    assert_eq!(done, [PID]);
}

#[test]
fn setting_nothing_does_not_run() {
    let (dir, music) = printing("[]");
    assert_eq!(music.set(&[]), Ok(Vec::new()));
    assert!(!dir.path().join("runs").exists(), "the program ran");
}

#[test]
fn more_than_200_is_an_error() {
    let (dir, music) = printing("[]");
    let wishes: Vec<_> = (0..201)
        .map(|i| wish(&format!("{i:016X}"), 0, 20))
        .collect();
    let answer = music.set(&wishes);
    assert!(matches!(answer, Err(LibraryError::Failed(_))), "{answer:?}");
    assert!(!dir.path().join("runs").exists(), "the program ran");
}

#[test]
fn a_failure_reads_standard_error() {
    let (_dir, music) = app("echo 'execution error: not authorized (-1743)' >&2\nexit 1");
    assert_eq!(music.read(), Err(LibraryError::NotAllowed));
    assert_eq!(
        music.set(&[wish(PID, 20, 40)]),
        Err(LibraryError::NotAllowed)
    );
}
