use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use ponticello_proto::envelope::{self, ReplyError};
use ponticello_proto::fingerprint::SongPrint;
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::photos::Photos;
use ponticello_proto::stars::{Star, Stars};
use ponticello_proto::wire::{Playlist, PlaylistInfo};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use ureq::http::Response;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::{Agent, Body, Timeout};

use crate::model::{SyncError, TrackInfo};
use crate::provider::Provider;

const RESOLVE: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(5);
const SEND: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(60);
// Before it answers getPlaylists the source may write 50 plays, wait and read every playlist.
const REFRESH: Duration = Duration::from_secs(180);
// Between two reads or writes; it covers the wait for the answer, so never below ANSWER.
const IDLE: Duration = ANSWER;
// For the small replies only: a limit on an audio body would end long downloads.
const REPLY: Duration = Duration::from_secs(60);
const MAX_REPLY: u64 = 32 * 1024 * 1024;
// A download that brings nothing for this long is given up.
const STALL: Duration = Duration::from_secs(30);
const PIECE: usize = 64 * 1024;
const ATTEMPTS: u32 = 4;
const MAX_LISTENS: usize = 25;

type Wait = Box<dyn Fn(Duration, &AtomicBool) + Send + Sync>;

// The pause between attempts; it ends early when cancelled.
fn pause(wait: Duration, cancel: &AtomicBool) {
    let start = Instant::now();
    while start.elapsed() < wait && !cancel.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
}

pub struct Http {
    agent: Agent,
    bases: Vec<String>,
    // The address that last answered.
    good: Arc<AtomicUsize>,
    key: String,
    stall: Duration,
    // for a test only: instead of the time a call is given to answer
    answer: Option<Duration>,
    wait: Wait,
}

// No Debug: it holds the key.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub version: u32,
    pub instance: String,
    pub urls: Vec<String>,
    pub ca_pem: String,
    pub api_key: String,
    pub playlists: Vec<String>,
}

pub fn load_pairing(path: &Path) -> Result<Pairing, SyncError> {
    let bad = |why: String| SyncError::State(format!("{}: {why}", path.display()));
    let bytes = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
    // serde's own message can quote a value, and one value here is the key.
    let pairing: Pairing = serde_json::from_slice(&bytes)
        .map_err(|e| bad(format!("not a pairing file, line {}", e.line())))?;
    if pairing.version != 1 {
        return Err(bad(format!("pairing version {}", pairing.version)));
    }
    if pairing.urls.is_empty() {
        return Err(bad("no addresses".to_owned()));
    }
    Ok(pairing)
}

#[derive(Deserialize)]
struct Playlists {
    playlist: Vec<PlaylistInfo>,
}

