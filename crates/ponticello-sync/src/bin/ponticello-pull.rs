use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ponticello_proto::stars::Stars;
use ponticello_sync::history::History;
use ponticello_sync::http::{load_pairing, Http, Pairing};
use ponticello_sync::intake::take_in;
use ponticello_sync::model::{Event, Policy, Refusal, Sink, SyncError};
use ponticello_sync::photos::{sync_photos, PhotoReport};
use ponticello_sync::run::{run, Job, Report};
use ponticello_sync::stars::exchange;
use ponticello_sync::state::State;
use serde_json::{json, Value};

const USAGE: &str = "usage: ponticello-pull --pairing FILE --root DIR --state FILE \
[--history FILE [--listens FILE] [--boot ID --boot-ms N]] [--stars FILE --stars-out FILE] \
[--photos DIR] [--reserve BYTES] [--confirm-removals] [--lines]\n       ponticello-pull --features";
// What a program that starts this one may count on.
const FEATURES: &str = r#"{"features":["listens","stars","photos"]}"#;
// Left free on the card when --reserve does not say.
const RESERVE: u64 = 100_000_000;
// With --lines: the shortest time between two `downloading` lines.
const PACE: Duration = Duration::from_millis(500);

struct Args {
    pairing: PathBuf,
    root: PathBuf,
    state: PathBuf,
    history: Option<PathBuf>,
    listens: Option<PathBuf>,
    // the player's file and where the answer goes
    stars: Option<(PathBuf, PathBuf)>,
    photos: Option<PathBuf>,
    // the boot and the milliseconds since it, from a player that now knows the time
    boot: Option<(String, u64)>,
    reserve: u64,
    confirmed: bool,
}

// No message repeats an argument: one could be the key.
fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Args, &'static str> {
    let (mut pairing, mut root, mut state, mut reserve) = (None, None, None, None);
    let (mut history, mut listens, mut boot, mut boot_ms) = (None, None, None, None);
    let (mut stars, mut stars_out, mut photos) = (None, None, None);
    let mut confirmed = false;
    while let Some(flag) = args.next() {
        let slot = match flag.to_str() {
            Some("--lines") => continue,
            Some("--confirm-removals") => {
                confirmed = true;
                continue;
            }
            Some("--pairing") => &mut pairing,
            Some("--root") => &mut root,
            Some("--state") => &mut state,
            Some("--reserve") => &mut reserve,
            Some("--history") => &mut history,
            Some("--listens") => &mut listens,
            Some("--stars") => &mut stars,
            Some("--stars-out") => &mut stars_out,
            Some("--photos") => &mut photos,
            Some("--boot") => &mut boot,
            Some("--boot-ms") => &mut boot_ms,
            _ => return Err("unknown argument"),
        };
        let value = args.next().ok_or("an option has no value")?;
        if slot.replace(value).is_some() {
            return Err("an option is given twice");
        }
    }
    let reserve = match reserve {
        Some(text) => text
            .to_str()
            .and_then(|text| text.parse().ok())
            .ok_or("--reserve takes a number of bytes")?,
        None => RESERVE,
    };
    let boot = match (boot, boot_ms) {
        (None, None) => None,
        (Some(id), Some(ms)) => Some((
            id.into_string().map_err(|_| "--boot takes a text")?,
            ms.to_str()
                .and_then(|text| text.parse().ok())
                .ok_or("--boot-ms takes a number of milliseconds")?,
        )),
        _ => return Err("--boot and --boot-ms go together"),
    };
    if history.is_none() && (listens.is_some() || boot.is_some()) {
        return Err("--listens and --boot need --history");
    }
    let stars = match (stars, stars_out) {
        (None, None) => None,
        (Some(file), Some(out)) => Some((file.into(), out.into())),
        _ => return Err("--stars and --stars-out go together"),
    };
    Ok(Args {
        pairing: pairing.ok_or("--pairing is missing")?.into(),
        root: root.ok_or("--root is missing")?.into(),
        state: state.ok_or("--state is missing")?.into(),
        history: history.map(PathBuf::from),
        listens: listens.map(PathBuf::from),
        stars,
        photos: photos.map(PathBuf::from),
        boot,
        reserve,
        confirmed,
    })
}

struct Quiet;

impl Sink for Quiet {
    fn event(&self, _event: Event) {}
}

// What a program reads: one JSON object on each line. A reader that is gone is not an error.
#[derive(Default)]
struct Lines {
    key: String,
    downloading: Cell<Option<Instant>>,
    held: Held,
}

