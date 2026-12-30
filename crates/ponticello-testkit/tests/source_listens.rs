use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use ponticello_bridge::ledger::{Ledger, Mark};
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::{End, Listen};
use ponticello_sync::http::{load_pairing, Http};
use ponticello_sync::model::SyncError;
use ponticello_sync::provider::Provider;
use serde_json::{json, Value};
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
    input: Option<ChildStdin>,
    output: Receiver<String>,
    errors: Receiver<String>,
    home: TempDir,
    temporary: TempDir,
}

impl Running {
    fn start(more: &[&str]) -> Running {
        let home = tempdir().unwrap();
        let temporary = tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_ponticello-source"))
            .args(["--port", "0", "--address", "localhost", "--pairing-out"])
            .arg(home.path().join("pairing.json"))
            .args(more)
            .env("TMPDIR", temporary.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = lines(child.stdout.take().unwrap());
        let errors = lines(child.stderr.take().unwrap());
        let mut running = Running {
            child,
            input,
            output,
            errors,
            home,
            temporary,
        };
        let line = running.line();
        assert!(line.starts_with("ready "), "{line}");
        running
    }

    fn with_history() -> Running {
        Running::start(&["--history"])
    }

    fn line(&mut self) -> String {
        match self.output.recv_timeout(LIMIT) {
            Ok(line) => line,
            Err(error) => {
                let errors: Vec<String> = self.errors.try_iter().collect();
                panic!("assertion failed: no line: {error:?}, {errors:?}")
            }
        }
    }

    fn say(&mut self, command: &str) {
        writeln!(self.input.as_mut().unwrap(), "{command}").unwrap();
    }

    fn order(&mut self, command: &str) {
        self.say(command);
        assert_eq!(self.line(), format!("ok {command}"));
    }

    fn listens(&mut self) -> Vec<Value> {
        self.say("listens");
        let mut found = Vec::new();
        loop {
            let line = self.line();
            if line == "ok listens" {
                return found;
            }
            let value = serde_json::from_str(&line);
            assert!(value.is_ok(), "{line}");
            found.push(value.unwrap());
        }
    }

    fn http(&self) -> Http {
        let pairing = load_pairing(&self.home.path().join("pairing.json")).unwrap();
        let mut http = Http::new(&pairing).unwrap();
        http.set_wait(Box::new(|_, _| {}));
        http
    }

    fn send(&self, listens: &[Listen]) -> Result<Vec<String>, SyncError> {
        let receipt = self.http().send_listens(listens)?;
        assert!(receipt.refused.is_empty(), "{:?}", receipt.refused);
        Ok(receipt.stored)
    }

    fn ledger(&self) -> PathBuf {
        fn find(folder: &Path) -> Option<PathBuf> {
            fs::read_dir(folder).unwrap().find_map(|entry| {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => find(&path),
                    false => path.ends_with("ledger.db").then_some(path),
                }
            })
        }
        let found = find(self.temporary.path());
        assert!(found.is_some(), "assertion failed: no ledger");
        found.unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // our own child, left behind by a failed test
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn id(digit: char) -> String {
    std::iter::repeat_n(digit, 32).collect()
}

// Of the made-up song with this number, the first being 1.
fn listen(digit: char, song: u64, started: i64, end: End) -> Listen {
    Listen {
        id: id(digit),
        track: make_id(IdKind::Track, INSTANCE, &format!("{song:016X}")),
        started,
        ended: started + 30,
        duration_ms: 200_000,
        left_at_ms: 15_000,
        end,
    }
}

fn printed(listen: &Listen, title: &str, end: &str) -> Value {
    json!({
        "id": listen.id, "track": listen.track, "title": title,
        "started": listen.started, "ended": listen.ended,
        "duration_ms": listen.duration_ms, "left_at_ms": listen.left_at_ms, "end": end,
    })
}

#[test]
fn with_history_a_listen_is_stored() {
    let source = Running::with_history();
    let one = listen('a', 1, 1_000, End::Next);
    assert_eq!(source.send(&[one]), Ok(vec![id('a')]));
}

#[test]
fn listens_prints_them() {
    let mut source = Running::with_history();
    assert_eq!(source.listens(), Vec::<Value>::new());
    let later = listen('a', 2, 3_000, End::Finished);
    let sooner = listen('b', 1, 1_000, End::Next);
    let last = listen('c', 30, 5_000, End::Other);
    source.send(&[later.clone(), sooner.clone()]).unwrap();
    source.send(std::slice::from_ref(&last)).unwrap();
    let all = vec![
        printed(&sooner, "Copper Kettle", "next"),
        printed(&later, "Second Staircase", "finished"),
        printed(&last, "Last Tram to Elsewhere", "other"),
    ];
    assert_eq!(source.listens(), all);

    // A mark takes a listen out of the ledger's pending ones, not out of this list.
    let ledger = Ledger::open(&source.ledger(), INSTANCE).unwrap();
    ledger.mark(&[id('a'), id('b')], Mark::Done).unwrap();
    assert_eq!(ledger.pending().unwrap(), [last]);
    assert_eq!(source.listens(), all);
}

#[test]
fn twice_is_printed_once() {
    let mut source = Running::with_history();
    let one = listen('a', 1, 1_000, End::Next);
    assert_eq!(source.send(std::slice::from_ref(&one)), Ok(vec![id('a')]));
    assert_eq!(source.send(std::slice::from_ref(&one)), Ok(vec![id('a')]));
    assert_eq!(source.listens(), [printed(&one, "Copper Kettle", "next")]);
}

#[test]
fn fail_listens_and_store_listens() {
    let mut source = Running::with_history();
    let one = listen('a', 1, 1_000, End::Next);
    source.order("fail_listens");
    let refused = source.send(std::slice::from_ref(&one));
    assert!(
        matches!(&refused, Err(SyncError::Source(why)) if why.contains("cannot be stored")),
        "{refused:?}"
    );
    assert_eq!(source.listens(), Vec::<Value>::new());
    assert_eq!(source.http().playlists().unwrap().len(), 2);
    source.order("store_listens");
    assert_eq!(source.send(std::slice::from_ref(&one)), Ok(vec![id('a')]));
    assert_eq!(source.listens(), [printed(&one, "Copper Kettle", "next")]);
}

#[test]
fn without_history_it_says_so() {
    let mut source = Running::start(&[]);
    let refused = source.send(&[listen('a', 1, 1_000, End::Next)]);
    assert!(
        matches!(&refused, Err(SyncError::Source(why)) if why.contains("cannot be stored")),
        "{refused:?}"
    );
    assert_eq!(source.listens(), Vec::<Value>::new());
    source.say("fail_listens");
    assert_eq!(source.line(), "unknown fail_listens");
}

#[test]
fn the_history_goes_at_the_end() {
    let mut source = Running::with_history();
    source.send(&[listen('a', 1, 1_000, End::Next)]).unwrap();
    let ledger = source.ledger();
    let folder = ledger.parent().unwrap().to_owned();
    assert_ne!(folder, source.temporary.path());
    source.input = None;
    assert_eq!(
        source.output.recv_timeout(LIMIT),
        Err(RecvTimeoutError::Disconnected)
    );
    assert!(source.child.wait().unwrap().success());
    assert!(!folder.exists(), "{folder:?}");
}