impl Http {
    pub fn new(pairing: &Pairing) -> Result<Http, SyncError> {
        let bad = |why: &str| SyncError::Source(format!("pairing: {why}"));
        if pairing.urls.is_empty() {
            return Err(bad("no addresses"));
        }
        if !pairing.urls.iter().all(|url| url.starts_with("https://")) {
            return Err(bad("every address must be https"));
        }
        let ca = Certificate::from_pem(pairing.ca_pem.as_bytes())
            .map_err(|_| bad("the CA certificate cannot be read"))?;
        // rustls deprecates ring for lacking post-quantum key exchange; the runbook picks ring.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        // The pairing's CA is the only root: not the system's, not a bundled list.
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::new_with_certs(&[ca]))
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let urls = pairing.urls.iter();
        Ok(Http {
            agent: agent(tls),
            bases: urls
                .map(|url| url.trim_end_matches('/').to_owned())
                .collect(),
            good: Arc::default(),
            key: pairing.api_key.clone(),
            stall: STALL,
            answer: None,
            wait: Box::new(pause),
        })
    }

    #[doc(hidden)]
    pub fn plain(url: &str, key: &str) -> Result<Http, SyncError> {
        let base = url.trim_end_matches('/');
        let port = base.strip_prefix("http://127.0.0.1:");
        if port.and_then(|port| port.parse::<u16>().ok()).is_none() {
            let why = "plain HTTP is for 127.0.0.1 only";
            return Err(SyncError::Source(why.to_owned()));
        }
        Ok(Http {
            agent: agent(TlsConfig::default()),
            bases: vec![base.to_owned()],
            good: Arc::default(),
            key: key.to_owned(),
            stall: STALL,
            answer: None,
            wait: Box::new(pause),
        })
    }

    #[doc(hidden)]
    pub fn set_stall(&mut self, limit: Duration) {
        self.stall = limit;
    }

    #[doc(hidden)]
    pub fn set_answer(&mut self, limit: Duration) {
        self.answer = Some(limit);
    }

    #[doc(hidden)]
    pub fn set_wait(&mut self, wait: Wait) {
        self.wait = wait;
    }

    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        field: Option<(&'static str, &str)>,
        payload: Option<&str>,
    ) -> Result<T, SyncError> {
        let body = self.post(method, field).map_err(|error| match error {
            Transport::Gone(why) => self.gone(method, &why),
            Transport::Faulty(why) => self.failed(method, &why),
        })?;
        envelope::open(&body, payload).map_err(|error| match error {
            ReplyError::Api(e) if key_refused(e.code) => SyncError::RefusedKey,
            ReplyError::Api(e) => self.failed(method, &format!("error {}: {}", e.code, e.message)),
            ReplyError::Malformed(why) => self.failed(method, &format!("bad reply: {why}")),
        })
    }

    fn form<'a>(&'a self, field: Option<(&'static str, &'a str)>) -> Vec<(&'static str, &'a str)> {
        let mut form = vec![
            ("apiKey", self.key.as_str()),
            ("f", "json"),
            ("v", "1.16.1"),
            ("c", "ponticello"),
        ];
        form.extend(field);
        form
    }

    fn post(
        &self,
        method: &str,
        field: Option<(&'static str, &str)>,
    ) -> Result<Vec<u8>, Transport> {
        let answer = self.answer.unwrap_or(match method {
            "getPlaylists" => REFRESH,
            _ => ANSWER,
        });
        let mut response = ask(&self.bases, &self.good, |base| {
            self.agent
                .post(format!("{base}/rest/{method}"))
                .config()
                .timeout_recv_response(Some(answer))
                .timeout_per_read(Some(answer))
                .timeout_recv_body(Some(REPLY))
                .build()
                .send_form(self.form(field))
        })?;
        if response.status() != 200 {
            let why = format!("status {}", response.status().as_u16());
            return Err(Transport::Faulty(why));
        }
        let body = response.body_mut().with_config().limit(MAX_REPLY);
        body.read_to_vec().map_err(Transport::from)
    }

    // `held` is the rev of the song whose start is in the part.
    fn attempts(
        &self,
        track: &TrackInfo,
        part: &Path,
        held: &mut Option<String>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        let mut breaks = 0;
        loop {
            let from = kept(part, track, held.as_deref());
            match self.fetch(track, part, from, held, cancel, progress) {
                Ok(()) => return Ok(()),
                Err(Stop::WrongRange) => *held = None,
                Err(Stop::Final(error)) => return Err(error),
                Err(Stop::Broken(error)) => {
                    breaks += 1;
                    if breaks == ATTEMPTS {
                        return Err(error);
                    }
                    (self.wait)(Duration::from_secs(1 << (breaks - 1)), cancel);
                    if cancel.load(Ordering::SeqCst) {
                        return Err(SyncError::Cancelled);
                    }
                }
            }
        }
    }

    // One attempt, from byte `from`. The request and the reads run on a thread, so a silent source cannot hold the caller.
    fn fetch(
        &self,
        track: &TrackInfo,
        part: &Path,
        from: u64,
        held: &mut Option<String>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), Stop> {
        let form: Vec<(&'static str, String)> = self
            .form(Some(("id", &track.id)))
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect();
        let (agent, bases) = (self.agent.clone(), self.bases.clone());
        let good = self.good.clone();
        let (sender, pieces) = mpsc::sync_channel(1);
        let size = track.size;
        let tag = format!("\"{}\"", track.rev);
        thread::spawn(move || {
            let response = ask(&bases, &good, |base| {
                let form = form.iter().map(|(name, value)| (*name, value.as_str()));
                let mut request = agent.post(format!("{base}/rest/download"));
                if from > 0 {
                    request = request
                        .header("Range", format!("bytes={from}-"))
                        .header("If-Range", &tag);
                }
                request.send_form(form)
            });
            let read = response.map_err(|error| match error {
                Transport::Gone(why) => Failure::Broken(why),
                Transport::Faulty(why) => Failure::Faulty(why),
            });
            if let Err(why) = read.and_then(|response| read_song(response, size, from, &sender)) {
                // nobody listens after a cancel
                let _ = sender.send(Piece::Failed(why));
            }
        });
        let storage = |e: std::io::Error| Stop::Final(storage(part)(e));
        let broken = |why: &str| Stop::Broken(self.gone("download", why));
        let refused = |why: &str| Stop::Final(self.failed("download", why));
        let mut file = None;
        let mut done = 0u64;
        let mut heard = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Stop::Final(SyncError::Cancelled));
            }
            let left = self.stall.saturating_sub(heard.elapsed());
            match pieces.recv_timeout(left.min(Duration::from_secs(1))) {
                Ok(Piece::Audio(start)) => {
                    done = start;
                    file = Some(open_part(part, start).map_err(storage)?);
                    *held = Some(track.rev.clone());
                }
                Ok(Piece::Bytes(bytes)) => {
                    let Some(file) = file.as_mut() else {
                        return Err(refused("bytes before the reply"));
                    };
                    if bytes.len() as u64 > size - done {
                        return Err(refused("more bytes than the song has"));
                    }
                    file.write_all(&bytes).map_err(storage)?;
                    done += bytes.len() as u64;
                    progress(done);
                }
                Ok(Piece::End) => break,
                Ok(Piece::Failed(Failure::Broken(why))) => return Err(broken(&why)),
                Ok(Piece::Failed(Failure::Faulty(why))) => {
                    return Err(Stop::Broken(self.failed("download", &why)))
                }
                Ok(Piece::Failed(Failure::Key)) => return Err(Stop::Final(SyncError::RefusedKey)),
                Ok(Piece::Failed(Failure::Refused(why))) => return Err(refused(&why)),
                Ok(Piece::Failed(Failure::WrongRange)) => return Err(Stop::WrongRange),
                Err(RecvTimeoutError::Timeout) if heard.elapsed() < self.stall => continue,
                Err(RecvTimeoutError::Timeout) => return Err(broken("the source went silent")),
                Err(RecvTimeoutError::Disconnected) => return Err(broken("the reader stopped")),
            }
            heard = Instant::now();
        }
        match file {
            Some(file) if done == size => file.sync_all().map_err(storage),
            _ => Err(broken(&format!("{done} of {size} bytes"))),
        }
    }

    // A server can echo what it was sent, so every message passes through here.
    fn failed(&self, method: &str, message: &str) -> SyncError {
        SyncError::Source(self.text(method, message))
    }

    fn gone(&self, method: &str, message: &str) -> SyncError {
        SyncError::Unreachable(self.text(method, message))
    }

    fn text(&self, method: &str, message: &str) -> String {
        let text = format!("{method}: {message}");
        if self.key.is_empty() {
            return text;
        }
        text.replace(&self.key, "<key>")
    }
}