// What the last line of the program said it is playing, and what comes after it.
type Held = Arc<Mutex<(Option<String>, Option<String>)>>;

impl Lines {
    fn say(&self, line: Value) {
        let mut text = line.to_string();
        if !self.key.is_empty() {
            text = text.replace(&self.key, "<key>");
        }
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{text}").and_then(|()| out.flush());
    }
}

impl Sink for Lines {
    fn playing(&self) -> Option<String> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.0.clone()
    }

    fn next(&self) -> Option<String> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.1.clone()
    }

    fn event(&self, event: Event) {
        self.say(match event {
            Event::Checking => json!({"event": "checking"}),
            Event::Comparing { done, of } => {
                json!({"event": "comparing", "done": done, "of": of})
            }
            Event::Planned {
                downloads,
                bytes,
                removals,
            } => json!({
                "event": "planned", "downloads": downloads, "bytes": bytes, "removals": removals,
            }),
            Event::Downloading { done, of, bytes } => {
                let soon = self.downloading.get().is_some_and(|at| at.elapsed() < PACE);
                if soon && done < of {
                    return;
                }
                self.downloading.set(Some(Instant::now()));
                json!({"event": "downloading", "done": done, "of": of, "bytes": bytes})
            }
            Event::Finishing => json!({"event": "finishing"}),
            Event::Photos { done, of } => json!({"event": "photos", "done": done, "of": of}),
        });
    }
}

// `{"playing": path or null, "next": path or null}`; without `playing` a line says nothing.
fn heard(line: &[u8], held: &Held) {
    let Ok(Value::Object(said)) = serde_json::from_slice(line) else {
        return;
    };
    let now = match said.get("playing") {
        Some(Value::String(path)) => Some(path.clone()),
        Some(Value::Null) => None,
        _ => return,
    };
    let next = said.get("next").and_then(Value::as_str).map(str::to_owned);
    *held.lock().unwrap_or_else(PoisonError::into_inner) = (now, next);
}

// `cancel` and the end of input cancel. Never joined: it ends with the process.
fn listen(cancel: Arc<AtomicBool>, held: Held) {
    thread::spawn(move || {
        for line in std::io::stdin().lock().split(b'\n') {
            match line {
                Ok(line) if line.trim_ascii() == b"cancel" => break,
                Ok(line) => heard(&line, &held),
                Err(_) => break,
            }
        }
        cancel.store(true, Ordering::SeqCst);
    });
}

fn done(report: &Report) -> Value {
    json!({
        "result": "done", "added": report.added, "removed": report.removed,
        "playlists": report.playlists, "kept": report.kept, "deferred": report.deferred,
        "stale": report.stale, "listens_sent": report.listens_sent,
        "listens_unapplied": report.listens_unapplied,
        "listens_failed": report.listens_failed,
        "listens_refused": report.listens_refused,
    })
}

fn word(why: &str, text: &str) -> Value {
    json!({"result": "failed", "why": why, "text": text})
}

fn failed(error: SyncError) -> Value {
    let why = match &error {
        SyncError::Refused(Refusal::NoSpace { needed, free }) => {
            return json!({"result": "failed", "why": "no_space", "needed": needed, "free": free})
        }
        SyncError::Refused(Refusal::OverBudget { needed, budget }) => {
            return json!({
                "result": "failed", "why": "over_budget", "needed": needed, "budget": budget,
            })
        }
        SyncError::Refused(Refusal::ManyRemovals { count, of }) => {
            return json!({"result": "failed", "why": "many_removals", "count": count, "of": of})
        }
        SyncError::Source(_) => "source",
        SyncError::Unreachable(_) => "unreachable",
        SyncError::RefusedKey => "refused_key",
        SyncError::SourceMoved => "source_moved",
        SyncError::WrongSource => "wrong_source",
        SyncError::Storage(_) => "storage",
        SyncError::State(_) => "state",
        SyncError::Busy => "busy",
        SyncError::Cancelled => "cancelled",
    };
    word(why, &explain(error).1)
}

