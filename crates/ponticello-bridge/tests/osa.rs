use ponticello_bridge::library::{Library, LibraryError};
use ponticello_bridge::osa::MusicApp;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const LIST: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"],["BBBBBBBBBBBBBBBB","Ärzte"]]"#;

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

#[test]
fn output_is_parsed() {
    let (_dir, music) = app(&format!("printf '%s\\n' '{LIST}'"));
    assert_eq!(
        music.list().expect("list"),
        vec![
            ("AAAAAAAAAAAAAAAA".to_string(), "Y2 Sync".to_string()),
            ("BBBBBBBBBBBBBBBB".to_string(), "Ärzte".to_string()),
        ]
    );
}

#[test]
fn arguments_are_passed_as_they_are() {
    let (dir, music) = app("for a in \"$@\"; do printf '[%s]\\n' \"$a\"; done > \"$DIR/args\"");
    let _ = music.playlist("x\"; rm -rf");
    assert_eq!(
        read(dir.path(), "args"),
        "[-l]\n[JavaScript]\n[-]\n[playlist]\n[x\"; rm -rf]\n"
    );
}

#[test]
fn the_script_arrives_on_standard_input() {
    let (dir, music) = app(&format!("cat > \"$DIR/input\"\nprintf '%s\\n' '{LIST}'"));
    music.list().expect("list");
    let script = include_str!("../src/music.js");
    assert!(!script.is_empty());
    assert_eq!(read(dir.path(), "input"), script);
}

#[test]
fn a_failure_reads_standard_error() {
    let (_dir, music) = app("echo 'execution error: not authorized (-1743)' >&2\nexit 1");
    assert_eq!(music.list(), Err(LibraryError::NotAllowed));
}

#[test]
fn a_hang_ends_at_the_timeout() {
    let (dir, mut music) = app("echo $$ > \"$DIR/pid\"\nexec sleep 30");
    music.timeout = Duration::from_millis(200);
    // A new script can be slow to start the first time, before it has written its pid.
    for _ in 0..10 {
        let start = Instant::now();
        assert_eq!(music.list(), Err(LibraryError::Timeout));
        assert!(start.elapsed() < Duration::from_secs(5));
        if dir.path().join("pid").exists() {
            break;
        }
    }
    let alive = Command::new("/bin/kill")
        .args(["-0", read(dir.path(), "pid").trim()])
        .stderr(Stdio::null())
        .status()
        .expect("kill runs");
    assert!(!alive.success(), "the child is still there");
}

#[test]
fn a_lot_of_output_does_not_block() {
    let (_dir, music) = app(concat!(
        "head -c 5000000 /dev/zero | tr '\\0' e >&2\n",
        "head -c 5000000 /dev/zero | tr '\\0' o\n",
        "exit 1"
    ));
    match music.list() {
        Err(LibraryError::Failed(text)) => assert_eq!(text.len(), 5_000_000),
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn launch_false_never_opens_music() {
    let (dir, music) = app("echo run >> \"$DIR/runs\"\necho PONTICELLO_NOT_RUNNING >&2\nexit 1");
    assert_eq!(music.list(), Err(LibraryError::NotRunning));
    assert_eq!(read(dir.path(), "runs"), "run\n");
}