// The address that last answered is asked first; the next one only when nothing was sent.
fn ask(
    bases: &[String],
    good: &AtomicUsize,
    send: impl Fn(&str) -> Result<Response<Body>, ureq::Error>,
) -> Result<Response<Body>, Transport> {
    let first = good.load(Ordering::Relaxed);
    let mut why = String::new();
    for step in 0..bases.len() {
        let at = (first + step) % bases.len();
        match send(&bases[at]) {
            Ok(response) => {
                good.store(at, Ordering::Relaxed);
                return Ok(response);
            }
            Err(error) if nothing_sent(&error) => why = error.to_string(),
            Err(error) => return Err(error.into()),
        }
    }
    Err(Transport::Gone(why))
}

// Nothing was sent, so the next address may be asked. A refused certificate is not one of these.
fn nothing_sent(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => true,
        ureq::Error::Timeout(stage) => matches!(stage, Timeout::Resolve | Timeout::Connect),
        ureq::Error::Io(error) => matches!(
            error.kind(),
            ErrorKind::ConnectionRefused
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::AddrNotAvailable
        ),
        _ => false,
    }
}

// Lost or out of time, as opposed to an answer that is wrong. A refused certificate is Faulty.
enum Transport {
    Gone(String),
    Faulty(String),
}