// Before any request, so that a sync that finds no Mac still keeps the listens.
// True when some could not be taken in or dated; only a failure of the state is an error.
fn keep(args: &Args, pairing: &Pairing) -> Result<bool, SyncError> {
    let Some(history) = &args.history else {
        return Ok(false);
    };
    if args.listens.is_none() && args.boot.is_none() {
        return Ok(false);
    }
    // The card is not locked here, so no state is made: without one the file waits.
    let made = fs::metadata(&args.state).is_ok_and(|state| state.len() > 0);
    let waiting = match &args.listens {
        Some(file) if made => {
            let state = State::open(&args.state, &pairing.instance)?;
            // Read here first, where a failure still ends the sync.
            state.intents()?;
            state.tracks()?;
            state.past()?;
            Some((file, state))
        }
        _ => None,
    };
    let Ok(mut history) = History::open(history) else {
        return Ok(true);
    };
    let taken = waiting.is_none_or(|(file, state)| take_in(file, &state, &mut history).is_ok());
    let dated = args.boot.as_ref().is_none_or(|(boot, ms)| {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = since.map_or(0, |since| since.as_secs());
        let now = i64::try_from(now).unwrap_or(i64::MAX);
        history.date(boot, *ms, now).is_ok()
    });
    Ok(!(taken && dated))
}

fn free(path: &Path) -> Result<u64, SyncError> {
    let space =
        rustix::fs::statvfs(path).map_err(|e| SyncError::Storage(format!("{path:?}: {e}")))?;
    Ok(space.f_bavail.saturating_mul(space.f_frsize))
}

fn sync(
    args: &Args,
    pairing: &Pairing,
    http: &Http,
    cancel: &AtomicBool,
    sink: &dyn Sink,
) -> Result<Report, SyncError> {
    // Asked of the root itself, which also fails for a root that is not there.
    let free_bytes = free(&args.root)?;
    let job = Job {
        root: &args.root,
        state_file: &args.state,
        instance: &pairing.instance,
        playlists: &pairing.playlists,
        policy: Policy {
            free_bytes,
            reserve_bytes: args.reserve,
            budget_bytes: None,
            removals_confirmed: args.confirmed,
        },
        history: args.history.as_deref(),
    };
    run(&job, http, cancel, sink)
}

// Only after a sync that ended well and gave up its lock. `None`: not exchanged.
fn exchange_stars(
    args: &Args,
    (file, out): &(PathBuf, PathBuf),
    pairing: &Pairing,
    http: &Http,
    cancel: &AtomicBool,
) -> Option<Stars> {
    if cancel.load(Ordering::SeqCst) {
        return None;
    }
    let state = State::open(&args.state, &pairing.instance).ok()?;
    exchange(file, out, &state, http).ok()
}

// With the four fields about stars, which are there only when they were asked for.
fn starred(mut line: Value, stars: Option<&Stars>) -> Value {
    let (given, written, waiting) = stars.map_or((0, 0, 0), |stars| {
        (stars.given.len(), stars.written, stars.waiting)
    });
    line["stars_given"] = json!(given);
    line["stars_written"] = json!(written);
    line["stars_waiting"] = json!(waiting);
    line["stars_failed"] = json!(stars.is_none());
    line
}

fn star_summary(stars: &Stars) -> String {
    let mut text = String::new();
    if !stars.given.is_empty() {
        let given = counted(stars.given.len(), "star");
        text.push_str(&format!("\n{given} from the Mac"));
    }
    if stars.waiting > 0 {
        let waiting = counted(stars.waiting as usize, "star");
        text.push_str(&format!("\n{waiting} waiting for Music"));
    }
    text
}

// With the four fields about photos, which are there only when they were asked for.
fn pictured(mut line: Value, photos: Option<&PhotoReport>) -> Value {
    let (added, removed, left) = photos.map_or((0, 0, 0), |photos| {
        (photos.added, photos.removed, photos.failed)
    });
    line["photos_added"] = json!(added);
    line["photos_removed"] = json!(removed);
    line["photos_left"] = json!(left);
    line["photos_failed"] = json!(photos.is_none());
    line
}

fn explain(error: SyncError) -> (u8, String) {
    match error {
        SyncError::Refused(Refusal::NoSpace { needed, free }) => (
            3,
            format!("not enough space: {needed} bytes needed, {free} free"),
        ),
        SyncError::Refused(Refusal::OverBudget { needed, budget }) => (
            3,
            format!("over the budget: {needed} bytes needed, {budget} allowed"),
        ),
        SyncError::Refused(Refusal::ManyRemovals { count, of }) => (
            3,
            format!("{count} of {of} songs would be removed; add --confirm-removals"),
        ),
        SyncError::Source(why) => (4, why),
        SyncError::Unreachable(why) => (4, why),
        SyncError::RefusedKey => (4, "the key was refused".to_owned()),
        SyncError::SourceMoved => (4, "the source changed during the sync".to_owned()),
        SyncError::WrongSource => (1, "the state file is of another source".to_owned()),
        SyncError::Storage(why) | SyncError::State(why) => (1, why),
        SyncError::Busy => (1, "another sync is running".to_owned()),
        SyncError::Cancelled => (1, "cancelled".to_owned()),
    }
}

