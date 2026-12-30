use crate::library::{Library, LibraryError, RawPlaylist};
use crate::music::{error_from_stderr, parse_facts, parse_list, parse_playlist};
use ponticello_rules::facts::TrackFacts;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const SCRIPT: &str = include_str!("music.js");

pub struct MusicApp {
    pub program: PathBuf,
    pub timeout: Duration,
    pub launch: bool,
}

impl Library for MusicApp {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError> {
        parse_list(&self.ask(SCRIPT, &["list"], "")?)
    }

    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError> {
        parse_playlist(&self.ask(SCRIPT, &["playlist", pid], pid)?)
    }
}

impl MusicApp {
    pub fn all_facts(&self, id: &dyn Fn(&str) -> String) -> Result<Vec<TrackFacts>, LibraryError> {
        parse_facts(&self.ask(SCRIPT, &["facts"], "")?, id)
    }

    pub(crate) fn ask(
        &self,
        script: &'static str,
        args: &[&str],
        pid: &str,
    ) -> Result<String, LibraryError> {
        match self.run(script, args, pid) {
            Err(LibraryError::NotRunning) if self.launch => self.open_and_retry(script, args, pid),
            answer => answer,
        }
    }

    fn open_and_retry(
        &self,
        script: &'static str,
        args: &[&str],
        pid: &str,
    ) -> Result<String, LibraryError> {
        let opened = Command::new("/usr/bin/open")
            .args(["-gja", "Music"])
            .status();
        if !opened.is_ok_and(|status| status.success()) {
            return Err(LibraryError::NotRunning);
        }
        let start = Instant::now();
        loop {
            thread::sleep(Duration::from_secs(1));
            match self.run(script, args, pid) {
                Err(LibraryError::NotRunning) if start.elapsed() < Duration::from_secs(30) => {}
                answer => return answer,
            }
        }
    }

    fn run(&self, script: &'static str, args: &[&str], pid: &str) -> Result<String, LibraryError> {
        let start = Instant::now();
        let mut child = Command::new(&self.program)
            .args(["-l", "JavaScript", "-"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        if let Some(mut input) = child.stdin.take() {
            // A child that exits without reading breaks the pipe; its exit status tells why.
            thread::spawn(move || input.write_all(script.as_bytes()));
        }
        let output = read_on_thread(child.stdout.take());
        let errors = read_on_thread(child.stderr.take());
        let status = match self.wait(&mut child, start) {
            Ok(status) => status,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        // A grandchild can hold a pipe open after the child is gone, so reading has the deadline too.
        let collect = |pipe: Receiver<std::io::Result<Vec<u8>>>| {
            pipe.recv_timeout(self.timeout.saturating_sub(start.elapsed()))
                .map_err(|_| LibraryError::Timeout)?
                .map_err(failed)
        };
        let (output, errors) = (collect(output)?, collect(errors)?);
        if !status.success() {
            return Err(error_from_stderr(&String::from_utf8_lossy(&errors), pid));
        }
        String::from_utf8(output).map_err(|e| LibraryError::Failed(e.to_string()))
    }

    fn wait(
        &self,
        child: &mut Child,
        start: Instant,
    ) -> Result<std::process::ExitStatus, LibraryError> {
        loop {
            if let Some(status) = child.try_wait().map_err(failed)? {
                return Ok(status);
            }
            if start.elapsed() >= self.timeout {
                return Err(LibraryError::Timeout);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn failed(error: std::io::Error) -> LibraryError {
    LibraryError::Failed(error.to_string())
}

fn read_on_thread<R: Read + Send + 'static>(pipe: Option<R>) -> Receiver<std::io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = pipe.read_to_end(&mut bytes).map(|_| bytes);
            send.send(read)
        });
    }
    receive
}