impl From<ureq::Error> for Transport {
    fn from(error: ureq::Error) -> Transport {
        let lost = match &error {
            ureq::Error::Timeout(_) => true,
            ureq::Error::Io(io) => matches!(
                io.kind(),
                ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::BrokenPipe
                    | ErrorKind::NotConnected
                    | ErrorKind::UnexpectedEof
                    | ErrorKind::TimedOut
                    | ErrorKind::WouldBlock
            ),
            _ => false,
        };
        match lost || nothing_sent(&error) {
            true => Transport::Gone(error.to_string()),
            false => Transport::Faulty(error.to_string()),
        }
    }
}

fn key_refused(code: i32) -> bool {
    matches!(code, 40 | 44)
}

enum Piece {
    // the byte the body starts at
    Audio(u64),
    Bytes(Vec<u8>),
    End,
    Failed(Failure),
}

enum Failure {
    // may work another time
    Broken(String),
    // tried again like Broken, but the source is at fault
    Faulty(String),
    Refused(String),
    Key,
    WrongRange,
}

// why an attempt ended
enum Stop {
    Broken(SyncError),
    Final(SyncError),
    WrongRange,
}

fn storage(path: &Path) -> impl Fn(std::io::Error) -> SyncError + '_ {
    move |e| SyncError::Storage(format!("{path:?}: {e}"))
}

// A rev file vouches that the part's bytes are on the card, so it is there only between calls.
fn rev_path(part: &Path) -> PathBuf {
    let mut name = part.as_os_str().to_owned();
    name.push(".rev");
    PathBuf::from(name)
}

fn sync_folder(file: &Path) -> std::io::Result<()> {
    File::open(file.parent().unwrap_or(Path::new(".")))?.sync_all()
}

