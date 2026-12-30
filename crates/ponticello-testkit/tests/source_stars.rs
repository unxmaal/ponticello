use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::stars::{Given, Star, Stars};
use ponticello_sync::http::{load_pairing, Http};
use ponticello_sync::model::SyncError;
use ponticello_sync::provider::Provider;
use tempfile::{tempdir, TempDir};

// Only a safety net: no test waits this long when the program is right.
const LIMIT: Duration = Duration::from_secs(20);
const INSTANCE: &str = "5ca1ab1e";

fn lines(stream: impl Read + Send + 'static) -> Receiver<String> {
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let _ = sender.send(line);
        }
    });
    lines
}

struct Running {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    home: TempDir,
    _temporary: TempDir,
}

impl Running {
    fn with_history() -> Running {
        let home = tempdir().unwrap();
        let temporary = tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_ponticello-source"))
            .args(["--port", "0", "--address", "localhost", "--pairing-out"])
            .arg(home.path().join("pairing.json"))
            .arg("--history")
            .env("TMPDIR", temporary.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = lines(child.stdout.take().unwrap());
        let mut running = Running {
            child,
            input,
            output,
            home,
            _temporary: temporary,
        };
        let line = running.line();
        assert!(line.starts_with("ready "), "{line}");
        running
    }

    fn line(&mut self) -> String {
        match self.output.recv_timeout(LIMIT) {
            Ok(line) => line,
            Err(error) => panic!("assertion failed: no line: {error:?}"),
        }
    }

    fn say(&mut self, command: &str) {
        writeln!(self.input, "{command}").unwrap();
    }

    fn order(&mut self, command: &str) {
        self.say(command);
        assert_eq!(self.line(), format!("ok {command}"));
    }

    fn stars(&mut self) -> Vec<String> {
        self.say("stars");
        let mut found = Vec::new();
        loop {
            let line = self.line();
            if line == "ok stars" {
                return found;
            }
            assert!(line.starts_with('{'), "assertion failed: {line}");
            found.push(line);
        }
    }

    // As after a sync: the playlists first, then the stars.
    fn ask(&self, player: &[Star]) -> Result<Stars, SyncError> {
        let pairing = load_pairing(&self.home.path().join("pairing.json")).unwrap();
        let mut http = Http::new(&pairing).unwrap();
        http.set_wait(Box::new(|_, _| {}));
        http.playlists().unwrap();
        http.stars(player)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Of the made-up song with this number, the first being 1.
fn track(song: u64) -> String {
    make_id(IdKind::Track, INSTANCE, &format!("{song:016X}"))
}

// What the player has for a song it never took a star for.
fn set_on_the_player(song: u64, rating: u32) -> Star {
    Star {
        track: track(song),
        rating,
        mac: 0,
    }
}

fn reply(given: &[(u64, u32)], written: u32, waiting: u32) -> Result<Stars, SyncError> {
    Ok(Stars {
        given: given
            .iter()
            .map(|&(song, rating)| Given {
                track: track(song),
                rating,
            })
            .collect(),
        written,
        waiting,
    })
}

fn shown(song: u64, title: &str, rating: u32) -> String {
    format!(
        r#"{{"track":"{}","title":"{title}","rating":{rating}}}"#,
        track(song)
    )
}

#[test]
fn a_star_set_there_arrives() {
    let mut source = Running::with_history();
    assert_eq!(source.ask(&[]), reply(&[], 0, 0));
    source.order("star 1 80");
    assert_eq!(source.ask(&[]), reply(&[(1, 80)], 0, 0));
}

#[test]
fn a_wish_waits() {
    let mut source = Running::with_history();
    assert_eq!(source.ask(&[set_on_the_player(1, 60)]), reply(&[], 0, 1));
    assert_eq!(source.stars(), Vec::<String>::new());
}

#[test]
fn a_wish_is_written() {
    let mut source = Running::with_history();
    source.order("write_stars");
    let player = [set_on_the_player(1, 60)];
    assert_eq!(source.ask(&player), reply(&[(1, 60)], 1, 0));
    assert_eq!(source.stars(), [shown(1, "Copper Kettle", 60)]);
}

#[test]
fn stars_are_shown() {
    let mut source = Running::with_history();
    assert_eq!(source.stars(), Vec::<String>::new());
    source.order("star 30 100");
    source.order("star 2 40");
    source.order("star 1 80");
    source.order("star 2 0");
    assert_eq!(
        source.stars(),
        [
            shown(1, "Copper Kettle", 80),
            shown(30, "Last Tram to Elsewhere", 100),
        ]
    );
}

#[test]
fn keep_stars_stops_writing() {
    let mut source = Running::with_history();
    source.order("write_stars");
    assert_eq!(
        source.ask(&[set_on_the_player(1, 60)]),
        reply(&[(1, 60)], 1, 0)
    );
    source.order("keep_stars");
    let agreed = Star {
        track: track(1),
        rating: 60,
        mac: 60,
    };
    assert_eq!(
        source.ask(&[agreed, set_on_the_player(2, 40)]),
        reply(&[], 0, 1)
    );
    assert_eq!(source.stars(), [shown(1, "Copper Kettle", 60)]);
}

#[test]
fn a_star_that_is_none() {
    let mut source = Running::with_history();
    source.order("star 1 80");
    for command in [
        "star 1 101",
        "star 99 80",
        "star x",
        "star 0 80",
        "star 1 80 9",
    ] {
        source.say(command);
        assert_eq!(source.line(), format!("unknown {command}"));
    }
    assert_eq!(source.stars(), [shown(1, "Copper Kettle", 80)]);
}

#[test]
fn stars_can_fail() {
    let mut source = Running::with_history();
    source.order("star 1 80");
    source.order("fail_stars");
    let refused = source.ask(&[]);
    assert!(
        matches!(&refused, Err(SyncError::Source(why)) if why.contains("error 0:")),
        "{refused:?}"
    );
    source.order("serve_stars");
    assert_eq!(source.ask(&[]), reply(&[(1, 80)], 0, 0));
}