fn counted(count: usize, what: &str) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {what}{s}")
}

fn summary(report: &Report, with_history: bool) -> String {
    let mut text = format!(
        "+{}, -{}, {}",
        counted(report.added, "track"),
        report.removed,
        counted(report.playlists, "playlist")
    );
    if report.stale {
        text.push_str("\nthe source is out of date: nothing was removed");
    }
    for path in &report.kept {
        text.push_str(&format!("\nkept as it is: {path}"));
    }
    if with_history && report.listens_sent > 0 {
        let sent = counted(report.listens_sent, "listen");
        text.push_str(&format!("\n{sent} sent"));
    }
    if with_history && report.listens_refused > 0 {
        let refused = counted(report.listens_refused, "listen");
        text.push_str(&format!("\n{refused} not accepted by the Mac"));
    }
    if with_history && report.listens_unapplied > 0 {
        let waiting = report.listens_unapplied;
        text.push_str(&format!("\n{waiting} waiting for Music"));
    }
    if report.listens_failed {
        text.push_str("\nthe plays could not be handed over: they wait for the next sync");
    }
    text
}

fn main() -> ExitCode {
    let given: Vec<OsString> = std::env::args_os().skip(1).collect();
    if given.len() == 1 && given[0] == "--features" {
        let _ = writeln!(std::io::stdout(), "{FEATURES}");
        return ExitCode::SUCCESS;
    }
    let lines = given
        .iter()
        .any(|arg| arg == "--lines")
        .then(Lines::default);
    let args = match parse(given.into_iter()) {
        Ok(args) => args,
        Err(why) => {
            match &lines {
                Some(lines) => lines.say(word("arguments", why)),
                None => eprintln!("{why}\n{USAGE}"),
            }
            return ExitCode::from(2);
        }
    };
    // A pairing that cannot be used is not a fault of the source.
    let paired = load_pairing(&args.pairing)
        .and_then(|pairing| Http::new(&pairing).map(|http| (pairing, http)));
    let (pairing, http) = match paired {
        Ok(paired) => paired,
        Err(error) => {
            let (code, why) = explain(error);
            match &lines {
                Some(lines) => lines.say(word("not_paired", &why)),
                None => eprintln!("{why}"),
            }
            return ExitCode::from(code);
        }
    };
    // Paths and replies can hold anything, so every line is cleared of the key.
    let clear = |text: String| match pairing.api_key.as_str() {
        "" => text,
        key => text.replace(key, "<key>"),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let lines = lines.map(|lines| Lines {
        key: pairing.api_key.clone(),
        ..lines
    });
    let sink: &dyn Sink = match &lines {
        Some(lines) => {
            listen(cancel.clone(), lines.held.clone());
            lines
        }
        None => &Quiet,
    };
    let synced = keep(&args, &pairing).and_then(|not_kept| {
        let mut report = sync(&args, &pairing, &http, &cancel, sink)?;
        report.listens_failed |= not_kept;
        Ok(report)
    });
    match synced {
        Ok(report) => {
            let stars = args
                .stars
                .as_ref()
                .map(|files| exchange_stars(&args, files, &pairing, &http, &cancel));
            // `None` inside: asked for and not done.
            let photos = args.photos.as_ref().map(|folder| {
                let free = || free(folder).unwrap_or(0);
                sync_photos(folder, &http, &free, args.reserve, &cancel, sink).ok()
            });
            match &lines {
                Some(lines) => {
                    let mut line = done(&report);
                    if let Some(stars) = &stars {
                        line = starred(line, stars.as_ref());
                    }
                    if let Some(photos) = &photos {
                        line = pictured(line, photos.as_ref());
                    }
                    lines.say(line);
                }
                None => {
                    let mut text = summary(&report, args.history.is_some());
                    if let Some(Some(stars)) = &stars {
                        text.push_str(&star_summary(stars));
                    }
                    if let Some(Some(photos)) = &photos {
                        let added = counted(photos.added, "photo");
                        text.push_str(&format!("\n{added} added, {} removed", photos.removed));
                    }
                    println!("{}", clear(text));
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let (code, why) = explain(error.clone());
            match &lines {
                Some(lines) => lines.say(failed(error)),
                None => eprintln!("{}", clear(why)),
            }
            ExitCode::from(code)
        }
    }
}