fn take_rev(part: &Path) -> std::io::Result<Option<String>> {
    let path = rev_path(part);
    let rev = fs::read_to_string(&path).ok();
    match fs::remove_file(&path) {
        Ok(()) => sync_folder(&path)?,
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(rev)
}

fn keep_rev(part: &Path, rev: &str) -> std::io::Result<()> {
    File::open(part)?.sync_all()?;
    let path = rev_path(part);
    let mut file = File::create(&path)?;
    file.write_all(rev.as_bytes())?;
    file.sync_all()?;
    sync_folder(&path)
}

// The number of bytes to keep. A rev made up from the size cannot tell two files apart.
fn kept(part: &Path, track: &TrackInfo, held: Option<&str>) -> u64 {
    let same = !track.rev.starts_with("size-") && held == Some(track.rev.as_str());
    match fs::metadata(part) {
        Ok(found) if same && found.len() < track.size => found.len(),
        _ => 0,
    }
}

fn open_part(part: &Path, start: u64) -> std::io::Result<File> {
    if start > 0 {
        File::options().append(true).open(part)
    } else {
        File::create(part)
    }
}

fn read_song(
    mut response: Response<Body>,
    size: u64,
    from: u64,
    pieces: &SyncSender<Piece>,
) -> Result<(), Failure> {
    let broken = |e: &dyn std::fmt::Display| Failure::Broken(e.to_string());
    let start = match response.status().as_u16() {
        200 => 0,
        206 if from > 0 => {
            let range = response.headers().get("content-range");
            let wanted = format!("bytes {from}-{}/{size}", size - 1);
            if range.and_then(|range| range.to_str().ok()) != Some(wanted.as_str()) {
                return Err(Failure::WrongRange);
            }
            from
        }
        status => return Err(Failure::Refused(format!("status {status}"))),
    };
    let kind = response.body().mime_type();
    if kind == Some("application/json") {
        let body = response.body_mut().with_config().limit(MAX_REPLY);
        let body = body.read_to_vec().map_err(|e| broken(&e))?;
        let message = match envelope::open::<serde_json::Value>(&body, None) {
            Err(ReplyError::Api(e)) if key_refused(e.code) => return Err(Failure::Key),
            Err(ReplyError::Api(e)) => format!("error {}: {}", e.code, e.message),
            _ => "a reply that is not audio".to_owned(),
        };
        return Err(Failure::Refused(message));
    }
    if let Some(length) = response.body().content_length() {
        if length != size - start {
            let why = format!("length {length}, wanted {}", size - start);
            return Err(Failure::Refused(why));
        }
    }
    let send = |piece| pieces.send(piece).map_err(|e| broken(&e));
    send(Piece::Audio(start))?;
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0; PIECE];
    loop {
        match reader.read(&mut buffer).map_err(|e| broken(&e))? {
            0 => return send(Piece::End),
            n => send(Piece::Bytes(buffer[..n].to_vec()))?,
        }
    }
}

fn agent(tls: TlsConfig) -> Agent {
    Agent::config_builder()
        .tls_config(tls)
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_resolve(Some(RESOLVE))
        .timeout_connect(Some(CONNECT))
        .timeout_send_request(Some(SEND))
        .timeout_send_body(Some(SEND))
        .timeout_recv_response(Some(ANSWER))
        .timeout_per_read(Some(IDLE))
        .timeout_per_write(Some(IDLE))
        .build()
        .into()
}

impl Provider for Http {
    fn ping(&self) -> Result<(), SyncError> {
        self.call("ping", None, None)
    }

    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError> {
        let reply: Playlists = self.call("getPlaylists", None, Some("playlists"))?;
        Ok(reply.playlist)
    }

    fn playlist(&self, id: &str) -> Result<Playlist, SyncError> {
        self.call("getPlaylist", Some(("id", id)), Some("playlist"))
    }

    fn download(
        &self,
        track: &TrackInfo,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), SyncError> {
        let mut held = take_rev(part).map_err(storage(part))?;
        let got = self.attempts(track, part, &mut held, cancel, progress);
        if let (Err(_), Some(rev)) = (&got, held) {
            // without a rev file the next call fetches the whole song
            let _ = keep_rev(part, &rev);
        }
        got
    }

    fn photos(&self) -> Result<Photos, SyncError> {
        self.call("ponticelloPhotos", None, Some("photos"))
    }

    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError> {
        const METHOD: &str = "ponticelloListens";
        if listens.len() > MAX_LISTENS {
            return Err(self.failed(METHOD, &format!("{} listens at once", listens.len())));
        }
        let json =
            serde_json::to_string(listens).map_err(|e| self.failed(METHOD, &e.to_string()))?;
        self.call(METHOD, Some(("listens", &json)), Some("listens"))
    }

    fn fingerprints(&self, ids: &[&str]) -> Result<Vec<SongPrint>, SyncError> {
        const METHOD: &str = "ponticelloFingerprints";
        let json = serde_json::to_string(ids).map_err(|e| self.failed(METHOD, &e.to_string()))?;
        self.call(METHOD, Some(("ids", &json)), Some("fingerprints"))
    }

    fn stars(&self, player: &[Star]) -> Result<Stars, SyncError> {
        const METHOD: &str = "ponticelloStars";
        let json =
            serde_json::to_string(player).map_err(|e| self.failed(METHOD, &e.to_string()))?;
        self.call(METHOD, Some(("stars", &json)), Some("stars"))
    }
}
