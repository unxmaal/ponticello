# Runbook: ponticello

**Implements:** `PLAN.md`. Section 1.1 lists where this file differs; there this file wins. Any other conflict: stop and ask.
**Status:** 2026-12-26, written, read cold by two fresh readers and corrected, not started. 2026-12-27: stages H and Q added and the contract changed for them; read cold once and corrected. 2026-12-30: most of it is built; tasks stay here as the record of what each part must do. Steps with `br` need the maintainer's tracker, which is not in the repository.

Part 1 is for everyone. Part 2 is the contract that all code must match. Part 3 is the task list. A worker reads Parts 1 and 2 and its own task, nothing else: `uv run tools/runbook.py show ID` prints exactly that.

# Part 1: How to work

## 1.1 Decisions that differ from the plan

1. **No Navidrome.** The owner does not want to run it. Tests use our own bridge and a fault server. Support for other servers waits until someone needs it.
2. **No curl.** The player uses `ureq` with `rustls` and `ring`, blocking, on a worker thread. No tokio in `ponticello-sync`.
3. **A private CA, not a pinned key.** The bridge makes its own CA. The player trusts that CA and nothing else. Proved on localhost 2026-12-26: right CA works, other CA is refused.
4. **A lost location is never a removal.** On 2026-12-26 Music.app lost 23,823 of 24,501 file locations while every file was safe on the music drive. Such tracks are *held*: the player keeps what it has.
5. **More than one media root.** Some tracks live in `/Volumes/MUSIC/Music/albums`.
6. **Locations come from `fileTracks`.** Asking `tracks.location()` fails for the whole playlist when one member is cloud-only (seen 2026-12-26).
7. **GitHub holds `main`.** Since 2026-12-30 it is public. The maintainer's own work needs no pull request. Open work is in GitHub issues. `br`, on the maintainer's machine, only hands out the tasks of this runbook.
8. **The player side must work without root.**
9. **Plays and skips are core, not optional.** The owner's smart playlists rotate: a song leaves when it is played or skipped and comes back later. Without the way back to Music.app they stand still. Section 8 of the plan is done in stage H, before the button. Ratings came last, in stage V (the owner, 2026-12-29: both ways, writing into Music.app off until they say so).
10. **Two histories of our own.** The player keeps each listen as raw facts; the Mac keeps a copy in a ledger. What counts as a play or a skip is decided later, from those facts. If Apple stops keeping these numbers, nothing is lost.
11. **Music.app decides first, our own rules second.** Stage H feeds Music.app and lets it work out its smart playlists. Stage Q is our own rule engine, tested against Music.app's answers.
12. **A skip is what Music.app calls a skip.** See 2.5. The owner decided this on 2026-12-27.
13. **The aim is the same answer as Music.app, not a good playlist.** A real playlist used for a comparison may hold mistakes, some on purpose; nobody corrects its rules or tunes the code to it.
14. **The Y2Reborn session does all work in Y2Reborn.** That is the coding agent that works on the player's program. The owner decided this on 2026-12-27. Nobody working from this runbook changes that repository, its tracker or its branches. We deliver the crates `ponticello-sync` and `ponticello-rules` and a written request; they plan, write and land their side.

## 1.2 Places

| What | Where |
|---|---|
| Repository | The main checkout, called `REPO` below |
| Worktrees | `REPO/tmp/wt/<ID>`, branch `task/<ID>` |
| Cargo output | `REPO/tmp/target/<ID>`, one for each task: Cargo gives a crate the same file names in every worktree, so a shared folder can test another task's code |
| Toolchain | `rustup run 1.99.0 cargo`, called `cargo` below |

Cargo reads its settings from the current folder. Run it from inside the worktree, in a subshell: `( cd REPO/tmp/wt/B7 && rustup run 1.99.0 cargo test ... )`. Run from inside Y2Reborn it sees only that repository's vendored crates and fails with "could not be found in registry index".

## 1.3 A worker's steps

1. From REPO: `br list --all --limit 0 --json`; `<issue>` is the one whose `external_ref` is your task ID. `br update <issue> --claim --actor <your name>`, then in one command `git -C REPO fetch --all && git -C REPO worktree add REPO/tmp/wt/ID -b task/ID main`. Work only there. Write no file under `/tmp`; use `REPO/tmp/`.
2. `export CARGO_TARGET_DIR=REPO/tmp/target/ID` in every shell.
3. **Red.** Write every test named under **Red**, in the test file under **Files**. In the source file write only stubs: the signatures from Part 2 with `todo!()` as the body. Start the names of a stub's unused parameters with `_`, or clippy refuses a stub that a later task fills. Run **Test**. Each new test must fail, and the output must hold the text under **Fails with**. A compile error is not a red. Commit: `red: ID what`.
4. **Green.** The smallest change that passes. Do not touch any test file. Commit: `green: ID what`.
5. **Break it.** For each test, damage the new code once, see that test fail, and undo it by editing. Commit nothing from this step.
6. `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings`.
7. `uv run tools/runbook.py check ID` from REPO. Fix what it refuses, or report.
8. Report: the two commits, one red failure line, the green summary line, what you broke in step 5, and anything you had to guess.

A `check` task has no red and green. It ends in one commit `check: ID what`. An `owner` task has no branch.

## 1.4 Rules

- Exactly two commits for a `code` task, one for a `check` task. Amend your own commit if you must; never someone else's.
- Change only the files under **Files**. If you need another, or a name does not exist, stop and report. Do not redesign.
- Tests go in `crates/<crate>/tests/`, never in a source file.
- A test you did not write fails: stop and report. Two failed attempts at the same error: stop and report.
- Test names are exactly as given. Test what the sentence after the name says, with the values it gives.
- Tests marked *(guard)* may already pass at red. All others must fail.
- No sleeping in tests to wait for something. No real network except 127.0.0.1. No Music.app, no music drive, except in tasks that say so.
- Temporary files in tests come from `tempfile::tempdir()`.
- One terse comment line where code is not obvious. No new `.md` files. No `unsafe`. No `unwrap` or `expect` outside tests.
- Never: `git stash`, `git add -A`, `git push`, `git restore`, `sudo`, deleting files you did not make, ending processes you did not start.
- Nothing writes to the music drive. Ever. Nothing writes to Music.app except the four history fields, and only in H1, in H15, and through `Counts::set` when `write_history` is true; and except the stars, only through `Stars::set` when `write_stars` is true. No test writes to the real Music.app.
- Never report a result you did not see.

## 1.5 The coordinator's loop

1. `br ready`. Take tasks whose **Needs** are closed. Three workers at most.
2. Give the worker the output of `show ID` and nothing else.
3. When it reports, read the diff. Ask: would these tests catch a plausible wrong version? If not, send it back.
4. `uv run tools/runbook.py land ID`. It runs the check again, merges by fast-forward and closes the issue. If `main` has moved: `git -C REPO/tmp/wt/ID rebase main`, then land again.
5. Two returned attempts: do it yourself or rewrite the task.
6. A defect found on the way becomes a new task here, before it is fixed. `uv run tools/runbook.py seed` makes its issue and brings all Needs up to date.

`haiku` tasks are pure functions with given values. `sonnet` tasks have I/O, threads or an outside library. `coordinator` tasks need judgment. `owner` tasks need the owner.

# Part 2: The contract

## 2.1 Crates

| Crate | Holds |
|---|---|
| `ponticello-proto` | IDs, JSON shapes, hex, dates, listens |
| `ponticello-rules` | smart playlist rules: pure, no I/O, no clock |
| `ponticello-bridge` | the Mac service, binary `ponticello-bridge` |
| `ponticello-sync` | the player's engine, binary `ponticello-pull`; never tokio outside tests |
| `ponticello-testkit` | fakes and the fault server, for tests only |

Each module below is one source file. P1 creates them all and declares them in `lib.rs`, so later tasks never edit `lib.rs`.

## 2.2 `ponticello-proto`

```rust
// hex.rs
pub fn hex(bytes: &[u8]) -> String;              // lower case
pub fn sha256_hex(bytes: &[u8]) -> String;       // 64 characters

// ids.rs   ("8hex" below always means the first 8 characters of sha256_hex)
pub enum IdKind { Track, Playlist }
pub fn make_id(kind: IdKind, instance: &str, pid: &str) -> String; // "tr-<instance>-<pid>" or "pl-..."
pub fn parse_id(kind: IdKind, instance: &str, id: &str) -> Option<String>; // the pid
// instance: 8 lower-case hex. pid: Music's 16 hex digits, always written in upper case.

// dates.rs
pub fn iso(unix_seconds: i64) -> String;         // "2026-12-26T21:05:56Z"

// wire.rs   all structs: Debug, Clone, PartialEq, Serialize, Deserialize, camelCase
pub struct Song {
    pub id: String, pub is_dir: bool, pub title: String, pub artist: String,
    pub album: String, pub display_album_artist: String, pub track: u32,
    pub disc_number: u32, pub duration: u32, pub size: u64, pub suffix: String,
    pub content_type: String, pub ponticello_rev: Option<String>,
}
pub struct Absent { pub id: String, pub title: String, pub reason: String, pub position: u32 }
pub struct SnapshotInfo {
    pub generation: String, pub as_of: i64, pub stale: bool,
    pub held: Vec<Absent>, pub skipped: Vec<Absent>,
    pub unapplied: u32,                           // listens not yet in Music.app
}
pub struct PlaylistInfo {
    pub id: String, pub name: String, pub song_count: u32, pub duration: u32,
    pub created: String, pub changed: String,
}
pub struct Playlist {
    #[serde(flatten)] pub info: PlaylistInfo,
    pub entry: Vec<Song>, pub ponticello: Option<SnapshotInfo>,
}
pub struct ApiError { pub code: i32, pub message: String }

// listen.rs   (types: as wire.rs; the rest is explained in 2.5)
pub enum End { Finished, Next, Other }           // "finished", "next", "other"
pub struct Listen {
    pub id: String,                              // 32 lower-case hex, random, made once by the player
    pub track: String,                           // a track ID
    pub started: i64, pub ended: i64,            // Unix seconds
    pub duration_ms: u64, pub left_at_ms: u64,   // length of the song; position when it ended
    pub end: End,
}
pub struct Receipt { pub stored: Vec<String>, pub refused: Vec<String> }   // listen ids
pub enum Outcome { Play, Skip, Nothing }
pub fn outcome(listen: &Listen) -> Outcome;

// envelope.rs
pub fn ok(key: Option<&str>, value: serde_json::Value) -> serde_json::Value;
pub fn failed(code: i32, message: &str) -> serde_json::Value;
pub enum ReplyError { Api(ApiError), Malformed(String) }
pub fn open<T: DeserializeOwned>(body: &[u8], key: Option<&str>) -> Result<T, ReplyError>;
```

On reading, every field of `Song` except `id` and `title`, and the fields `entry`, `held`, `skipped` and `unapplied`, may be missing and take their default. On writing, `None` is left out.

`position` is the zero-based place in the full playlist, counting every member.

Every reply is JSON, HTTP status 200 even for an error (except 206, 416 and audio), and has this frame:

```json
{"subsonic-response":{"status":"ok","version":"1.16.1","type":"ponticello","serverVersion":"0.1.0","openSubsonic":true}}
```

An error has `"status":"failed"` and `"error":{"code":44,"message":"..."}`. Codes: 0 general, 10 parameter missing, 42 this way to sign in is not supported, 43 two ways to sign in at once, 44 wrong API key, 70 not found.

## 2.3 `ponticello-bridge`

```rust
// config.rs   (TOML)
pub struct Config {
    pub instance: String, pub listen: String, pub names: Vec<String>,
    pub playlists: Vec<String>, pub api_key_sha256: String,
    pub launch_music: bool, pub write_history: bool, pub roots: Vec<RootConfig>,
}
pub struct RootConfig { pub path: PathBuf, pub volume_uuid: String }
pub fn parse_config(text: &str) -> Result<Config, String>;

// library.rs   (types and trait only)
pub struct RawTrack {
    pub pid: String, pub name: String, pub artist: String, pub album: String,
    pub album_artist: String, pub track: u32, pub disc: u32, pub seconds: f64,
    pub size: u64, pub kind: String, pub class: String, pub location: Option<String>,
}
pub struct RawPlaylist { pub pid: String, pub name: String, pub tracks: Vec<RawTrack> }
pub enum LibraryError { NotAllowed, NotRunning, Timeout, PlaylistMissing(String), Failed(String) }
pub trait Library: Send + Sync {
    fn list(&self) -> Result<Vec<(String, String)>, LibraryError>;   // (pid, name)
    fn playlist(&self, pid: &str) -> Result<RawPlaylist, LibraryError>;
}

// music.rs   (JSON below)
pub fn parse_list(json: &str) -> Result<Vec<(String, String)>, LibraryError>;
pub fn parse_playlist(json: &str) -> Result<RawPlaylist, LibraryError>;
pub fn error_from_stderr(stderr: &str, pid: &str) -> LibraryError;

// osa.rs
pub struct MusicApp { pub program: PathBuf, pub timeout: Duration, pub launch: bool }
impl Library for MusicApp { .. }                  // runs program with music.js on standard input

// volumes.rs
pub trait Volumes: Send + Sync { fn uuid(&self, path: &Path) -> Result<String, RootError>; }
pub fn uuid_from_plist(plist: &[u8]) -> Option<String>;   // key VolumeUUID
pub fn device_from_df(output: &str) -> Option<String>;    // "/dev/disk11s1"
pub struct Diskutil;                              // /bin/df -P PATH, then /usr/sbin/diskutil info -plist DEVICE

// roots.rs
pub enum RootError { NotMounted(PathBuf), WrongVolume(PathBuf), Outside, NotAFile, Io(String) }
pub struct Opened { pub file: File, pub size: u64, pub mtime: i64 }
impl Opened { pub fn rev(&self) -> String; }      // "<size>-<mtime>"
pub struct Roots { .. }
impl Roots {
    pub fn new(roots: Vec<RootConfig>, volumes: Box<dyn Volumes>) -> Roots;
    pub fn verify(&self) -> Result<(), RootError>;
    pub fn open(&self, path: &Path) -> Result<Opened, RootError>;
}

// snapshot.rs
pub struct Snapshot {
    pub instance: String, pub generation: String, pub as_of: i64,
    pub playlists: Vec<Playlist>,                 // proto's; its ponticello field is None here
    pub absent: BTreeMap<String, (Vec<Absent>, Vec<Absent>)>,  // playlist id -> (held, skipped)
    pub paths: BTreeMap<String, PathBuf>,         // track id -> file
}
pub enum SnapshotError { Drive(RootError), LooksBroken { held: usize, of: usize } }
pub fn build(raw: &[RawPlaylist], roots: &Roots, instance: &str, now: i64)
    -> Result<Snapshot, SnapshotError>;
pub fn generation(playlists: &[Playlist], absent: &BTreeMap<String, (Vec<Absent>, Vec<Absent>)>)
    -> String;

// store.rs
pub fn save(path: &Path, snapshot: &Snapshot) -> std::io::Result<()>;
pub fn load(path: &Path, instance: &str) -> Option<Snapshot>;

// source.rs
pub enum SourceError { Drive(String), Library(String), LooksBroken(String) }
pub struct Served { pub snapshot: Arc<Snapshot>, pub stale: bool, pub unapplied: u32 }
pub struct Source { .. }
impl Source {
    pub fn new(library: Box<dyn Library>, roots: Arc<Roots>, config: &Config, file: PathBuf,
               clock: Box<dyn Fn() -> i64 + Send + Sync>) -> Source;
    pub fn refresh(&self) -> Result<Served, SourceError>;   // at most every 60 seconds
    pub fn latest(&self) -> Option<Served>;                 // never asks Music
    pub fn with_history(self, ledger: Ledger, counts: Option<Box<dyn Counts>>,
                        pause: Box<dyn Fn() + Send + Sync>) -> Source;   // see 2.5, order at a refresh
    pub fn take_listens(&self, listens: &[Listen]) -> Result<Receipt, String>;
}

// changes.rs   (pure)
pub struct Facts { pub plays: u32, pub last_play: Option<i64>, pub skips: u32, pub last_skip: Option<i64> }
pub struct Change { pub pid: String, pub kind: Outcome, pub add: u32, pub at: i64, pub listens: Vec<String> }
pub struct Step {
    pub pid: String, pub kind: Outcome, pub listens: Vec<String>,
    pub count_before: u32, pub date_before: Option<i64>, pub count_after: u32, pub date_after: i64,
}
pub enum Verdict { NotDone, HalfDone, Done, Doubt }
pub fn changes(listens: &[Listen], instance: &str) -> (Vec<Change>, Vec<String>); // (changes, ids that are Nothing)
pub fn step(change: &Change, now: &Facts) -> Step;
pub fn verdict(step: &Step, now: &Facts) -> Verdict;

// ledger.rs
pub enum Mark { Done, Nothing, Gone, Doubt }
pub struct Ledger { .. }                          // SQLite, Send + Sync
impl Ledger {
    pub fn open(path: &Path, instance: &str) -> Result<Ledger, String>;
    pub fn add(&self, listens: &[Listen]) -> Result<Receipt, String>;
    pub fn pending(&self) -> Result<Vec<Listen>, String>;          // no mark, and in no open step
    pub fn mark(&self, ids: &[String], mark: Mark) -> Result<(), String>;
    pub fn begin(&self, step: &Step) -> Result<i64, String>;
    pub fn steps(&self) -> Result<Vec<(i64, Step)>, String>;       // the open ones
    pub fn finish(&self, n: i64, mark: Mark) -> Result<(), String>; // marks its listens
    pub fn abandon(&self, n: i64) -> Result<(), String>;           // its listens are pending again
    pub fn mark_of(&self, id: &str) -> Result<Option<Mark>, String>;
    pub fn tally(&self) -> Result<(u32, u32), String>;             // (no mark, Doubt)
}

// counts.rs   (trait; and MusicApp implements it with history.js)
pub trait Counts: Send + Sync {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError>; // absent: gone
    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError>;
}

// apply.rs
pub fn apply(ledger: &Ledger, counts: &dyn Counts, instance: &str) -> Result<(), String>;

// auth.rs
pub fn check(params: &HashMap<String, String>, api_key_sha256: &str) -> Result<(), ApiError>;

// range.rs
pub enum Range { Whole, From(u64), Bad }
pub fn parse_range(header: Option<&str>, if_range: Option<&str>, rev: &str, size: u64) -> Range;

// routes.rs
pub struct App { pub source: Source, pub roots: Arc<Roots>, pub config: Config }
pub fn router(app: Arc<App>) -> axum::Router;

// certs.rs
pub struct Pem { pub cert: String, pub key: String }
pub fn make_ca() -> Result<Pem, String>;
pub fn make_leaf(ca: &Pem, names: &[String]) -> Result<Pem, String>;
pub fn ensure(dir: &Path, names: &[String]) -> Result<(String, Pem), String>; // (CA cert, leaf)

// pairing.rs   (JSON, camelCase)
pub struct Pairing {
    pub version: u32, pub instance: String, pub urls: Vec<String>, pub ca_pem: String,
    pub api_key: String, pub playlists: Vec<String>,        // playlist ids
}
pub fn new_key() -> Result<String, String>;       // 32 random bytes as hex
pub fn urls(names: &[String], port: u16) -> Vec<String>;

// agent.rs
pub fn launch_agent(program: &Path, state: &Path, log: &Path) -> String;  // a plist
```

**What `music.js` prints.** For `list`:

```json
[["AAAAAAAAAAAAAAAA","Y2 Sync"],["BBBBBBBBBBBBBBBB","Ärzte"]]
```

For `playlist`, one column for each field, and `files` for the file tracks only:

```json
{"pid":"AAAAAAAAAAAAAAAA","name":"Y2 Sync","tracks":{"pid":["1111111111111111","2222222222222222"],"name":["One","Two"],"artist":["A","B"],"album":["X","Y"],"albumArtist":["","B"],"track":[1,2],"disc":[1,1],"seconds":[1.5,2.5],"size":[10,20],"kind":["MPEG audio file","MPEG audio file"],"class":["fileTrack","sharedTrack"]},"files":{"1111111111111111":"/m/one.mp3"}}
```

**What happens to each playlist member**, first match wins:

| Member | Goes to | Reason |
|---|---|---|
| `class` is not `fileTrack` | skipped | `notAFile` |
| `location` is `None` | held | `noLocation` |
| suffix is `m4p` | skipped | `drm` |
| suffix is not one of mp3 m4a flac wav aif aiff ogg opus | skipped | `unsupported` |
| `Roots::open` says `Outside` | held | `outsideRoots` |
| `Roots::open` fails in another way | held | `unreadable` |
| otherwise | an entry | |

*Skipped* is permanent: the player may remove it. *Held* is doubt: the player keeps what it has. A song outside the roots is doubt, because Music.app moved its media folder by itself on 2026-12-26: a library that points elsewhere must look broken, not empty.

**LooksBroken:** at least 5 file tracks are held and they are more than a tenth of all file tracks. Then there is no snapshot at all.

**Refresh:** `Drive` and `LooksBroken` are always errors. A `Library` error serves the last snapshot with `stale: true`, or is an error if there is none. Neither an error nor a stale answer counts as a refresh: the next call asks Music again.

**Methods:** `ping`, `getOpenSubsonicExtensions` (needs no key), `getPlaylists` (calls `refresh`), `getPlaylist`, `getSong`, `download` (these call `latest`), `ponticelloListens` (calls `take_listens`). All take GET and POST, with and without `.view`, except `ponticelloListens`, which answers GET with code 0. Parameters come from the query and from a form body; the body wins. The player always uses POST so the key is never in a URL.

The item asked for is the parameter `id`. Payload keys: `openSubsonicExtensions` (a list of `{"name","versions"}`), `playlists` (`{"playlist":[...]}`), `playlist`, `song`, `listens` (a `Receipt`).

Extensions: `apiKeyAuthentication` 1, `formPost` 1, `ponticelloSnapshot` 1, `ponticelloHistory` 1, `ponticelloFingerprints` 1.

**Method `ponticelloFingerprints`**, POST only, field `ids`: a JSON list of at most 50 track ids. Reply under `fingerprints`: a list of `{id, rev, fingerprint}`; a track that is not in the served playlists or cannot be read is left out. The player asks before it plans, for tracks without a record whose file is there with the right size. Size, `rev` and fingerprint equal: the track is recorded and not downloaded. A bridge without the method: everything is downloaded as before.

**State folder on the Mac:** `~/Library/Application Support/ponticello/`, mode 0700: `config.toml`, `ca.pem`, `ca.key`, `leaf.pem`, `leaf.key`, `leaf.names`, `snapshot.json`, `pairing.json`, `ledger.db`, all 0600.

## 2.4 `ponticello-sync`

```rust
// model.rs   (types and one trait)
pub struct TrackInfo {
    pub id: String, pub rev: String, pub title: String, pub artist: String, pub album: String,
    pub album_artist: String, pub track: u32, pub disc: u32, pub seconds: u32, pub size: u64,
    pub suffix: String,
}
pub enum Entry { Track(TrackInfo), Held(String) }
pub struct WantedPlaylist { pub id: String, pub name: String, pub entries: Vec<Entry> }
pub struct Wanted { pub generation: String, pub stale: bool, pub unapplied: u32,
    pub playlists: Vec<WantedPlaylist> }
pub enum Health { Good, Missing, Changed }
pub struct HaveTrack {
    pub rel_path: String, pub rev: String, pub size: u64, pub fingerprint: String,
    pub title: String, pub artist: String, pub seconds: u32, pub health: Health,
}
pub struct HavePlaylist { pub rel_path: String, pub hash: String }
pub struct Have {
    pub tracks: BTreeMap<String, HaveTrack>, pub playlists: BTreeMap<String, HavePlaylist>,
}
pub struct Download { pub track: TrackInfo, pub rel_path: String, pub replaces: Option<String> }
pub struct Removal { pub id: String, pub rel_path: String }
pub struct PlaylistWrite { pub id: String, pub rel_path: String, pub text: String, pub hash: String }
pub struct Plan {
    pub downloads: Vec<Download>, pub removals: Vec<Removal>, pub forget: Vec<String>,
    pub kept_changed: Vec<String>, pub playlists: Vec<PlaylistWrite>,
    pub playlist_removals: Vec<Removal>,
}
pub struct Policy {
    pub free_bytes: u64, pub reserve_bytes: u64, pub budget_bytes: Option<u64>,
    pub removals_confirmed: bool,
}
pub enum Refusal {
    NoSpace { needed: u64, free: u64 }, OverBudget { needed: u64, budget: u64 },
    ManyRemovals { count: usize, of: usize },
}
pub enum SyncError {
    Source(String), WrongSource, SourceMoved, Refused(Refusal), Storage(String),
    State(String), Busy, Cancelled,
}
pub enum Event {
    Checking, Planned { downloads: usize, bytes: u64, removals: usize },
    Downloading { done: usize, of: usize, bytes: u64 }, Finishing,
}
pub trait Sink { fn event(&self, event: Event); }

// names.rs
pub fn clean(part: &str, max_bytes: usize) -> String;
pub fn track_path(track: &TrackInfo) -> String;       // "Music/<artist>/<album>/<NN title ~8hex>.mp3"
pub fn playlist_path(id: &str, name: &str, taken: &BTreeSet<String>) -> String; // "Playlists/<name>.m3u8"

// m3u.rs
pub struct Line { pub seconds: u32, pub artist: String, pub title: String, pub rel_path: String }
pub fn render(lines: &[Line]) -> String;

// files.rs
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()>;
pub fn fingerprint(path: &Path) -> std::io::Result<(u64, String)>;    // (size, hash)
pub fn inside(root: &Path, rel: &str) -> Result<PathBuf, SyncError>;

// state.rs
pub enum Intent {
    Commit { track: TrackInfo, rel_path: String, fingerprint: String, replaces: Option<String> },
    Remove { id: String, rel_path: String },
    WritePlaylist { id: String, rel_path: String, hash: String },   // S33
}
pub struct State { .. }
impl State {
    pub fn open(path: &Path, instance: &str) -> Result<State, SyncError>;
    pub fn tracks(&self) -> Result<BTreeMap<String, HaveTrack>, SyncError>;  // health is Good
    pub fn playlists(&self) -> Result<BTreeMap<String, HavePlaylist>, SyncError>;
    pub fn put_playlist(&mut self, id: &str, p: &HavePlaylist) -> Result<(), SyncError>;
    pub fn drop_playlist(&mut self, id: &str) -> Result<(), SyncError>;
    pub fn forget(&mut self, id: &str) -> Result<(), SyncError>;
    pub fn begin(&mut self, intent: &Intent) -> Result<i64, SyncError>;
    pub fn finish(&mut self, intent: i64) -> Result<(), SyncError>;   // applies it, in one transaction
    pub fn abandon(&mut self, intent: i64) -> Result<(), SyncError>;
    pub fn intents(&self) -> Result<Vec<(i64, Intent)>, SyncError>;
}

// history.rs   (its own SQLite file on internal storage, so playback never waits for a sync)
pub struct History { .. }
impl History {
    pub fn open(path: &Path) -> Result<History, SyncError>;
    pub fn add(&mut self, listen: &Listen) -> Result<(), SyncError>;      // the same id twice is one
    pub fn unsent(&self, limit: usize) -> Result<Vec<Listen>, SyncError>; // oldest first
    pub fn mark_sent(&mut self, ids: &[String]) -> Result<(), SyncError>; // they stay in the file
    pub fn all(&self) -> Result<Vec<Listen>, SyncError>;                  // sent ones too
    // For a player that does not know the time; see 2.5. `started` and `ended` in `listen` are ignored.
    pub fn add_undated(&mut self, listen: &Listen, boot: &str, started_ms: u64, ended_ms: u64)
        -> Result<(), SyncError>;
    pub fn undated(&self) -> Result<usize, SyncError>;                    // how many still wait
    pub fn date(&mut self, boot: &str, now_ms: u64, now: i64) -> Result<usize, SyncError>;
}

// inventory.rs
pub fn take(root: &Path, state: &State) -> Result<Have, SyncError>;

// provider.rs   (trait only)
pub trait Provider {
    fn ping(&self) -> Result<(), SyncError>;
    fn playlists(&self) -> Result<Vec<PlaylistInfo>, SyncError>;
    fn playlist(&self, id: &str) -> Result<Playlist, SyncError>;
    fn download(&self, track: &TrackInfo, part: &Path, cancel: &AtomicBool,
                progress: &mut dyn FnMut(u64)) -> Result<(), SyncError>;
    fn send_listens(&self, listens: &[Listen]) -> Result<Receipt, SyncError>;   // at most 25
}

// wanted.rs
pub fn fetch(provider: &dyn Provider, ids: &[String]) -> Result<Wanted, SyncError>;

// plan.rs   (pure: no I/O, no clock)
pub fn plan(wanted: &Wanted, have: &Have) -> Plan;
pub fn judge(plan: &Plan, have: &Have, policy: &Policy) -> Result<(), Refusal>;

// http.rs
pub struct Http { .. }
impl Http { pub fn new(pairing: &Pairing) -> Result<Http, SyncError>; }
impl Provider for Http { .. }
pub struct Pairing { .. }                              // same JSON as the bridge's
pub fn load_pairing(path: &Path) -> Result<Pairing, SyncError>;

// exec.rs
pub fn download_all(root: &Path, state: &mut State, provider: &dyn Provider, plan: &Plan,
                    cancel: &AtomicBool, sink: &dyn Sink) -> Result<Vec<String>, SyncError>;  // paths kept
pub fn write_playlists(root: &Path, state: &mut State, plan: &Plan) -> Result<Vec<String>, SyncError>;
pub fn remove_all(root: &Path, state: &mut State, plan: &Plan) -> Result<Vec<String>, SyncError>;  // paths kept

// recover.rs
pub fn recover(root: &Path, state: &mut State) -> Result<(), SyncError>;

// run.rs
pub struct Report { pub added: usize, pub removed: usize, pub playlists: usize, pub kept: Vec<String>,
    pub stale: bool, pub listens_sent: usize, pub listens_unapplied: u32 }
pub struct Job<'a> { pub root: &'a Path, pub state_file: &'a Path, pub instance: &'a str,
    pub playlists: &'a [String], pub policy: Policy, pub history: Option<&'a Path> }
pub fn run(job: &Job, provider: &dyn Provider, cancel: &AtomicBool, sink: &dyn Sink)
    -> Result<Report, SyncError>;
```

**`ponticello-pull --lines`**, the way Reborn runs it (agreed with the Y2Reborn session on 2026-12-27: it starts the program and does not link the crates). One JSON object per line on standard output, each flushed at once:

    {"event":"checking"}
    {"event":"comparing","done":50,"of":14000}
    {"event":"planned","downloads":3,"bytes":4170,"removals":1}
    {"event":"downloading","done":1,"of":3,"bytes":1390}
    {"event":"finishing"}
    {"result":"done","added":3,"removed":1,"playlists":1,"kept":[],"deferred":[],"stale":false,"listens_sent":0,"listens_unapplied":0,"listens_failed":false,"listens_refused":0}
    {"result":"failed","why":"no_space","needed":9,"free":5}

At most two `downloading` lines a second, but always the last one. The last line is always a `result`, also for bad arguments and a missing pairing file. `why` is one of `arguments`, `not_paired`, `unreachable`, `refused_key`, `source`, `source_moved`, `wrong_source`, `no_space` (`needed`, `free`), `over_budget` (`needed`, `budget`), `many_removals` (`count`, `of`), `storage`, `state`, `busy`, `cancelled`; a `text` for the log may come with it. The exit codes stay. The key is on neither stream. An `id` in the file of `--listens` may be any text that is the same for the same listen; one that is not 32 lower-case hex digits is hashed into one (S45). On standard input: the line `cancel`, or its end, cancels; `{"playing":"Music/..."}` or `{"playing":null}` names the file, relative to `root`, that must not be touched now; a second field `next` in the same line names another one (S46), and no `next` means none; a line that is neither is ignored. SIGTERM just ends the process, which `recover` repairs. Two limits: only songs are looked after, not playlist files; and `recover`, which finishes a cut replacement before anything is known of what plays, may delete the old file of a playing song. Linux keeps an open file readable until it is closed, so the song plays on.

**On the card**, under one managed folder (`root`):

    Music/<artist>/<album>/<NN title ~8hex>.mp3
    Playlists/<name>.m3u8
    .ponticello/part/<8hex>.part
    .ponticello/lock

`8hex` is the first 8 characters of `sha256_hex(track id)`. The state database is not on the card. It is on internal storage, at `state_file`.

**Fingerprint:** `sha256_hex` of the size as 8 little-endian bytes, then the first 65,536 bytes, then the last 65,536 bytes. A file of 131,072 bytes or less is hashed whole after its size. No times: FAT rounds and shifts them.

**Order of a sync:** lock, recover, ping, send listens, fetch, inventory, plan, judge, download all, write playlists, fetch again and compare the generation, remove, report. A failure before *remove* leaves every old song in place.

**What the look at the card does not see** (S42). A song that was edited without a change of its size counts as ours until it is to be replaced or deleted; only then is its content compared, and it stays. Accepted: when its new revision has another path, the edited file stays on the card beside the new one, off the record and not named in `kept`; when the path is the same, each sync downloads the new one and discards it.

**The write window.** The Y2 mounts a healthy card read-only between writes. Reborn opens it for the whole sync; whoever runs `ponticello-pull` by hand must see to it.

**The managed folder must exist.** A missing `root` is `Storage`. Nothing ever creates it: when a card is not mounted, that would fill the internal storage.

**Removal needs all of these:** the source was not stale, the track is not held, no wanted playlist has it, its file is unchanged, and the generation is the same at the end.

## 2.5 Plays, skips and the way back to Music.app

**What one listen counts as**, first match wins:

| Listen | Outcome |
|---|---|
| `end` is `Finished` | Play |
| `left_at_ms` under 2,000 | Nothing |
| 10,000 ms or less were left | Play |
| `end` is `Next` and `left_at_ms` under 20,000 | Skip |
| otherwise | Nothing |

Source: users' tests of iTunes 7 and 12.1, not Apple. H1 measures the current Music.app; if it differs, change this table and H2 first. Leaving a song in the middle counts as nothing, as in Music.app.

**Dates.** Music.app stamps a play when the song ends (seen 2026-12-27: three plays each exactly one song length after the entry before). We write `ended`. A date never goes back.

**When the player does not know the time.** A Y2 whose hardware clock lost its time has none it can trust until Wi-Fi is back, perhaps for days and over several boots (the Y2Reborn session, from its code, 2026-12-27). It then stores a listen with `add_undated`: the boot's ID and milliseconds since that boot (they count on in sleep). Such listens are not in `unsent` or `all`. Once the time is trusted, and before each sync, the player calls `date` with its boot ID, its milliseconds since boot and the time now. A listen of this boot gets its exact time. One of an earlier boot gets the moment this boot started, for `started` and `ended` alike: it cannot have been later, and a date that is too late only makes a song rest a little longer.

**What H1 found so far** (2026-12-27, Music.app, Sync Library on, one test song): count and date can be set for plays and for skips, are read back at once, and setting a count does not move its date. After Music.app was restarted, all four values were still there. A date may be set to an earlier one, so not going back is our rule, not Music.app's. A smart playlist on both dates followed each write. Not known yet: whether the values stay after a restart and after a day, and the cutoffs.

**Writing once.** Apple Events and our ledger cannot commit together. So: read the facts, record a `Step` with the values before and after, write, read again, finish. After a break the open step is compared with Music.app, first match wins:

| Music.app now | Verdict | Then |
|---|---|---|
| count and date as after | Done | mark Done |
| count and date as before | NotDone | abandon; it is tried again |
| count as after, date as before | HalfDone | write again with the same values |
| anything else | Doubt | mark Doubt; never written again; `doctor` tells |

**What the ledger insists on** (H4). A repeat of a listen is in `stored` and changes nothing; the first copy wins. `begin` refuses an empty list, a repeated, unknown or marked listen, one that is in an open step, and a second open step for the same pid and kind, because one write would then confirm both. `finish` and `abandon` of a step that is not open are errors. `mark` is all or nothing, and refuses a different mark or a listen in an open step. A step whose track is gone is closed with `finish(n, Gone)`.

**When Music.app does not answer.** A `set` that timed out may still be carried out later. So its step stays open when the facts still show the old values, and the next `apply` judges it. One double count stays possible on paper (H18): a `set` times out, a later `facts` still shows the old values, the retry fails, and only then the first write lands. We accept it: `facts` goes to the same Music.app after that `set`, and Apple Events of one application are handled in turn, so an answer to `facts` means that the earlier write was handled or dropped. This is reasoning, not a measurement; H15 looks for it. After the first timeout, `apply` sends no more `set` in that call: a Music.app that hangs would otherwise cost one timeout for each change. A listen that arrives while `apply` runs waits for the next one.

**A track Music.app does not know.** An open step or a listen whose track is absent from `facts` is marked Gone. But when at least 5 of the pids asked are absent and they are more than a tenth, or when all of two or more are absent, the library itself is in doubt: `apply` returns an error and marks nothing.

**Order at a refresh:** settle open steps, write pending listens, then wait, then read the playlists. The wait is `pause`, 5 seconds in `serve`, and it happens only when `counts` is there and the ledger had something open or pending: on 2026-12-27 a smart playlist took 1.0 to 2.3 seconds to follow a written date. A failure to write never stops the read; `unapplied` says how many wait. With `write_history` false the ledger fills and nothing is written. Turning it on later writes the backlog.

## 2.6 `ponticello-rules`

```rust
// facts.rs
pub struct TrackFacts {
    pub id: String, pub title: String, pub artist: String, pub album: String, pub album_artist: String,
    pub genre: String, pub kind: String, pub year: u32, pub seconds: u32, pub size: u64,
    pub rating: u32,                              // 0 to 100, 20 for each star
    pub plays: u32, pub skips: u32, pub last_play: Option<i64>, pub last_skip: Option<i64>,
    pub added: Option<i64>, pub favorite: bool, pub checked: bool,
}

// rule.rs   (JSON, camelCase, unknown fields refused)
pub enum TextField { Title, Artist, Album, AlbumArtist, Genre, Kind }
pub enum TextOp { Is, IsNot, Contains, DoesNotContain, StartsWith, EndsWith }
pub enum NumberField { Year, Seconds, Size, Rating, Plays, Skips }
pub enum NumberOp { Is, IsNot, Greater, Less }
pub enum DateField { LastPlayed, LastSkipped, Added }
pub enum Unit { Days, Weeks, Months }
pub enum FlagField { Favorite, Checked }
pub enum Rule {
    All(Vec<Rule>), Any(Vec<Rule>),
    Text { field: TextField, op: TextOp, value: String },
    Number { field: NumberField, op: NumberOp, value: u64 },
    InTheLast { field: DateField, count: u32, unit: Unit, not: bool },
    Flag { field: FlagField, value: bool },
    InPlaylist { id: String, not: bool },
}
pub enum LimitUnit { Songs, Minutes, Megabytes }
pub enum Pick { HighestRating, LowestRating, MostPlayed, LeastPlayed, LastPlayedNewest, LastPlayedOldest,
    AddedNewest, AddedOldest }
pub struct Limit { pub amount: u64, pub unit: LimitUnit, pub pick: Pick }
pub struct SmartList { pub id: String, pub name: String, pub rule: Rule, pub only_checked: bool,
    pub limit: Option<Limit> }
pub enum RuleError { Bad(String), UnknownPlaylist(String), Circle(Vec<String>) }
pub fn parse_lists(json: &str) -> Result<Vec<SmartList>, RuleError>;

// matches.rs
pub fn text(op: &TextOp, have: &str, want: &str) -> bool;
pub fn number(op: &NumberOp, have: u64, want: u64) -> bool;
pub fn in_the_last(at: Option<i64>, count: u32, unit: &Unit, now: i64) -> bool;

// eval.rs
pub fn members(id: &str, lists: &[SmartList], fixed: &BTreeMap<String, BTreeSet<String>>,
               tracks: &[TrackFacts], now: i64) -> Result<Vec<String>, RuleError>;

// limit.rs
pub fn cut<'a>(tracks: Vec<&'a TrackFacts>, limit: &Limit) -> Vec<&'a TrackFacts>;
```

`fixed` holds the members of plain playlists by ID. A day is 86,400 s, a week 604,800 s, a month 2,628,000 s (a twelfth of 365 days), a megabyte 1,000,000 bytes. The library file stores exactly these numbers for week and month (read 2026-12-27), and three lists limited in GB stopped just under 10^9 bytes for each GB. The order of ties is a guess until Q8. A limit is part of the rule: Music.app applies it to cloud songs too.

## 2.7 Stars

Asked for by the owner on 2026-12-29: both ways, writing into Music.app off until they say so. One request after a sync that went well; nothing in the order of a sync changes. A failure with stars never makes a sync fail.

Reborn keeps the stars, 0 to 100, and beside each the value it last took from the Mac. So nobody else has to remember what was agreed, and the two cannot come apart in a crash.

```rust
// proto stars.rs   (JSON camelCase)
pub struct Star { pub track: String, pub rating: u32, pub mac: u32 }    // what the player has; mac: last taken from the Mac, 0 if never
pub struct Wish { pub track: String, pub before: u32, pub rating: u32 } // to be written into Music.app
pub struct Given { pub track: String, pub rating: u32 }                 // what the player is to have
pub struct Stars { pub given: Vec<Given>, pub written: u32, pub waiting: u32 }  // the reply
pub fn settle(player: &[Star], mac: &BTreeMap<String, u32>) -> (Vec<Given>, Vec<Wish>);   // both in order of track

// bridge stars.rs, with stars.js
pub trait StarBook: Send + Sync {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError>;             // pid -> 0 to 100, every file track
    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError>; // (pid, before, rating); the pids that now have it
}
impl StarBook for MusicApp { .. }

// bridge ledger.rs
pub fn keep_waiting(&self, wishes: &[Wish]) -> Result<(), String>;   // replaces all that waited
pub fn waiting_stars(&self) -> Result<Vec<Wish>, String>;            // in order of track
pub fn log_stars(&self, wishes: &[Wish], at: i64) -> Result<(), String>;   // before they are written, to undo by hand
pub fn star_log(&self) -> Result<Vec<(i64, Wish)>, String>;          // oldest first

// bridge source.rs
pub fn with_stars(self, book: Box<dyn StarBook>, write: bool) -> Source;
pub fn take_stars(&self, player: &[Star]) -> Result<Stars, String>;

// sync provider.rs, http.rs, stars.rs
fn stars(&self, player: &[Star]) -> Result<Stars, SyncError>;        // in Provider, with a default that is an error
pub fn exchange(file: &Path, out: &Path, state: &State, provider: &dyn Provider) -> Result<Stars, SyncError>;
```

**What happens to each track Music.app knows**, first match wins. `m` is Music.app's value, `p` the player's, `b` its `mac`:

| Case | Then |
|---|---|
| the player has no entry, or one over 100 | give `m`, unless it is 0 |
| `p` = `m` | give `m` if `b` differs, else nothing |
| `p` = `b` | give `m` |
| `m` = `b` | a wish: `before` is `m`, `rating` is `p` |
| otherwise: both sides changed | give `m` |

Music.app wins when both changed: it keeps no time of a rating, so "the later one" cannot be known, and this way nothing in the library is lost. A player without an entry says nothing, so a player that lost its data clears no stars. Clearing is an entry with `rating` 0. A track Music.app does not know is left out. The first of two entries for a track counts.

**Only stars the owner gave.** `rating kind` can be `computed`: a guess from the album's rating. On 2026-12-29, 173 songs of the library had one above 0. They count as 0 here and never reach the player.

**Method `ponticelloStars`**, POST only, field `stars`: a JSON list of `Star`. Reply under `stars`. It is about the tracks in the served playlists only. With `write_stars` false every wish waits; they are kept in the ledger only so that `doctor` can count them, and each request replaces them, so a star taken back on the player is not written later. With `write_stars` true at most 100 are written in one request, since each takes about a tenth of a second or two and the player waits 60 seconds; the script writes one only if Music.app still has `before`. A written one is in `given` too, with its new value, so that the player takes it as agreed.

**The two files**, one JSON object per line. Reborn writes the first in full before a sync: `{"path":"Music/...","rating":80,"mac":60}`; `mac` may be null or missing, which is 0; other fields are ignored. `ponticello-pull` writes the second whole, in one step: `{"path":"Music/...","rating":100,"mac":100,"was":80}`. Reborn takes a line in only if its own value for that path is still `was` (null: it has none), and sets `rating` and `mac` together. So a star set during a sync is never lost. An entry under a path a song had before (`past`) counts for that song; if nothing is given for it, its line carries its old `rating` and `mac` over to the present path.

**What a build can do.** `ponticello-pull --features`, alone, prints one line, `{"features":["listens","stars"]}`, and ends with 0. It reads no file and asks nobody. A build from before V9 knows no such option: it ends with 2 and has done nothing, which means no stars.

## 2.8 Photos

Asked for by the owner on 2026-12-29: albums of Photos.app, their album is `Y2`. One way only, Mac to player. Nothing is ever changed in Photos.app. A failure with photos never makes a sync of music fail.

**On the card** they go to `Photos/Mac/<album>/<date taken> <name> ~<8hex>.jpg`, for example `Photos/Mac/Y2/2008-06-14 153012 IMG_0412 ~1a2b3c4d.jpg`: everything under `Photos/Mac` is ours to write and delete, nothing outside it (agreed with the Y2Reborn session). `Photos/Mac` must exist, as `root` must; nobody here creates it. The names carry all there is to know, so there is no record of photos: what is there is compared with what is wanted, by name and size.

**Measured on 2026-12-29:** `export` of Photos.app gives rendered, upright JPEGs, also from PNG, PSD and GIF. In one call for 52 pictures one JPG gave no file and no error; two items with the same name before the suffix need folders of their own. Ten exported one at a time took 0.8 s; the whole album in one call 27 s. `sips -Z` also enlarges. A picture whose original is only in iCloud may take long.

```rust
// proto photos.rs   (JSON camelCase)
pub struct Photo { pub id: String, pub name: String, pub taken: String, pub size: u64, pub rev: String }  // taken: "2008-06-14 153012", local time
pub struct Album { pub id: String, pub name: String, pub photos: Vec<Photo> }
pub struct Photos { pub albums: Vec<Album>, pub pending: u32, pub failed: Vec<String> }   // the reply; failed: ids

// bridge photobook.rs, with photos.js
pub struct Item { pub id: String, pub filename: String, pub taken: i64, pub width: u32, pub height: u32, pub size: u64 }
pub struct RawAlbum { pub id: String, pub name: String, pub items: Vec<Item> }
pub trait PhotoBook: Send + Sync {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError>;     // (id, name)
    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError>;
    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError>;   // one JPEG, at most 1440 on its long side
}
pub struct PhotosApp { pub osascript: PathBuf, pub sips: PathBuf, pub open: PathBuf, pub timeout: Duration }

// bridge gallery.rs
pub struct Gallery { .. }
impl Gallery {
    pub fn new(book: Box<dyn PhotoBook>, albums: Vec<String>, instance: &str, folder: PathBuf, clock: Box<dyn Fn() -> i64 + Send + Sync>) -> Gallery;
    pub fn photos(&self) -> Result<Photos, String>;
    pub fn open(&self, id: &str) -> Option<Opened>;
}

// sync photos.rs
pub struct PhotoReport { pub added: usize, pub removed: usize, pub failed: usize }
pub fn sync_photos(folder: &Path, provider: &dyn Provider, free: &dyn Fn() -> u64, reserve: u64, cancel: &AtomicBool, sink: &dyn Sink) -> Result<PhotoReport, SyncError>;
```

**Ids.** `ph-<instance>-<16hex>`, the first 16 of `sha256_hex` of item id, filename, taken, width, height and size, each followed by a newline. A picture that was cropped or replaced in Photos.app is thus another one. A change that moves none of these, such as a filter, is not seen: Photos.app tells no date of change to scripts.

**The bridge keeps the made JPEGs** in `photos/` of its state folder (0700), as `<16hex>.jpg`, written aside and renamed. Each request reads the albums, makes what is missing for at most 30 seconds, one picture after the other, and answers with those that are ready; `pending` says how many are still to be made. The id of one that fails goes into `failed`, and it is not tried again for an hour. What no album names any more is deleted, but only after all albums were read. An album that cannot be read is an error for the whole request, so a silent Photos.app never empties the player. Videos are left out by their suffix (mov, mp4, m4v, avi, 3gp, mpg, mpeg, mts) and count nowhere.

**Nothing private goes along.** The served JPEG has no EXIF, XMP, IPTC or comment: place, camera and names are cut out of the file (segments APP1, APP3 to APP13, APP15 and COM; APP0, the colour profile in APP2 and Adobe's APP14 stay). The export is upright, so no rotation is lost; a file whose EXIF still asks for one is a failure. The date is in the name.

**Methods.** `ponticelloPhotos`, POST, reply under `photos`. `download` also takes an id that starts with `ph-`: same ranges, ETag and rules as for a song, type `image/jpeg`. In `config.toml`: `photo_albums = ["<album id>"]`, empty when missing; with none the reply has no albums and Photos.app is not asked. `ponticello-bridge albums` prints id and name of all albums, and `doctor` a line for photos when there are any configured.

**The player** asks again while `pending` goes down, at most 40 times. Then: names, free space, removals, downloads. It removes only files under `folder` whose names have our own form, ` ~` and 8 hex digits before `.jpg` or `.jpg.part`, and folders that are then empty; anything else stays, also a picture someone else put there. While something is `pending`, nothing is removed. A picture in `failed` stops no removal (some never export, so it would stop them for good), but a file on the card with its 8 hex digits stays. An album or picture is never a reason to touch the music.

**`ponticello-pull --photos FOLDER`** runs this after the music and the stars. `done` then has `photos_added`, `photos_removed`, `photos_left` (pending or failed) and `photos_failed`. While it runs: `{"event":"photos","done":3,"of":52}`. `--features` also has `photos`.

# Part 3: Tasks

## Gates

### G0 The player's image is stable
- Kind: owner
- Who: owner
- Needs: none
- Test: none
- Do: The owner says that the player's image has settled and this work may start. Nobody else closes this.

## Stage P: ground

### P1 Workspace and empty modules
- Kind: check
- Who: sonnet
- Needs: G0
- Files: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/*/Cargo.toml`, `crates/*/src/*.rs`, `crates/*/src/bin/*.rs`, `crates/*/src/music.js`, `crates/*/src/history.js`
- Do: Make a workspace with the five crates of 2.1, edition 2021. Each module named in Part 2 is a file declared `pub mod` in `lib.rs`; every source file holds only `// filled in by a later task`. The two binaries have an empty `main`. `music.js` and `history.js` are empty. `rust-toolchain.toml` pins 1.99.0 with rustfmt and clippy. Testkit modules: `mp3`, `fake_library`, `fake_counts`, `fake_provider`, `fault_server`. Put versions and features in `[workspace.dependencies]`; they compiled together on 2026-12-26: ureq 3.6.0 without default features, with rustls-no-provider and json; rustls 0.23.49 without default features, with ring, std, tls12; rcgen 0.14.12 without default features, with ring, pem, x509-parser; axum 0.8.9 without default features, with json, tokio, http1, query, form; axum-server 0.9.2 without default features, with tls-rustls-no-provider; tokio 1.55.0 with rt-multi-thread, macros, process, time, fs, net, sync, io-util; tokio-util 0.7.20 with io; rusqlite =0.37.0 with bundled; serde 1.0.228 with derive; serde_json 1.0.157; sha2 0.11.3; plist 1.11.0; tempfile 3.27.0; subtle 2.6.1; getrandom 0.4.4; unicode-normalization 0.1.26; toml 1.2.3; and, not tried yet, time with formatting and rustix with fs (the version tempfile already brings). Dependencies. proto: serde, serde_json, sha2, time. rules: serde, serde_json. bridge: proto, rules, rusqlite, axum, axum-server, tokio, tokio-util, rustls, rcgen, plist, toml, serde, serde_json, sha2, subtle, getrandom; for tests testkit, ureq, tempfile. sync: proto, ureq, rustls, rusqlite, serde, serde_json, unicode-normalization, rustix; for tests testkit, bridge, axum, axum-server, tokio, tempfile. testkit: proto, bridge, sync, serde_json; for tests ureq, tempfile. Give sync an empty Cargo feature `cuts`. `cargo tree -i aws-lc-rs` must find nothing.
- Test: `cargo build --workspace --all-targets --locked`

### P2 Types of the contract
- Kind: check
- Who: haiku
- Needs: P1
- Files: `crates/ponticello-proto/src/wire.rs`, `crates/ponticello-proto/src/listen.rs`, `crates/ponticello-bridge/src/library.rs`, `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/src/provider.rs`
- Do: Copy the types and traits of these five files from Part 2, exactly. Every struct and enum derives Debug, Clone, PartialEq. In `wire.rs` and `listen.rs` add the serde rules written under the code in 2.2; `Outcome` too gets serde. Write no functions.
- Test: `cargo build --workspace --all-targets --locked`

### P3 It builds for the player
- Kind: check
- Who: coordinator
- Needs: P1
- Files: `tools/build-y2.sh`, `crates/ponticello-sync/examples/probe.rs`
- Do: `probe.rs` opens an in-memory SQLite database and makes one HTTPS request with ureq, trusting one CA file, and prints the time and size: `probe CA.pem URL`. Build it for `armv7-unknown-linux-gnueabihf` in the same place and way that Y2Reborn is built at that time; read its CONTRIBUTING first. `ring` and the bundled SQLite need a C compiler for the target. The script takes the name of what to build, so it builds `ponticello-pull` later. Record in the commit message: the size of the binary, and the newest GLIBC version it asks for against the one in the image. This comes early on purpose: if it fails, the choice of libraries is wrong.
- Test: `bash tools/build-y2.sh --example probe`

## Stage W: the wire

### W1 Hex and hashes
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-proto/src/hex.rs`, `crates/ponticello-proto/tests/hex.rs`
- Red: **hex_is_lower_case_and_padded**: bytes 0, 10, 255 give `000aff`. **hex_of_nothing_is_empty**: an empty slice gives an empty string. **sha256_matches_a_known_value**: `abc` gives `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`.
- Fails with: `not yet implemented`
- Green: Both functions of `hex.rs`.
- Test: `cargo test -p ponticello-proto --locked --test hex`

### W2 Opaque IDs
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-proto/src/ids.rs`, `crates/ponticello-proto/tests/ids.rs`
- Red: **track_and_playlist_ids_have_their_own_prefix**: instance `0a1b2c3d` and pid `A1B2C3D4E5F60717` give `tr-0a1b2c3d-A1B2C3D4E5F60717` and `pl-0a1b2c3d-A1B2C3D4E5F60717`. **pid_is_written_in_upper_case**: pid `d3fa5996614c5777` gives the same track ID. **parse_gives_the_pid_back**: parsing that track ID as a track gives `A1B2C3D4E5F60717`. **parse_refuses_the_wrong_kind**: a playlist ID parsed as a track is None. **parse_refuses_another_instance**: instance `ffffffff` gives None. **parse_refuses_anything_but_16_hex_digits**: None for a pid that is empty, 15 or 17 digits long, holds `G`, or is `../../../etc/pas`.
- Fails with: `not yet implemented`
- Green: Both functions of `ids.rs`.
- Test: `cargo test -p ponticello-proto --locked --test ids`

### W3 Dates
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-proto/src/dates.rs`, `crates/ponticello-proto/tests/dates.rs`
- Red: **zero_is_1970**: 0 gives `1970-01-01T00:00:00Z`. **a_known_second**: 1798318800 gives `2026-12-26T21:00:00Z`. **out_of_range_does_not_panic**: `i64::MAX` gives `1970-01-01T00:00:00Z`.
- Fails with: `not yet implemented`
- Green: `iso`, with the `time` crate.
- Test: `cargo test -p ponticello-proto --locked --test dates`

### W4 The JSON of songs and playlists
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-proto/src/envelope.rs`, `crates/ponticello-proto/tests/envelope.rs`
- Red: **ok_without_a_payload_is_the_bare_frame**: `ok(None, Null)` equals the frame in 2.2 exactly. **ok_puts_the_payload_under_its_key**: `ok(Some("playlist"), {"id":"x"})` has `/subsonic-response/playlist/id` equal to `x` and status `ok`. **failed_has_code_and_message**: `failed(44, "wrong API key")` has status `failed`, error code 44, that message, and `openSubsonic` true. **song_uses_camel_case_and_leaves_out_none**: a `Song` with `ponticello_rev: None` serializes with the keys `isDir`, `discNumber`, `contentType`, `displayAlbumArtist`, and no key `ponticelloRev` *(guard)*. **playlist_is_flat**: a serialized `Playlist` has `name` beside `entry`, not under `info` *(guard)*. **song_reads_with_only_id_and_title**: `{"id":"a","title":"b"}` parses, with size 0 and an empty album *(guard)*.
- Fails with: `not yet implemented`
- Green: `ok` and `failed`. Stub `open` with `todo!()`; W5 fills it.
- Test: `cargo test -p ponticello-proto --locked --test envelope`

### W5 Reading a reply
- Kind: code
- Who: haiku
- Needs: W4
- Files: `crates/ponticello-proto/src/envelope.rs`, `crates/ponticello-proto/tests/open.rs`
- Red: **opens_a_payload**: `ok(Some("song"), {"id":"a","title":"b"})` as bytes opens as a `Song` with id `a`. **error_reply_is_an_api_error**: `failed(70, "gone")` opens as `Api` with code 70 and message `gone`. **missing_key_is_malformed**: a good frame without the key asked for is `Malformed`. **not_json_is_malformed**: `<html>` is `Malformed`. **no_frame_is_malformed**: `{}` is `Malformed`. **failed_without_an_error_is_malformed**: status `failed` and no `error` is `Malformed`, never a success. **no_key_opens_as_unit**: `ok(None, Null)` with key None opens as `()`.
- Fails with: `not yet implemented`
- Green: `open`. With key None, deserialize `T` from JSON null.
- Test: `cargo test -p ponticello-proto --locked --test open`

## Stage B: the bridge

### B1 Configuration
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-bridge/src/config.rs`, `crates/ponticello-bridge/tests/config.rs`
- Red: **a_full_file_parses**: a TOML text with every field gives those values. **launch_music_defaults_to_false**: leaving it out gives false. **write_history_defaults_to_false**: leaving it out gives false. **unknown_field_is_refused**: an extra key `rot = 1` is an error that names `rot`. **listen_must_be_one_address**: `0.0.0.0:4747`, `[::]:4747`, `mac.local:4747` and `10.0.0.5` are refused; `10.0.0.5:4747` and `127.0.0.1:0` are accepted. **instance_must_be_8_hex**: `0A1B2C3D`, `123` and an empty string are refused. **a_root_must_be_absolute**: root path `Music` is refused. **root_slash_is_refused**: root path `/` is refused. **no_playlists_is_refused**: an empty `playlists` is an error, so the whole library is never offered by accident. **key_hash_must_be_64_hex**: a 63-digit value is refused.
- Fails with: `not yet implemented`
- Green: `parse_config` with serde and `deny_unknown_fields`. `playlists` holds 16-digit pids.
- Test: `cargo test -p ponticello-bridge --locked --test config`

### B2 Reading what the script prints
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-bridge/src/music.rs`, `crates/ponticello-bridge/tests/music.rs`
- Red: **list_parses**: the list example of 2.3 gives those two pairs in order. **playlist_joins_locations_by_pid**: the playlist example of 2.3 gives track one with location `/m/one.mp3` and track two with None. **repeated_members_stay**: the same pid twice in `tracks` gives two tracks, both with the location. **a_null_location_is_none**: `"files":{"1111111111111111":null}` gives None. **uneven_columns_are_refused**: one `name` and two `pid` is `Failed`. **not_json_is_failed**: `oops` is `Failed`. **stderr_1743_is_not_allowed**: text holding `(-1743)` is `NotAllowed`. **stderr_1712_is_timeout**: `(-1712)` is `Timeout`. **stderr_1728_is_a_missing_playlist**: `(-1728)` with pid `AB` is `PlaylistMissing("AB")`. **stderr_not_running**: text holding `PONTICELLO_NOT_RUNNING` is `NotRunning`. **other_stderr_is_failed**: `boom` is `Failed` and holds `boom`.
- Fails with: `not yet implemented`
- Green: The three functions of `music.rs`.
- Test: `cargo test -p ponticello-bridge --locked --test music`

### B3 The script for Music.app
- Kind: check
- Who: sonnet
- Needs: B2
- Files: `crates/ponticello-bridge/src/music.js`
- Do: Reads the real Music.app and changes nothing. JavaScript for Automation with `function run(argv)`. First line of work: if `Application("Music").running()` is false, throw an Error `PONTICELLO_NOT_RUNNING`. `argv[0]` is `list` or `playlist`; for the latter `argv[1]` is a pid. `list` returns the JSON of 2.3 from `userPlaylists.persistentID()` and `.name()`, leaving out those whose `specialKind()` is not `none`. `playlist` finds it with `userPlaylists.whose({persistentID: pid})[0]`, reads each column with one bulk call (`tracks.persistentID()`, `tracks.name()` and so on, `class` for the class), and builds `files` from `fileTracks.persistentID()` and `fileTracks.location()`, a null location as null, others with `toString()`. `track` is trackNumber, `disc` is discNumber, `seconds` is duration. Also run it for one real playlist and compare the keys with 2.3. Never call `tracks.location()`: one cloud-only member makes it fail for all. An empty playlist must return empty columns, not an error. Report the time taken for a playlist of 300 tracks or more; on 2026-12-26 a playlist of 363 took 0.6 s.
- Test: `osascript -l JavaScript - list < crates/ponticello-bridge/src/music.js | python3 -c 'import json,sys; assert len(json.load(sys.stdin)) > 0'`

### B4 Running the script
- Kind: code
- Who: sonnet
- Needs: B2, B3
- Files: `crates/ponticello-bridge/src/osa.rs`, `crates/ponticello-bridge/tests/osa.rs`
- Red: The program is a shell script the test writes into a temporary folder. **output_is_parsed**: a script that prints the list JSON gives the pairs. **arguments_are_passed_as_they_are**: asking for playlist `x"; rm -rf` passes `-l`, `JavaScript`, `-`, `playlist` and that exact text as separate arguments. **the_script_arrives_on_standard_input**: the program saves its input; it equals `include_str!("../src/music.js")` and is not empty. **a_failure_reads_standard_error**: exit 1 with `(-1743)` on standard error is `NotAllowed`. **a_hang_ends_at_the_timeout**: a script that runs `exec sleep 30`, with a timeout of 200 ms, gives `Timeout` in under 5 seconds. **a_lot_of_output_does_not_block**: 5 MB of output is read whole; the error is `Failed`, not `Timeout`. **launch_false_never_opens_music**: `NotRunning` is returned as it is.
- Fails with: `not yet implemented`
- Green: `MusicApp`. Write the input and read both outputs on threads, wait with a deadline, kill only the child you started and reap it. With `launch` true and `NotRunning`: run `/usr/bin/open -gja Music`, then try again each second for up to 30 seconds. That branch has no test here; B24 tries it.
- Test: `cargo test -p ponticello-bridge --locked --test osa`

### B5 Which volume is this
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-bridge/src/volumes.rs`, `crates/ponticello-bridge/src/roots.rs`, `crates/ponticello-bridge/tests/volumes.rs`
- Red: **uuid_is_read**: a plist with `VolumeUUID` `11111111-2222-3333-4444-555555555555` gives it. **no_uuid_is_none**: a plist without that key gives None. **rubbish_is_none**: `not a plist` gives None. **the_device_is_read**: the two lines `Filesystem 512-blocks Used Available Capacity Mounted on` and `/dev/disk11s1 1953115488 967499248 985211656 50% /Volumes/MUSIC` give `/dev/disk11s1`. **a_network_share_has_no_device**: a second line starting `//user@host/Media` gives None. **a_folder_inside_a_volume_has_a_uuid**: the real `Diskutil` gives the same non-empty UUID for a temporary folder and for a folder inside it; this one test runs `df` and `diskutil`, which only read.
- Fails with: `not yet implemented`
- Green: `uuid_from_plist`, `device_from_df`, the trait and `Diskutil`. `diskutil info` knows mount points and devices, not folders inside a volume (tried on the music drive, 2026-12-27), so ask `df` for the device first. In `roots.rs` write only the enum `RootError`; B6 does the rest. `Diskutil` failing or giving no UUID is `NotMounted(path)`.
- Test: `cargo test -p ponticello-bridge --locked --test volumes`

### B6 Files only from the allowed roots
- Kind: code
- Who: sonnet
- Needs: B5, B1
- Files: `crates/ponticello-bridge/src/roots.rs`, `crates/ponticello-bridge/tests/roots.rs`
- Red: The test has its own `Volumes` that returns a value it can change. **opens_a_file_below_a_root**: size and `rev()` match the file. **a_second_root_works**: a file under the second of two roots opens. **outside_is_refused**: a file beside the root is `Outside`. **dot_dot_is_refused**: `root/../other.mp3` is `Outside`. **a_link_out_is_refused**: a symbolic link in the root to a file outside is `Outside`. **a_root_with_the_same_start_is_outside**: root `/x/Music`, file `/x/Music2/a.mp3` is `Outside`. **a_folder_is_not_a_file**: a folder is `NotAFile`. **a_pipe_is_not_a_file**: a named pipe made with `mkfifo` is `NotAFile`, and the call returns at once. **verify_wants_the_right_volume**: another UUID is `WrongVolume`. **verify_wants_the_root_to_exist**: a missing root folder is `NotMounted`. **open_checks_the_volume_too**: when the UUID changes after `new` and before any `open`, `open` is `WrongVolume`. **a_missing_file_is_io**: a file that does not exist below the root is `Io`, never `Outside`: it is in doubt, not outside.
- Fails with: `not yet implemented`
- Green: `Roots` and `Opened`. Make both paths canonical, compare by components, check the type before opening. Ask `Volumes` each time in this task; B7 makes it cheap.
- Test: `cargo test -p ponticello-bridge --locked --test roots`

### B7 Ask for the volume only when the disk changes
- Kind: code
- Who: sonnet
- Needs: B6
- Files: `crates/ponticello-bridge/src/roots.rs`, `crates/ponticello-bridge/tests/roots_cache.rs`
- Red: **a_hundred_opens_ask_once**: a counting `Volumes` is asked once for 100 opens under one root. **a_failure_is_not_remembered**: after `WrongVolume`, a corrected UUID lets the next open succeed *(guard)*. **verify_always_asks**: two calls to `verify` ask twice *(guard)*. **a_missing_root_leaves_doubt**: with one good root and one that does not exist, a file under neither is `NotMounted`, not `Outside` *(guard)*.
- Fails with: `assertion`
- Green: Remember for each root the device number (`MetadataExt::dev`) at the last good answer. Ask again when the device number differs. `Roots` stays `Send + Sync`: use a Mutex, not a Cell. The test for a changed UUID in B6 must be true still: it changes the answer before the first open.
- Test: `cargo test -p ponticello-bridge --locked --test roots_cache --test roots`

### B8 From Music's answer to a snapshot
- Kind: code
- Who: sonnet
- Needs: B6, W1, W2, W3
- Files: `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/snapshot.rs`
- Red: Real small files in a temporary root. **a_good_track_becomes_a_song**: every field of `Song` is right, with suffix `mp3`, content type `audio/mpeg`, duration rounded to whole seconds, size from the file and not from Music, `ponticello_rev` equal to `Opened::rev()`, and its path in `paths`. **order_and_repeats_are_kept**: members A, B, A, C give four entries in that order. **each_reason**: one playlist with one member for every row of the table in 2.3 puts each in the right list with the right reason. **positions_count_every_member**: members good, held, good, skipped give held position 1 and skipped position 3. **suffix_case_does_not_matter**: `ONE.MP3` is an entry with suffix `mp3`. **two_playlists_share_one_path**: a track in two playlists is in `paths` once. **an_empty_playlist_is_fine**: it gives a playlist with no entries. **unmounted_drive_is_an_error**: a missing root gives `Drive`, not an empty snapshot. **counts_and_duration_add_up**: `song_count` and `duration` are those of the entries.
- Fails with: `not yet implemented`
- Green: `build`, calling `roots.verify()` first. Content types: mp3 audio/mpeg, m4a audio/mp4, flac audio/flac, wav audio/wav, aif and aiff audio/aiff, ogg and opus audio/ogg. Set `generation` to an empty string and leave `generation()` as `todo!()`, not called; B9 does it. `created` and `changed` are `iso(now)`.
- Test: `cargo test -p ponticello-bridge --locked --test snapshot`

### B25 No removals by mistake
- Kind: code
- Who: haiku
- Needs: B1, B8
- Files: `crates/ponticello-bridge/src/config.rs`, `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/no_mistakes.rs`
- Red: **no_roots_is_refused**: a config with `roots = []` is an error, because every song would be `outsideRoots` and the player may delete those. **a_playlist_must_be_a_pid**: each of `Main`, 15 hex digits and 16 lower-case hex digits is refused in `playlists`; 16 upper-case hex digits are accepted. **a_drive_lost_on_the_way_is_an_error**: a `Volumes` that gives the right UUID at the first call and another one after it makes `build` return `Drive`, not a snapshot with held tracks.
- Fails with: `assertion`
- Green: Two more checks in `parse_config`, and a second `roots.verify()` at the end of `build`. `roots = []` stands above the tables in the test's text.
- Test: `cargo test -p ponticello-bridge --locked --test no_mistakes --test config --test snapshot`

### B26 A song outside the roots is held
- Kind: code
- Who: haiku
- Needs: B25
- Files: `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/outside.rs`, `crates/ponticello-bridge/tests/snapshot.rs`
- Red: **a_song_outside_the_roots_is_held**: a file track beside the root is in the held list with reason `outsideRoots`, and the skipped list is empty. In `tests/snapshot.rs`, `each_reason` expects the same row in the held list, as the table in 2.3 now says; change that one row and nothing else there.
- Fails with: `assertion`
- Green: One line in `member`.
- Test: `cargo test -p ponticello-bridge --locked --test outside --test snapshot`

### B9 Generation, and a library that looks broken
- Kind: code
- Who: sonnet
- Needs: B26
- Files: `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/generation.rs`, `crates/ponticello-bridge/tests/snapshot.rs`
- Red: **same_content_same_generation**: two builds with different `now` give the same 16-character generation. **a_new_order_changes_it**: A, B against B, A. **a_new_file_changes_it**: the file grows by one byte. **a_track_becoming_held_changes_it**: its location becomes None. **a_new_name_changes_it**: the playlist is renamed. **five_of_forty_held_looks_broken**: `LooksBroken { held: 5, of: 40 }`. **a_library_that_moved_looks_broken**: 10 of 10 songs outside the roots give `LooksBroken`. **four_of_four_held_is_allowed**: a snapshot with 4 held *(guard)*. **five_of_fifty_held_is_allowed**: exactly a tenth is not more than a tenth *(guard)*. **cloud_tracks_do_not_count**: 5 held of 40 file tracks beside 1000 cloud-only tracks is still broken.
- Fails with: `assertion`
- Green: In `tests/snapshot.rs`, `an_empty_playlist_is_fine` expects the empty text that B8 left; let it expect 16 characters, in the red commit, and change nothing else there. `build` fills `generation` and returns `LooksBroken`. `generation`: the first 16 characters of `sha256_hex` over the JSON of the playlists with `created` and `changed` blank, and of `absent`. A track in several playlists counts once in `LooksBroken`.
- Test: `cargo test -p ponticello-bridge --locked --test generation --test snapshot`

### B10 Keep the last snapshot on disk
- Kind: code
- Who: haiku
- Needs: B8
- Files: `crates/ponticello-bridge/src/store.rs`, `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/store.rs`
- Red: **what_is_saved_is_loaded**: save then load gives an equal snapshot. **no_file_is_none**: a missing file gives None. **a_cut_file_is_none**: half of a saved file gives None. **another_instance_is_none**: loading with instance `ffffffff` gives None. **the_file_is_private**: its mode is 0600. **nothing_else_is_left**: after two saves the folder holds one file.
- Fails with: `not yet implemented`
- Green: JSON through a temporary file in the same folder, `sync_all`, then rename. In `snapshot.rs` only add derives to `Snapshot`.
- Test: `cargo test -p ponticello-bridge --locked --test store`

### B11 A library for tests
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-testkit/src/fake_library.rs`, `crates/ponticello-testkit/src/mp3.rs`, `crates/ponticello-testkit/tests/fakes.rs`
- Red: **an_mp3_starts_with_a_frame**: `mp3::silent(10, 1)` starts with bytes `FF FB 90 64` and is 4170 bytes long. **two_seeds_differ**: `silent(10, 1)` and `silent(10, 2)` have the same length and different bytes. **the_fake_answers_and_counts**: a `FakeLibrary` with one playlist returns it, and `calls()` is 1 after one `playlist` call. **the_fake_can_fail**: after `fail_with(LibraryError::Timeout)` both methods return `Timeout`; after `heal()` they work.
- Fails with: `not yet implemented`
- Green: `pub fn silent(frames: usize, seed: u8) -> Vec<u8>`: each frame is `FF FB 90 64` followed by 413 bytes, all 0, except that the last byte is the seed. `FakeLibrary::new(Vec<RawPlaylist>)`, `set`, `fail_with`, `heal`, `calls`, all through `&self` with a Mutex, and Clone sharing the same state. `calls` counts only `playlist`.
- Test: `cargo test -p ponticello-testkit --locked --test fakes`

### B12 When to ask Music, and what to do when it is silent
- Kind: code
- Who: sonnet
- Needs: B1, B9, B10, B11
- Files: `crates/ponticello-bridge/src/source.rs`, `crates/ponticello-bridge/tests/source.rs`
- Red: The clock is a number the test sets. **the_first_refresh_asks_music**: one call for each configured playlist, `stale` false, and the file exists. **within_60_seconds_it_does_not_ask_again**: at +59 s no new call; at +60 s there is one. **music_silent_serves_the_old_one_as_stale**: after a good refresh and then `Timeout`, the same generation with `stale` true. **music_silent_and_nothing_saved_is_an_error**: `Library`. **a_restart_uses_the_saved_file**: a new `Source` on the same file with a failing library serves it as stale. **drive_gone_is_an_error_even_with_a_saved_one**: removing the root gives `Drive`. **broken_library_is_an_error_even_with_a_saved_one**: `LooksBroken`, and the saved file is unchanged. **a_missing_playlist_is_an_error_not_an_empty_one**: `PlaylistMissing` gives a stale answer, never a snapshot without that playlist. **an_error_is_not_cached**: after an error, the next refresh asks at once. **a_stale_answer_is_not_cached**: after a stale answer and `heal()`, a refresh at the same second is fresh. **latest_never_asks**: `latest` before any refresh is None and `calls()` is 0. **two_at_once_ask_once**: two threads calling `refresh` together make one call for each playlist.
- Fails with: `not yet implemented`
- Green: `Source`, without `with_history` and `take_listens`; `unapplied` is 0. H9 does the rest. One Mutex held for the whole refresh gives the last test. `latest` must not wait for it: keep the served snapshot in a second lock. `latest` returns a snapshot loaded from the file as stale only after `refresh` has loaded it.
- Test: `cargo test -p ponticello-bridge --locked --test source`

### B13 The key
- Kind: code
- Who: haiku
- Needs: W1
- Files: `crates/ponticello-bridge/src/auth.rs`, `crates/ponticello-bridge/tests/auth.rs`
- Red: The right key is `secret`. **the_right_key_passes**: Ok. **a_wrong_key_is_44**: code 44. **no_key_is_10**: code 10. **user_and_password_is_42**: `u` and `p` without `apiKey` is code 42. **user_and_token_is_42**: `u`, `t` and `s` is code 42. **key_and_user_is_43**: `apiKey` and `u` is code 43, even with the right key. **an_empty_key_is_44**: code 44. **messages_do_not_repeat_the_key**: the message for key `hunter2` does not hold `hunter2`.
- Fails with: `not yet implemented`
- Green: `check`. Compare the hashes with `subtle::ConstantTimeEq`.
- Test: `cargo test -p ponticello-bridge --locked --test auth`

### B14 Ranges
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-bridge/src/range.rs`, `crates/ponticello-bridge/tests/range.rs`
- Red: Size 100, rev `100-7`. **no_header_is_whole**: Whole. **from_an_offset**: `bytes=40-` is From(40). **from_zero**: `bytes=0-` is From(0). **at_or_past_the_end_is_bad**: `bytes=100-` is Bad. **other_forms_are_whole**: `bytes=0-10`, `bytes=-5`, `bytes=1-,5-`, `lines=1-` and `bytes=x-` are Whole. **if_range_must_match**: `bytes=40-` with If-Range `"100-7"` (with its quotes) is From(40), and with `"100-8"` is Whole. **a_huge_number_is_whole**: `bytes=99999999999999999999999-` is Whole.
- Fails with: `not yet implemented`
- Green: `parse_range`. Only an open end is supported; HTTP lets a server ignore any other range.
- Test: `cargo test -p ponticello-bridge --locked --test range`

### B15 Routes: ping, extensions and the frame around errors
- Kind: code
- Who: sonnet
- Needs: B12, B13, B14, W4
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/tests/routes_basic.rs`
- Red: The server listens on 127.0.0.1:0 without TLS, and the test speaks to it with a ureq agent that has `http_status_as_error(false)`. **ping_works_with_get_and_post**: both, and with `.view`, give status `ok`. **ping_without_a_key_is_error_10**: HTTP 200 and code 10. **extensions_need_no_key**: the four names of 2.3, each with versions `[1]`. **an_unknown_method_is_an_error_frame**: `/rest/deletePlaylist` gives HTTP 200 and code 0. **the_form_wins_over_the_query**: a wrong key in the query and the right one in the form passes. **a_large_form_is_refused**: a body of 100 KB gives HTTP 413. **other_paths_are_404**: `/` gives HTTP 404.
- Fails with: `not yet implemented`
- Green: `App` and `router` with these methods. Read parameters in one function used by every handler. Body limit 16 KB. Run anything that blocks in `spawn_blocking`.
- Test: `cargo test -p ponticello-bridge --locked --test routes_basic`

### B16 Routes: playlists and songs
- Kind: code
- Who: sonnet
- Needs: B15
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/tests/routes_playlists.rs`
- Red: **playlists_lists_the_allowed_ones**: `playlists/playlist` holds each configured playlist without entries. **playlist_has_songs_in_order**: `getPlaylist` returns the entries in order, with repeats. **playlist_carries_the_snapshot**: `ponticello` has generation, `asOf`, `stale` false, and held and skipped. **stale_is_passed_on**: when Music fails after the first refresh, `stale` is true. **playlist_before_playlists_is_an_error**: on a fresh server `getPlaylist` is code 0 with a message that says to call getPlaylists first. **an_unknown_playlist_is_70**: code 70. **no_id_is_10**: code 10. **drive_gone_is_an_error**: with the root removed `getPlaylists` is code 0, and the message holds `drive`. **no_reply_shows_a_path**: no reply of any call above holds the temporary root's path *(guard)*. **song_is_found**: `getSong` returns the song. **a_song_outside_the_playlists_is_70**: code 70.
- Fails with: `assertion`
- Green: The three methods. Error messages name the problem, not the path.
- Test: `cargo test -p ponticello-bridge --locked --test routes_playlists --test routes_basic`

### B17 Routes: download
- Kind: code
- Who: sonnet
- Needs: B16
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/tests/routes_download.rs`
- Red: **bytes_are_the_same**: the body equals the file, with the right `Content-Length`, `Content-Type`, `Accept-Ranges: bytes` and `ETag` equal to the rev in quotes. **resume_gives_the_rest**: by GET and by POST, because the player uses POST: `Range: bytes=1000-` with a matching `If-Range` gives 206, `Content-Range: bytes 1000-4169/4170` and the last 3170 bytes. **a_changed_file_is_sent_whole**: the old rev in `If-Range` gives 200 and the whole file. **past_the_end_is_416**: HTTP 416. **a_track_outside_the_playlists_is_70**: a well-formed ID that no playlist has. **a_path_as_id_is_70**: `../../etc/passwd` and `/etc/passwd`. **a_file_swapped_for_a_link_is_refused**: after the snapshot the file becomes a link to a file outside; the reply is an error frame, not that file *(guard)*. **drive_gone_is_an_error_frame**: JSON with code 0 *(guard)*. **no_key_no_bytes**: code 10 *(guard)*. **a_big_file_is_streamed**: a sparse file of 1 GB made with `set_len`; the first 64 KB arrive, the test closes the connection, and the server answers the next ping.
- Fails with: `assertion`
- Green: `download`, from `latest`, `Roots::open` at the time of the request, and `ReaderStream`. Do not log the ID with a key beside it.
- Test: `cargo test -p ponticello-bridge --locked --test routes_download --test routes_playlists --test routes_basic`

### B18 Certificates
- Kind: code
- Who: sonnet
- Needs: P1
- Files: `crates/ponticello-bridge/src/certs.rs`, `crates/ponticello-bridge/tests/certs.rs`
- Red: **a_paired_client_connects**: a server with the leaf for `127.0.0.1` answers a ureq agent whose only root is the CA. **another_ca_is_refused**: an agent with a different CA gets an error. **a_name_not_in_the_leaf_is_refused**: a leaf for `mac.local` only, reached at 127.0.0.1, is refused. **ensure_keeps_the_ca**: a second `ensure` with other names returns the same CA and a new leaf. **ensure_keeps_a_good_leaf**: a second `ensure` with the same names changes no file. **what_it_writes_is_private**: every file `ensure` writes, `leaf.names` too, is 0600. **a_broken_ca_is_an_error**: rubbish in `ca.pem` is an error, and the file is not replaced.
- Fails with: `not yet implemented`
- Green: rcgen 0.14: `CertificateParams::new(names)`, `is_ca = IsCa::Ca(BasicConstraints::Constrained(0))`, `KeyUsagePurpose::KeyCertSign`, `self_signed(&key)`; for the leaf `Issuer::from_ca_cert_pem(ca_pem, key)` and `signed_by(&key, &issuer)`. The server: `RustlsConfig::from_pem`, then `axum_server::from_tcp_rustls(listener, config)`, which returns a Result; set the listener non-blocking first. The client: `TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::Specific(Arc::new(vec![cert])))`. Install `rustls::crypto::ring::default_provider()` once in the tests; rustls marks it deprecated, so put `#[allow(deprecated)]` on that statement only. Keep the names of the leaf in `leaf.names` beside it, to know when to make a new one.
- Test: `cargo test -p ponticello-bridge --locked --test certs`

### B19 The pairing file
- Kind: code
- Who: haiku
- Needs: W1
- Files: `crates/ponticello-bridge/src/pairing.rs`, `crates/ponticello-bridge/tests/pairing.rs`
- Red: **a_key_is_64_hex**: 64 characters, all lower-case hex. **two_keys_differ**: two calls give different keys. **urls_are_https_in_order**: names `mac.local`, `10.0.0.5` and port 4747 give `https://mac.local:4747` and `https://10.0.0.5:4747`. **an_ipv6_address_gets_brackets**: `fd00::1` gives `https://[fd00::1]:4747`. **json_round_trip**: a `Pairing` written and read is equal *(guard)*.
- Fails with: `not yet implemented`
- Green: `new_key` with getrandom, and `urls`.
- Test: `cargo test -p ponticello-bridge --locked --test pairing`

### B20 The LaunchAgent
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-bridge/src/agent.rs`, `crates/ponticello-bridge/tests/agent.rs`
- Red: **it_is_a_plist_with_the_right_values**: parsed with the plist crate, `Label` is `local.ponticello.bridge`, `ProgramArguments` is the program, `serve`, `--config` and the config path, `RunAtLoad` is true, `KeepAlive` has `SuccessfulExit` false, and both output paths are the log. **odd_characters_survive**: a path with `&`, `<` and a space comes back unchanged.
- Fails with: `not yet implemented`
- Green: `launch_agent`, written with the plist crate and not by joining text.
- Test: `cargo test -p ponticello-bridge --locked --test agent`

### B21 The command `setup`
- Kind: code
- Who: sonnet
- Needs: B1, B4, B5, B18, B19, W2
- Files: `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/tests/setup.rs`
- Red: The test runs the binary with `--state DIR`, `--osascript PROGRAM` (a stand-in) and `--volume-uuid UUID` (instead of diskutil). Every command accepts these three. **setup_writes_everything**: `setup --playlist "Y2 Sync" --root R --listen 127.0.0.1:4747 --name 127.0.0.1` writes the files of 2.3 except `snapshot.json` and `ledger.db`; the config parses; `pairing.json` holds the key whose hash is in the config. **the_folder_is_private**: 0700, and each file 0600. **an_unknown_playlist_is_refused**: exit 2, the names that exist on standard error, no files. **two_playlists_of_one_name_are_refused**: exit 2 and both pids on standard error. **setup_does_not_overwrite**: a second run is exit 2 and changes nothing. **the_key_is_not_printed**: `setup` succeeds, and neither output holds the key.
- Fails with: `assertion`
- Green: Parse the arguments by hand, no new crate. Commands: `setup`, `serve`, `doctor`, `agent`; the last three exit 2 with `not built yet` in this task.
- Test: `cargo test -p ponticello-bridge --locked --test setup`

### B22 The commands `serve`, `doctor` and `agent`
- Kind: code
- Who: sonnet
- Needs: B17, B20, B21
- Files: `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/src/agent.rs`, `crates/ponticello-bridge/tests/agent.rs`, `crates/ponticello-bridge/tests/serve.rs`
- Red: **serve_answers_a_paired_client**: after `setup` with port 0, `serve` prints `listening on 127.0.0.1:PORT`, and a client using the CA and key from `pairing.json` and the port from that line gets `ok` from ping. **serve_uses_a_new_leaf_when_names_change**: with a second name added to the config, the same client still connects. **doctor_says_what_is_wrong**: with the root missing, exit 1 and a line starting `drive: `; with a stand-in giving -1743, a line starting `music: ` that names System Settings, Privacy & Security, Automation. **doctor_is_quiet_when_well**: exit 0, with one line each for drive, music and certificates, and the counts of entries, held and skipped for each playlist. **doctor_never_shows_the_key**: `doctor` exits 0 and prints a drive line, and the key is in neither output. **agent_prints_a_plist**: `agent` prints what `launch_agent` returns and installs nothing; the arguments in that plist, run as they stand, start `serve`. In `tests/agent.rs`: **it_is_a_plist_with_the_right_values** expects `serve`, `--state` and the state folder, because no command takes `--config` (B20 had it wrong).
- Fails with: `assertion`
- Green: The three commands. `serve` refuses to start with a config readable by others.
- Test: `cargo test -p ponticello-bridge --locked --test serve --test setup --test agent`

### B23 No key in any log
- Kind: code
- Who: haiku
- Needs: B22
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/tests/log.rs`
- Red: **each_call_is_one_line**: after a ping, `serve`'s standard error has one line with the method `ping`, the result `ok` and the time in milliseconds. **a_key_in_the_query_is_not_logged**: `GET /rest/ping?apiKey=hunter2` leaves one line that names `ping`, and no `hunter2` in either output. **a_line_break_in_a_method_is_escaped**: `/rest/a%0Ab` makes one line, not two.
- Fails with: `assertion`
- Green: One line for each request, written by us. Log the method name, never the URL.
- Test: `cargo test -p ponticello-bridge --locked --test log`

### B27 A song without a length does not stop a playlist
- Kind: code
- Who: haiku
- Needs: B4
- Files: `crates/ponticello-bridge/src/music.rs`, `crates/ponticello-bridge/tests/no_length.rs`
- Red: **a_null_length_is_zero**: `parse_playlist` with two tracks, the second with `seconds` null, gives both, and the second has 0.0. **a_null_size_is_zero**: the same for `size`. **a_missing_column_is_still_refused**: without `seconds` at all it is `Failed` *(guard)*.
- Fails with: `assertion`
- Green: Read both columns as `Option` and use the default, as `parse_facts` does. One real song had no length on 2026-12-27.
- Test: `cargo test -p ponticello-bridge --locked --test no_length --test music`

### B28 An empty file is held
- Kind: code
- Who: haiku
- Needs: B22
- Files: `crates/ponticello-bridge/src/snapshot.rs`, `crates/ponticello-bridge/tests/empty_file.rs`
- Red: **an_empty_file_is_held**: a playlist of two songs, the second a file of 0 bytes; the entries hold the first, and `held` names the second with reason `empty` and its position.
- Fails with: `assertion`
- Green: In `member`, after the file is opened. The player refuses a song of size 0 and with it the whole sync (found by S24), and a file that a copy left empty is in doubt, not unwanted.
- Test: `cargo test -p ponticello-bridge --locked --test empty_file --test snapshot`

### B24 The bridge against the real library
- Kind: owner
- Who: coordinator
- Needs: B3, B22, B27, B28
- Test: none
- Do: With the owner's word, and the music drive mounted. The owner makes the smart playlist `Y2 Sync`. Run `setup`, then `doctor`, then `serve` on 127.0.0.1. Compare the member count with Music.app. Download 20 tracks with curl and compare them with `cmp`. Quit Music.app, and see `stale`. The owner unplugs the music drive: see an error, never an empty playlist. Try `launch_music = true`. Write down the time of a refresh, the held and skipped tracks, and whether macOS asked for permission when started by the LaunchAgent. Nothing in Music.app or on the music drive may change.

## Stage S: the player's engine

### S1 One safe file name part
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-sync/src/names.rs`, `crates/ponticello-sync/tests/clean.rs`
- Red: **plain_text_stays**: `Song 2` stays. **forbidden_characters_become_underscores**: `a/b\c:d*e?f"g<h>i|j` gives `a_b_c_d_e_f_g_h_i_j`. **control_characters_become_underscores**: `a`, newline, `b` gives `a_b`. **dots_and_spaces_at_the_ends_go**: ` ..a. ` gives `a`. **empty_becomes_unknown**: an empty string, `...` and `/` followed by nothing else: the first two give `Unknown`, the third gives `_`. **reserved_names_get_an_underscore**: `CON`, `nul` and `Com1` give `CON_`, `nul_` and `Com1_`; `Console` stays. **reserved_names_with_a_dot_too**: `aux.x` gives `aux_.x`. **accents_are_composed**: `e` followed by U+0301 gives U+00E9. **long_text_is_cut_between_characters**: 100 times `é` with a limit of 101 bytes gives 50 times `é`. **a_cut_leaves_no_space_at_the_end**: `ab cd` with limit 3 gives `ab`.
- Fails with: `not yet implemented`
- Green: `clean`: NFC, replace, cut, trim, then the special cases. The limit applies before an added underscore.
- Test: `cargo test -p ponticello-sync --locked --test clean`

### S2 Where a track goes
- Kind: code
- Who: haiku
- Needs: S1, W1
- Files: `crates/ponticello-sync/src/names.rs`, `crates/ponticello-sync/tests/track_path.rs`
- Red: Let H be the first 8 characters of `sha256_hex` of the ID. **usual_shape**: album artist `Blur`, album `Blur`, track 2, title `Song 2`, suffix `mp3` gives `Music/Blur/Blur/02 Song 2 ~H.mp3`. **no_album_artist_uses_the_artist**: the artist's name is the folder. **no_names_at_all**: gives `Music/Unknown/Unknown/Unknown ~H.mp3`, with no number for track 0. **disc_two_is_in_the_number**: disc 2, track 3 gives `2-03`; disc 0 and disc 1 give `03`. **same_title_other_id_differs**: two IDs give two paths. **case_only_differences_do_not_collide**: titles `abc` and `ABC` with two IDs differ even in lower case. **never_too_long**: with every name 300 characters long, each part is at most 120 bytes. **a_bad_suffix_is_cleaned**: suffix `../x` leaves no `/` after the last folder and no `..` part.
- Fails with: `not yet implemented`
- Green: `track_path`. Folders at most 80 bytes; the title is cut so that the file name fits in 120. A suffix keeps only ASCII letters and digits, at most 5, or `bin` when none are left.
- Test: `cargo test -p ponticello-sync --locked --test track_path`

### S3 Where a playlist goes
- Kind: code
- Who: haiku
- Needs: S1, W1
- Files: `crates/ponticello-sync/src/names.rs`, `crates/ponticello-sync/tests/playlist_path.rs`
- Red: **usual_shape**: `Y2 Sync` gives `Playlists/Y2 Sync.m3u8`. **a_taken_name_gets_a_mark**: with that path in `taken`, the result is `Playlists/Y2 Sync ~H.m3u8`, H the first 8 characters of `sha256_hex` of the playlist ID. **taken_ignores_case**: `playlists/y2 SYNC.m3u8` in `taken` counts too. **a_slash_is_cleaned**: `a/b` gives `Playlists/a_b.m3u8`. **a_long_name_is_cut**: a name of 300 characters gives a file name of at most 120 bytes, with the mark too when it is taken.
- Fails with: `not yet implemented`
- Green: `playlist_path`.
- Test: `cargo test -p ponticello-sync --locked --test playlist_path`

### S4 The text of a playlist
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-sync/src/m3u.rs`, `crates/ponticello-sync/tests/m3u.rs`
- Red: **one_line**: seconds 121, artist `Blur`, title `Song 2`, path `Music/Blur/x.mp3` gives exactly `#EXTM3U\n#EXTINF:121,Blur - Song 2\n../Music/Blur/x.mp3\n`. **empty_is_only_the_header**: `#EXTM3U\n`. **order_and_repeats_stay**: A, B, A, C gives four paths in that order. **a_line_break_in_a_title_cannot_add_a_line**: title `x\n../../evil` gives one path line. **no_artist_no_dash**: an empty artist gives `#EXTINF:121,Song 2`. **a_path_starting_with_a_hash_is_not_a_comment**: every path line starts with `../`.
- Fails with: `not yet implemented`
- Green: `render`. Control characters in artist and title become spaces.
- Test: `cargo test -p ponticello-sync --locked --test m3u`

### S5 Files: atomic write, fingerprint, staying inside
- Kind: code
- Who: sonnet
- Needs: P2, W1
- Files: `crates/ponticello-sync/src/files.rs`, `crates/ponticello-sync/tests/files.rs`
- Red: **write_makes_folders_and_replaces**: two writes to `a/b/c.txt` leave the second text and no other file in the folder. **a_small_file_is_hashed_whole**: for `abc`, the size is 3 and the hash is that of 8 length bytes followed by `abc`. **a_change_in_the_first_part_shows**, **a_change_in_the_last_part_shows**, **a_change_in_size_shows**: on a file of 300,000 bytes. **exactly_131072_bytes_is_hashed_whole**: a change at byte 65,536 shows. **inside_accepts_a_plain_path**: `Music/a.mp3` gives root and that path. **inside_refuses_escapes**: `../a`, `/etc/passwd`, `a/../../b`, an empty string and `a/./b` are `Storage`. **inside_refuses_a_link**: when `Music` is a link to another folder, `Music/a.mp3` is `Storage`.
- Fails with: `not yet implemented`
- Green: The three functions of `files.rs`. The temporary name starts with a dot. `inside` checks every folder that already exists on the way with `symlink_metadata`.
- Test: `cargo test -p ponticello-sync --locked --test files`

### S6 State: open, belong to one source, fail closed
- Kind: code
- Who: sonnet
- Needs: P2
- Files: `crates/ponticello-sync/src/state.rs`, `crates/ponticello-sync/tests/state_open.rs`
- Red: **a_new_file_is_empty**: no tracks, playlists or intents. **it_opens_again**: closing and opening works. **another_instance_is_refused**: opening with `ffffffff` is `WrongSource`. **rubbish_is_refused_and_kept**: a file of 4096 bytes `x` is `State`, and its bytes do not change. **a_newer_schema_is_refused**: with `PRAGMA user_version = 99` it is `State`. **a_missing_table_is_refused**: with table `tracks` dropped it is `State`, and it is not made again.
- Fails with: `not yet implemented`
- Green: `State::open`, and the three readers for empty tables. Tables: `meta(key PRIMARY KEY, value)`, `tracks(id PRIMARY KEY, rel_path UNIQUE, rev, size, fingerprint, title, artist, seconds)`, `playlists(id PRIMARY KEY, rel_path UNIQUE, hash)`, `intents(n INTEGER PRIMARY KEY, body)`. `user_version` 1, `synchronous` FULL, `journal_mode` DELETE. Create tables only in a file that did not exist or is 0 bytes long, in one transaction. The other methods stay `todo!()`.
- Test: `cargo test -p ponticello-sync --locked --test state_open`

### S7 State: intents and records
- Kind: code
- Who: sonnet
- Needs: S6
- Files: `crates/ponticello-sync/src/state.rs`, `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/tests/state_intents.rs`
- Red: **a_begun_commit_is_not_a_track_yet**: after `begin`, `tracks()` is empty and `intents()` has one. **finishing_a_commit_records_the_track**: then `tracks()` has it with every field and `intents()` is empty. **finishing_a_remove_forgets_the_track**: it is gone. **abandon_changes_no_track**: only the intent goes. **an_intent_survives_a_restart**: open again, and it is there and equal. **a_replaced_track_keeps_one_row**: a commit for the same ID with a new path gives one row with the new path. **finish_of_an_unknown_intent_is_an_error**: `State`. **playlists_are_put_and_dropped**: put, put again with a new hash, drop. **forget_takes_only_that_track**: of two, one stays.
- Fails with: `not yet implemented`
- Green: The other methods of `State`, and `intents`, which S6 left refusing any row. `body` is JSON. In `model.rs` only add serde derives to `TrackInfo`, in the red commit.
- Test: `cargo test -p ponticello-sync --locked --test state_intents --test state_open`

### S30 Corner cases of the records
- Kind: check
- Who: haiku
- Needs: S7, S9
- Files: `crates/ponticello-sync/tests/state_edges.rs`, `crates/ponticello-testkit/tests/fake_provider_edges.rs`
- Do: Tests for code that exists, so there is no red. State, looking into its file with rusqlite where needed: an intent whose body is not JSON, or names an unknown kind, is `State` from both `intents` and `finish`, and stays; `finish` is all or nothing (a trigger that makes deleting the intent fail leaves `tracks` as it was); a commit whose `rel_path` belongs to another ID is an error and leaves the other row as it was; the same for `put_playlist`; `abandon` of an unknown intent changes nothing. FakeProvider: a `cancel` that is already set gives `Cancelled` and no part file; one set by `progress` gives `Cancelled` with only the first half written. For each test, damage the code once, see it fail, and undo; report what you damaged. If a test fails on the code as it is, stop and report.
- Test: `cargo test -p ponticello-sync -p ponticello-testkit --locked --test state_edges --test fake_provider_edges`

### S8 What is on the card
- Kind: code
- Who: haiku
- Needs: S5, S7
- Files: `crates/ponticello-sync/src/inventory.rs`, `crates/ponticello-sync/tests/inventory.rs`
- Red: **an_unchanged_file_is_good**: Good. **a_missing_file_is_missing**: Missing. **an_edited_file_is_changed**: one byte different and the same size is Changed. **a_folder_in_its_place_is_changed**: Changed. **an_unreadable_card_is_an_error**: a `root` that does not exist is `Storage`, not a list of missing files. **files_of_others_are_not_listed**: an extra `Music/mine.mp3` is not in the result. **playlists_come_from_the_state**: they are returned as they were put.
- Fails with: `not yet implemented`
- Green: `take`.
- Test: `cargo test -p ponticello-sync --locked --test inventory`

### S9 A provider for tests
- Kind: code
- Who: sonnet
- Needs: P2, B11
- Files: `crates/ponticello-testkit/src/fake_provider.rs`, `crates/ponticello-testkit/tests/fake_provider.rs`
- Red: **it_serves_what_it_was_given**: `playlists`, `playlist` and `download` return the given songs and bytes. **it_logs_calls**: `log()` is `["ping", "playlists", "playlist pl-x", "download tr-y"]` after those calls. **a_download_can_fail_once**: after `fail_download(id, 1)` the first is `Source`, and the second works. **a_download_can_stop_halfway**: after `cut_download(id)` half the bytes are in the part file and the result is `Source`. **the_playlist_can_change_between_calls**: after `then(content)`, the first `playlists()` call and the `playlist` calls after it see the old content; from the second `playlists()` call on, everything sees the new. **it_takes_listens**: two listens give a `Receipt` with both ids stored and the log line `listens 2`; after `fail_listens(1)` the next call is `Source` and the one after works.
- Fails with: `not yet implemented`
- Green: `FakeProvider`, through `&self`. `send_listens` logs `listens N`, stores them all, and keeps them for `listens()`; `fail_listens(n)` makes the next n calls `Source`; `refuse_listen(id)` puts that id in `refused` and does not store it. Content is a list of `Playlist`, each with its own `SnapshotInfo`, so a test sets each generation itself.
- Test: `cargo test -p ponticello-testkit --locked --test fake_provider`

### S10 What the source wants
- Kind: code
- Who: sonnet
- Needs: S9, W1
- Files: `crates/ponticello-sync/src/wanted.rs`, `crates/ponticello-sync/tests/wanted.rs`
- Red: **entries_and_held_are_in_place**: songs A and C and a held B at position 1 give Track A, Held B, Track C. **skipped_ones_leave_no_gap**: A, a skipped one at position 1, a held B at position 2, C give Track A, Held B, Track C. **stale_is_passed_on**: true if any playlist says so. **unapplied_is_passed_on**: 0 and 3 in two playlists give 3. **an_id_the_source_does_not_list_is_an_error**: `Source`, naming the ID. **two_generations_try_once_more**: when the playlists differ in generation the first time and agree the second, the result is the second. **two_generations_twice_is_an_error**: `SourceMoved`. **no_revision_uses_the_size**: a song without `ponticelloRev` has rev `size-<size>`. **a_song_of_size_zero_is_an_error**: `Source`. **no_ids_is_an_error**: an empty list is `Source`, never an empty wish.
- Fails with: `not yet implemented`
- Green: `fetch`: `playlists()`, then `playlist(id)` for each. Without `ponticello` in the reply, the generation is `sha256_hex` of the JSON of the playlists.
- Test: `cargo test -p ponticello-sync --locked --test wanted`

### S11 Plan: what to download
- Kind: code
- Who: haiku
- Needs: S2
- Files: `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/tests/plan_downloads.rs`
- Red: **nothing_here_downloads_everything**: two wanted tracks, empty `Have`, two downloads with `rel_path` from `track_path` and `replaces` None. **everything_here_downloads_nothing**: same revs, Good, gives none. **a_track_in_two_playlists_once**: one download. **a_repeat_in_one_playlist_once**: one download. **a_missing_file_comes_again**: Missing gives a download to its recorded path. **a_new_rev_replaces**: another rev gives a download with `replaces` Some(old path) when the path differs and None when it is the same. **a_changed_file_is_left_alone**: Changed gives no download, and its ID is in `kept_changed`. **a_held_track_is_not_downloaded**: none. **order_is_that_of_the_playlist**: downloads follow the playlists. **a_new_title_alone_does_nothing**: same rev, other title, gives none. **a_change_of_case_keeps_the_path**: a new rev whose new path differs from the recorded one only in upper and lower case uses the recorded path, with `replaces` None: on FAT both are the same file, and deleting the old one would delete the new.
- Fails with: `not yet implemented`
- Green: `plan`, filling `downloads` and `kept_changed`; the other lists stay empty. Stub `judge`.
- Test: `cargo test -p ponticello-sync --locked --test plan_downloads`

### S12 Plan: what to remove
- Kind: code
- Who: haiku
- Needs: S11
- Files: `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/tests/plan_removals.rs`
- Red: **an_unwanted_track_goes**: one removal with its recorded path. **a_track_still_in_one_playlist_stays**: none *(guard)*. **a_held_track_stays**: Held in the wish gives none *(guard)*. **a_stale_source_removes_nothing**: `stale` true gives no removals, no `forget` and no `playlist_removals` *(guard)*. **an_unwanted_changed_file_stays**: Changed goes to `kept_changed`, not to `removals`. **an_unwanted_missing_file_is_forgotten**: Missing goes to `forget`. **every_location_lost_removes_nothing**: 100 tracks here, all 100 Held, gives nothing at all: no removals, no downloads, no `forget` *(guard)*. **a_missing_file_with_a_new_suffix**: a Missing track recorded as `.mp3` and now wanted as `m4a` is downloaded to its new path, with `replaces` None; the recorded path would give it the wrong ending.
- Fails with: `assertion`
- Green: Fill `removals` and `forget`, and let a Missing track whose suffix changed use its new path.
- Test: `cargo test -p ponticello-sync --locked --test plan_removals --test plan_downloads`

### S13 Plan: playlists
- Kind: code
- Who: sonnet
- Needs: S3, S4, S12
- Files: `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/tests/plan_playlists.rs`
- Red: **a_new_playlist_is_written**: its text has the final path of every track, in order, with repeats. **an_unchanged_one_is_not_written**: with the recorded hash equal to `sha256_hex` of the text, none *(guard)*. **a_held_track_we_have_stays_in_the_list**: at its place, with the recorded title and path. **a_held_track_we_do_not_have_is_left_out**: no line for it. **a_kept_changed_track_uses_its_recorded_path**: that path is in the text. **a_playlist_no_longer_wanted_goes**: in `playlist_removals`. **a_renamed_playlist_keeps_its_file**: same ID, new name, same path. **two_playlists_of_one_name_get_two_files**: two different paths.
- Fails with: `assertion`
- Green: Fill `playlists` and `playlist_removals`. The recorded path wins; a new playlist gets `playlist_path`; `taken` holds every path in `Have.playlists`, those to be removed too, and every one given in this plan.
- Test: `cargo test -p ponticello-sync --locked --test plan_playlists --test plan_removals --test plan_downloads`

### S31 A playlist file that was deleted
- Kind: code
- Who: haiku
- Needs: S8, S13
- Files: `crates/ponticello-sync/src/inventory.rs`, `crates/ponticello-sync/tests/inventory_playlists.rs`, `crates/ponticello-sync/tests/inventory.rs`
- Red: **a_deleted_playlist_file_comes_again**: a recorded playlist whose file is gone has an empty `hash` in `Have`, and `plan` with unchanged wishes writes it to its recorded path. **a_present_one_keeps_its_hash**: the recorded hash stays, also when the file was edited: S21 decides about edits *(guard)*. **the_state_is_not_changed**: after `take`, `State::playlists` still has the old hash *(guard)*. **an_unreadable_folder_is_an_error**: a `Playlists` folder with mode 0 is `Storage`, not a missing file.
- Fails with: `assertion`
- Green: In `tests/inventory.rs`, `playlists_come_from_the_state` records a playlist without making its file; let it make the file first, in the red commit, and change nothing else there. In `take`, look for each playlist's file as for a track's; only "not found" counts as gone.
- Test: `cargo test -p ponticello-sync --locked --test inventory_playlists --test inventory`

### S14 When to refuse
- Kind: code
- Who: haiku
- Needs: S13
- Files: `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/tests/judge.rs`
- Red: **enough_space_passes**: 100 bytes to download, 200 free, 100 reserve is Ok. **one_byte_short_is_refused**: 199 free gives `NoSpace { needed: 200, free: 199 }`. **removals_do_not_make_room**: a plan that also removes 1000 bytes is still refused. **the_budget_counts_what_stays**: 50 bytes kept, 60 to download, budget 100 gives `OverBudget { needed: 110, budget: 100 }`. **the_budget_ignores_what_goes**: 50 bytes to be removed and 60 to download pass with budget 100. **twenty_removals_pass**: 20 of 30. **twenty_one_of_a_quarter_or_less_pass**: 21 of 84. **twenty_one_of_more_than_a_quarter_are_refused**: 21 of 83 gives `ManyRemovals { count: 21, of: 83 }`. **confirmed_removals_pass**: the same with `removals_confirmed`. **huge_sizes_do_not_overflow**: two downloads of `u64::MAX` bytes give `NoSpace`, and two kept tracks of `u64::MAX` bytes with a budget give `OverBudget`. **exactly_the_budget_passes**: 40 kept and 60 to download with budget 100. **a_replaced_track_counts_once**: a track of 50 bytes that is downloaded again with 60 passes with budget 60.
- Fails with: `not yet implemented`
- Green: `judge`, in the order space, budget, removals. `of` counts all tracks in `Have`. What stays, for the budget, is every track in `Have` whose ID is in none of `removals`, `forget` and `downloads`. Add with `saturating_add`.
- Test: `cargo test -p ponticello-sync --locked --test judge`

### S15 A server that misbehaves
- Kind: code
- Who: sonnet
- Needs: B11, W4
- Files: `crates/ponticello-testkit/src/fault_server.rs`, `crates/ponticello-testkit/tests/fault_server.rs`
- Red: **it_sends_what_was_queued**: a queued `Reply` with status 200, headers and body arrives as given. **it_records_requests**: method, path, headers and body of each request. **it_can_cut_a_body**: `cut_after(10)` with `Content-Length: 100` closes after 10 bytes. **it_can_stall**: `stall_after(10)` sends 10 bytes and then nothing until the server is dropped. **an_empty_queue_is_500**: status 500.
- Fails with: `not yet implemented`
- Green: `FaultServer::start()`, `url()`, `push(Reply)`, `requests()`, with `std::net::TcpListener` on 127.0.0.1:0 and plain HTTP, one thread for each connection, `Connection: close`. Dropping it ends its threads.
- Test: `cargo test -p ponticello-testkit --locked --test fault_server`

### S16 The client: calls
- Kind: code
- Who: sonnet
- Needs: S15, W5
- Files: `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/http_calls.rs`
- Red: `Http` has a constructor for tests, `Http::plain(url, key)`, marked `#[doc(hidden)]`, that allows plain HTTP to 127.0.0.1 only. **the_key_is_in_the_body_not_the_url**: ping is a POST to `/rest/ping`, its body holds `apiKey=`, `f=json`, `v=1.16.1` and `c=ponticello`, and its path has no `?`. **an_error_reply_is_an_error**: code 44 is `Source`, with the message. **html_is_an_error**: `<html>` with status 200 is `Source`. **a_redirect_is_not_followed**: 302 to another path is `Source`, and there was one request. **status_500_is_an_error**: `Source`. **a_huge_reply_is_refused**: a playlist reply of more than 32 MB is `Source`. **playlists_and_playlist_parse**: both give the typed values. **errors_do_not_show_the_key**: no error text above holds the key.
- Fails with: `not yet implemented`
- Green: The three calls, with ureq: `http_status_as_error(false)`, `max_redirects(0)`, `timeout_connect` 5 s, `timeout_recv_response` 60 s, and 180 s for `getPlaylists`, because the source may first write 50 plays, wait and read every playlist. Never a limit on the whole call: it would end long downloads. `download` and `send_listens` stay `todo!()`; H12 does the latter.
- Test: `cargo test -p ponticello-sync --locked --test http_calls`

### S17 The client: pairing and TLS
- Kind: code
- Who: sonnet
- Needs: S16, B18, B19
- Files: `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/http_tls.rs`
- Red: The server uses certificates from the bridge's `certs`. **a_paired_client_connects**: ping is Ok. **another_ca_is_refused**: `Source`. **the_second_address_is_tried**: `urls` with a closed port first and the good one second works, and later calls go straight to the good one. **a_wrong_certificate_stops_the_search**: when the first address answers with another CA, the result is an error, even if the second is good. **plain_http_is_refused**: a pairing with an `http://` address is an error in `Http::new`. **version_2_is_refused**: `load_pairing` of version 2 is an error. **a_cut_file_is_refused**: half a pairing file is an error. **no_urls_is_refused**: an empty list is an error.
- Fails with: `not yet implemented`
- Green: `Http::new`, `Pairing`, `load_pairing`. Pass `rustls::crypto::ring::default_provider()` to ureq through `TlsConfig` (`unversioned_rustls_crypto_provider`), so the library does not change the process default. rustls marks that function deprecated: `#[allow(deprecated)]` on that statement only, as in `examples/probe.rs`.
- Test: `cargo test -p ponticello-sync --locked --test http_tls --test http_calls`

### S18 The client: one download
- Kind: code
- Who: sonnet
- Needs: S16
- Files: `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/http_download.rs`
- Red: The song has size 4170. **the_part_file_is_the_song**: equal bytes, and `progress` last says 4170. **a_short_body_is_an_error**: cut after 1000 bytes is `Source`, and the part file has 1000 bytes. **the_wrong_length_is_refused**: `Content-Length: 5` is `Source`, before anything is written. **more_than_promised_is_refused**: without a `Content-Length`, a body of 5000 bytes is `Source`, and the part file is never longer than 4170. **json_instead_of_audio_is_an_error**: an error frame with status 200 is `Source`, with its message, and there is no part file. **cancel_stops_it**: a stalled body with `cancel` set by `progress` gives `Cancelled` in under 5 seconds. **a_stall_ends_by_itself**: with the stall limit set to 300 ms for the test, a stalled body is `Source`.
- Fails with: `not yet implemented`
- Green: `download`, in pieces of 64 KB, `sync_all` at the end. The stall limit is normally 30 s and is a field with a `#[doc(hidden)]` setter. Read on a thread and wait on a channel, looking at `cancel` at least each second. Never `timeout_recv_body`, `timeout_global` or `timeout_per_call`: they limit the whole song, so small test files pass and real ones fail.
- Test: `cargo test -p ponticello-sync --locked --test http_download`

### S19 The client: resume and retry
- Kind: code
- Who: sonnet
- Needs: S18
- Files: `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/http_resume.rs`
- Red: The wait between attempts is a function the test replaces with one that records; write its setter in full in the red commit, not as a stub. **a_part_file_is_continued**: with 1000 bytes and a matching `.rev` there, the request has `Range: bytes=1000-` and `If-Range` with the rev in quotes; a 206 with the rest gives the whole song. **a_whole_reply_starts_again**: a 200 to that request replaces the part file *(guard)*. **a_wrong_content_range_starts_again**: a 206 that starts at 900 is not used; the file is fetched whole. **no_real_rev_no_resume**: a rev that starts with `size-` never sends `Range` *(guard)*. **a_part_that_is_too_long_starts_again**: 5000 bytes there gives a request without `Range` *(guard)*. **a_complete_part_starts_again**: 4170 bytes there, as after a cut before the rename, gives a request without `Range`, not an error 416 for ever *(guard)*. **the_rev_file_goes**: after success there is no `.rev` file *(guard)*. **no_rev_file_while_it_runs**: with a part to continue, the `.rev` file does not exist at any call of `progress`, and it is there again after the four breaks. **a_break_is_tried_again**: cut, then the rest, works in one call to `download`. **it_gives_up_after_four**: four breaks give `Source`, with waits of 1, 2 and 4 seconds. **an_error_frame_is_not_tried_again**: code 70 gives one request *(guard)*. **cancel_while_waiting**: `cancel` set during a wait gives `Cancelled` with no new request.
- Fails with: `assertion`
- Green: The loop around S18. The part file belongs to one rev: keep the rev in `<part>.rev`, start again when it differs or is missing, and delete it after success. A power cut can leave a part with the right length and bytes that never reached the card, and nothing later would notice. So the `.rev` file vouches for synced bytes only: read it once at the start and delete it (and sync the folder) before the first request; when the call ends without success, sync the part, then write the `.rev` file and sync it. Between the attempts of one call the rev is in memory.
- Test: `cargo test -p ponticello-sync --locked --test http_resume --test http_download`

### S20 Carry out: downloads
- Kind: code
- Who: sonnet
- Needs: S5, S7, S9, S11
- Files: `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/tests/exec_downloads.rs`
- Red: **a_track_lands_and_is_recorded**: the file is at its path with the right bytes, the state has it with its fingerprint, no intents are left and `part` is empty. **a_failure_keeps_what_came_before**: the second of three fails; the first is recorded, and the result is `Source`. **a_new_version_removes_the_old_file**: with `replaces`, the old path is gone and the new one is there. **the_same_path_is_replaced**: a new version at the same path has the new bytes. **an_old_file_that_was_edited_stays**: with `replaces`, an edited old file is not deleted. **a_stranger_in_the_way_is_not_overwritten**: another file at the path gives `Storage`, and its bytes stay. **our_own_lost_file_is_adopted**: a file at the path that is not in the state and has the same bytes is recorded and not written again. **an_edited_file_at_the_same_path_stays**: a new version for a path whose file was edited since the record gives `Storage`, and the bytes stay. **a_path_out_of_the_root_is_refused**: `rel_path` `../x` is `Storage`, with no download. **cancel_between_tracks**: `Cancelled` after the first, which is recorded.
- Fails with: `not yet implemented`
- Green: `download_all`. For each: download to the part file, check the size, fingerprint, look at what is at the path (nothing, the recorded file, or the new bytes; anything else is `Storage`), `begin(Commit)`, rename, sync the folder, delete the old file if its path is not the new one ignoring case and its fingerprint is as recorded, `finish`.
- Test: `cargo test -p ponticello-sync --locked --test exec_downloads`

### S21 Carry out: playlists and removals
- Kind: code
- Who: sonnet
- Needs: S20, S13
- Files: `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/tests/exec_rest.rs`
- Red: **a_playlist_is_written_and_recorded**: text and hash. **an_edited_playlist_is_kept**: when the file on the card is not the recorded one, it is not overwritten, and its path is in the returned list. **a_stranger_playlist_is_kept**: a file at a new playlist's path that is not in the state stays, and is in the returned list. **a_playlist_written_before_a_cut_is_recorded**: the file has the new text and the state does not know it; it is recorded, not listed as kept. **a_removed_track_is_gone**: file and row. **an_edited_track_is_not_removed**: its bytes differ from the record at this moment; the file and row stay. **empty_folders_go_but_not_others**: the album folder goes when it is empty and stays with a stranger's file in it; `Music` always stays. **a_file_already_gone_is_fine**: its row goes. **forget_drops_the_row**: from `plan.forget`. **an_unwanted_playlist_goes**: file and row, unless it was edited. **a_missing_root_is_not_made**: both give `Storage`, and `root` still does not exist.
- Fails with: `not yet implemented`
- Green: `write_playlists` and `remove_all`. `write_atomic` makes missing parent folders, so both first check that `root` exists: a missing one is `Storage`, or an unmounted card would get a folder on internal storage. Look at the fingerprint again just before each delete. `begin(Remove)`, delete, `finish`.
- Test: `cargo test -p ponticello-sync --locked --test exec_rest --test exec_downloads`

### S32 One file in the way does not stop a sync
- Kind: code
- Who: sonnet
- Needs: S21
- Files: `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/tests/exec_in_the_way.rs`, `crates/ponticello-sync/tests/exec_downloads.rs`
- Red: **a_stranger_is_skipped_and_named**: of three downloads the second has another file at its path; the first and third are recorded, the stranger's bytes stay, its path is in the returned list, and the state does not have that track. In `tests/exec_downloads.rs`: **a_stranger_in_the_way_is_not_overwritten** and **an_edited_file_at_the_same_path_stays** expect the path in the list, not `Storage`. **another_size_is_not_downloaded**: when the file in the way has not the size of the track, the log has no download for it. **the_same_size_is_compared**: a file of the same size and other bytes is downloaded, compared and kept. **an_edited_file_is_skipped_too**: a new version for a path whose file was edited is named, and the others go on. **an_emptied_album_folder_goes**: after `replaces` to another folder, the old album folder is gone when it is empty and stays with a stranger's file in it.
- Fails with: `assertion`
- Green: `download_all` returns the paths it kept. In `tests/exec_downloads.rs`, the tests that expect `Storage` for a stranger and for an edited file now expect the path in the list, in the red commit; nothing else changes there. The red commit also changes the signature, returning an empty list. A path out of the root and a real error of the card still stop everything.
- Test: `cargo test -p ponticello-sync --locked --test exec_in_the_way --test exec_downloads --test exec_rest`

### S22 After a power cut
- Kind: code
- Who: sonnet
- Needs: S20
- Files: `crates/ponticello-sync/src/recover.rs`, `crates/ponticello-sync/tests/recover.rs`
- Red: Each test makes the state and files by hand, as a cut would leave them. **renamed_but_not_recorded_is_finished**: the file is at its path with the intent's fingerprint; it is recorded, and the intent is gone. **not_renamed_is_abandoned**: only the part file is there; no track, no intent, and the part file stays for resume. **another_file_at_the_path_is_abandoned**: a different fingerprint; the file stays, no track. **the_replaced_file_is_cleaned**: renamed, and the old path still there and unedited; it goes. **a_replaced_path_that_differs_only_in_case_stays**: `replaces` is the new path in upper case; nothing is deleted. **deleted_but_not_recorded_is_finished**: a Remove whose file is gone; its row goes. **not_deleted_is_abandoned**: a Remove whose file is there; file and row stay. **twice_is_the_same_as_once**: a second `recover` changes nothing. **a_missing_card_is_an_error**: no root gives `Storage`, and the intents stay.
- Fails with: `not yet implemented`
- Green: `recover`.
- Test: `cargo test -p ponticello-sync --locked --test recover`

### S33 A playlist survives a cut too
- Kind: code
- Who: sonnet
- Needs: S22, S32
- Files: `crates/ponticello-sync/src/state.rs`, `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/src/recover.rs`, `crates/ponticello-sync/tests/playlist_cuts.rs`
- Red: **a_written_playlist_is_recorded_after_a_cut**: the file has the new text, the row the old hash, and the intent is there; after `recover` the row has the new hash, and a later plan with other text overwrites the file instead of calling it edited. **an_unwritten_one_is_abandoned**: the file has the old text; row and file stay, the intent goes. **an_edited_one_is_abandoned**: the file has neither text; it stays, and so does the row. **writing_leaves_no_intent**: after `write_playlists`, `intents` is empty *(guard)*. **what_is_kept_is_named**: `remove_all` returns the paths of an edited track and of an edited playlist that it kept.
- Fails with: `assertion`
- Green: A third `Intent`, `WritePlaylist { id, rel_path, hash }`: `finish` puts the row. `write_playlists` begins it before the write and finishes it after. `Intent` is JSON in the state, so the schema stays. The red commit adds the variant and the new return type with a body that does nothing.
- Test: `cargo test -p ponticello-sync --locked --test playlist_cuts --test exec_rest --test recover --test state_intents`

### S23 The whole sync
- Kind: code
- Who: sonnet
- Needs: S8, S10, S14, S31, S33
- Files: `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/tests/run.rs`
- Red: With `FakeProvider`. **first_sync_brings_everything**: three tracks and one playlist; the report says 3 added, 0 removed, 1 playlist. **second_sync_does_nothing**: no download in the log, no file written (compare modification times), and a report of zeros. **a_dropped_track_is_removed**: 1 removed. **a_failed_download_removes_nothing**: one new track fails and one old track is unwanted; the old one is still there. **a_source_that_moves_removes_nothing**: the generation changes before the end; the result is `SourceMoved`, new tracks are there and nothing was removed. **a_stale_source_adds_and_keeps**: `stale` true in the report, added 1, removed 0. **every_location_lost_changes_nothing**: all entries become held; no file changes, and the report is zeros. **an_unreachable_source_changes_nothing**: ping fails; the card is byte for byte the same. **a_missing_card_is_not_created**: a `root` that does not exist gives `Storage`, and it still does not exist. **a_refusal_downloads_nothing**: too little space; no download in the log. **two_at_once_is_busy**: with the lock held by the test, `Busy`. **a_lock_left_by_a_crash_does_not_block**: the lock file exists and nobody holds it; the sync runs. **events_come_in_order**: Checking, Planned, Downloading once for each track at least, Finishing. **leftover_parts_go**: a part file of a track that is no longer wanted is gone after a sync that ended well, and still there after one that failed. **kept_files_are_reported**: a stranger in the way of a download is in the report's `kept`. **strangers_are_untouched**: a user's own song, playlist and folder in `root` are the same after two syncs and a removal.
- Fails with: `not yet implemented`
- Green: `run`, in the order of 2.4, without sending listens: `history` is not used, and both listen numbers in the report are 0, until H13. The lock is `File::try_lock` on `.ponticello/lock`.
- Test: `cargo test -p ponticello-sync --locked --test run`

### S34 A playlist names only our own files
- Kind: code
- Who: sonnet
- Needs: S23
- Files: `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/tests/unplaced.rs`
- Red: Each with a file of the user's in the way of a download, so the download is in `kept`. **a_new_song_in_the_way_has_no_line**: the playlist is written without a line for that song, and its other lines are there in order. **a_moved_song_keeps_its_old_line**: a track with a new revision and a new path; the line names the old path, where its old file still is. **the_line_comes_when_the_way_is_free**: the user's file is taken away; the next sync downloads the song and the playlist names it. **nothing_in_the_way_changes_nothing**: the text is what `plan` made *(guard)*. **a_second_sync_is_quiet**: with the file still in the way, the second sync does not write the playlist again.
- Fails with: `assertion`
- Green: After `download_all`, when a path was kept back, make the playlist texts again with the path that each such track really has, or none. Share the code that `plan` uses for the text; do not copy it. A playlist whose new text is what the record has is not written.
- Test: `cargo test -p ponticello-sync --locked --test unplaced --test run --test exec_rest`

### S35 A cut leaves no empty album folder
- Kind: code
- Who: sonnet
- Needs: S24
- Files: `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/src/recover.rs`, `crates/ponticello-sync/tests/recover_folders.rs`
- Red: Each starts from the state a cut leaves, with the intent there, and calls `recover`. **a_removed_songs_folder_goes**: the file of a `Remove` is deleted and its album and artist folders are empty; both go, `Music` stays. **a_replaced_songs_old_folder_goes**: the new file is in place and the old one still there; the old file and its empty folders go. **the_old_file_was_gone_already**: the same with the old file deleted before the cut. **a_folder_with_something_in_it_stays**: another file of the user's is in the album folder; it and the folder stay *(guard)*. **an_abandoned_removal_keeps_its_folder**: the file is still there *(guard)*.
- Fails with: `assertion`
- Green: `prune` before `state.finish`, in `one` and in `remove_all`, and in `recover` for a finished `Remove` and for the old path of a finished `Commit`. One `prune`, shared. Found by E1.
- Test: `cargo test -p ponticello-sync --locked --test recover_folders --test recover --test exec_rest --test exec_downloads`

### S24 The command `ponticello-pull`
- Kind: code
- Who: sonnet
- Needs: S17, S19, S34, B17
- Files: `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/pull.rs`
- Red: Against the real bridge router with certificates and a `FakeLibrary`, in the test's process. **it_syncs**: `ponticello-pull --pairing P --root R --state S` exits 0, prints `+3 tracks, -0, 1 playlist`, and the files are there. **a_refusal_is_exit_3**: `--reserve` larger than the disk; standard error says how much is needed and free. **many_removals_need_a_flag**: exit 3 without `--confirm-removals`, exit 0 with it. **no_source_is_exit_4**: the server is off. **bad_arguments_are_exit_2**: no `--root`. **the_key_is_not_printed**: in no output above *(guard)*.
- Fails with: `assertion`
- Green: The binary. Free space from `rustix::fs::statvfs`.
- Test: `cargo test -p ponticello-sync --locked --test pull`

### S36 An unreachable Mac is not a faulty one
- Kind: code
- Who: sonnet
- Needs: S24
- Files: `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/faults.rs`, `crates/ponticello-sync/tests/http_calls.rs`, `crates/ponticello-sync/tests/http_resume.rs`, `crates/ponticello-sync/tests/http_listens.rs`
- Red: Through `Http`. **nobody_listens_is_unreachable**: a closed port gives `Unreachable`. **no_answer_is_unreachable**: a server that accepts and stays silent past the limit. **a_download_that_keeps_breaking_is_unreachable**: four breaks. **a_wrong_key_is_refused_key**: codes 40 and 44 give `RefusedKey`. **a_strange_certificate_is_source**: another CA gives `Source`, not `Unreachable`. **an_error_frame_is_source**: code 0 and code 70 give `Source` *(guard)*. **the_key_is_in_none_of_them**: no text of these errors holds the key *(guard)*. **exit_codes_stay**: `ponticello-pull` still ends with 4 for an unreachable Mac *(guard)*. Old tests that expect the new variants, changed in the red commit: **an_error_reply_is_an_error**, **errors_do_not_show_the_key** (code 44), **it_gives_up_after_four**, **no_rev_file_while_it_runs** (four breaks), **a_break_is_an_error_not_a_receipt** (a reply cut short).
- Fails with: `assertion`
- Green: Two new variants of `SyncError`: `Unreachable(String)` and `RefusedKey`. Any connection that is lost or runs out of time is `Unreachable`, also in a single call.
- Test: `cargo test -p ponticello-sync --locked --test faults --test http_calls --test http_download --test http_resume --test http_listens --test run --test pull`

### S37 Lines for a program
- Kind: code
- Who: sonnet
- Needs: S36
- Files: `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/pull_lines.rs`
- Red: With `--lines`, against the real router, as in `tests/pull.rs`. **events_then_done**: every line is JSON; `checking`, `planned`, at least one `downloading`, `finishing`, then `done` with the numbers. **lines_come_while_it_runs**: with a source that holds the second song back, the test reads `planned` before it lets go. **many_small_songs_make_few_lines**: 200 songs give fewer than 20 `downloading` lines, and the last has `done` equal to `of`. **each_failure_has_its_word**: `not_paired`, `unreachable`, `refused_key`, `no_space` with both numbers, `many_removals` with both numbers, `busy`, `storage` and `arguments`; each is the last line. **cancel_on_standard_input**: the line `cancel` during a download gives `cancelled`. **the_end_of_input_cancels**: closing standard input does the same. **nonsense_on_input_is_ignored**: the sync ends well. **no_key_on_either_stream**: in none of the runs above *(guard)*. **without_lines_nothing_changes**: the text output is as before, and a closed standard input does not cancel *(guard)*.
- Fails with: `assertion`
- Green: As in 2.4. The input is read on its own thread, which must not keep the process alive.
- Test: `cargo test -p ponticello-sync --locked --test pull_lines --test pull --test pull_history`

### S38 The song that is playing is left alone
- Kind: code
- Who: sonnet
- Needs: S37
- Files: `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/src/plan.rs`, `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/playing.rs`, `crates/ponticello-sync/tests/run.rs`
- Red: **a_playing_song_is_not_removed**: it is unwanted and stays, is in `deferred`, and is not counted as removed. **the_next_sync_removes_it**: nothing plays any more. **a_playing_song_is_not_replaced**: a new revision at the same path is not downloaded; the old bytes stay, and the playlist still has its line. **nor_when_the_new_path_differs**: the old file stays and the playlist names it. **a_change_during_the_sync_counts**: the song starts playing after the plan was made, and is safe. **case_does_not_matter**: `music/a.mp3` protects `Music/A.mp3`. **told_on_standard_input**: with `--lines`, `{"playing":"..."}` before the removals gives `deferred` in the last line, and `null` lifts it. **nothing_playing_changes_nothing**: the reports are as before *(guard)*.
- Fails with: `assertion`
- Green: `Sink` gets `fn playing(&self) -> Option<String> { None }`, asked right before each replacement and each deletion. `Report` gets `deferred: Vec<String>`; the helper `report()` in `tests/run.rs` gets the empty list in the red commit. `remove_all` keeps its form for the old tests.
- Test: `cargo test -p ponticello-sync --locked --test playing --test run --test unplaced --test exec_rest --test exec_downloads --test pull_lines`

### S39 Listens from a plain file
- Kind: code
- Who: sonnet
- Needs: S37, H14
- Files: `crates/ponticello-sync/src/intake.rs`, `crates/ponticello-sync/src/lib.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/intake.rs`
- Red: `--listens FILE`, only together with `--history`. One JSON object per line: `id`, `path` (relative to `root`), `duration_ms`, `left_at_ms`, `end`, and either `started` and `ended`, or `boot`, `started_ms` and `ended_ms`. **a_dated_line_becomes_a_listen**: with the track ID that `State` has for the path. **an_undated_line_waits**: it goes through `add_undated`, and `--boot ID --boot-ms N` dates it before the listens are sent. **a_strange_path_is_dropped**: a path that `State` does not know adds nothing, and the others go in. **a_torn_last_line_is_dropped**: a last line without its end adds nothing, and the others go in. **the_file_goes_when_all_is_stored**: it is deleted. **a_failure_keeps_the_file**: the history cannot be written, and the file is unchanged. **twice_is_once**: the same file read again adds nothing. **a_bad_line_does_not_stop_the_others**: not JSON, a missing field, an unknown `end`; the file still goes. **a_song_that_a_cut_sync_left_unfinished_is_known**: its path is only in an open intent. **without_a_state_the_file_waits**: nothing is dropped as strange when there is no state yet. **half_an_option_is_an_arguments_failure**: `--boot` without `--boot-ms`, or `--listens` without `--history`. **no_file_is_fine**: a missing file is not an error *(guard)*.
- Fails with: `assertion`
- Green: `pub fn take_in(file: &Path, state: &State, history: &mut History) -> Result<usize, SyncError>`. It happens before the first request, so a sync that fails for want of a Mac still keeps the listens.
- Test: `cargo test -p ponticello-sync --locked --test intake --test pull_history --test pull`

### S40 A source for tests that is not the owner's
- Kind: code
- Who: sonnet
- Needs: S37
- Files: `crates/ponticello-testkit/src/bin/ponticello-source.rs`, `crates/ponticello-testkit/src/songs.rs`, `crates/ponticello-testkit/src/lib.rs`, `crates/ponticello-testkit/Cargo.toml`, `Cargo.lock`, `crates/ponticello-testkit/tests/source.rs`
- Red: `ponticello-source --port N --address HOST --pairing-out FILE`, a program for the Y2Reborn session's emulator; it serves the bridge's own router over TLS. The tests start the program and speak to it through `Http` or `run`. **it_says_when_it_is_ready**: one line `ready PORT` on standard output, also for port 0. **a_whole_sync_brings_two_playlists**: 30 songs, none empty, sizes from about 100 KB to about 5 MB, in two playlists that share some songs. **the_songs_are_mp3_with_tags**: each file starts with an ID3v2.3 tag that has title, artist, album and track number, and after it every frame header is valid up to the last byte. **the_certificate_names_the_address**: `--address localhost` works with the pairing file it wrote, and its URL names that address and port. **hold_and_go**: after the line `hold` on standard input a download does not end; after `go` it does. **few_leaves_three_songs**: after `few` the next sync, started at once, is refused for many removals; `all` brings the songs back. **refuse_key_and_accept_key**: `RefusedKey`, then a good sync. **it_ends_with_its_input**: closing standard input ends the process, also while a download is held. **the_pairing_file_is_private**: mode 0600, and an existing file is not overwritten. **an_unknown_line_is_named**: it is answered with `unknown` on standard output, and the program goes on *(guard)*.
- Fails with: `assertion`
- Green: Each command is answered with one line, `ok COMMAND`, once it is in force. It listens on 127.0.0.1 only: the emulator's guest reaches that as 10.0.2.2. The songs are made in a temporary folder that is removed at the end. The source's 60 seconds between two refreshes must not hide `few` and `all`. Nothing of Music.app, of the music drive or of `~/Library/Application Support/ponticello` is read.
- Test: `cargo test -p ponticello-testkit --locked --test source --test fakes --test fault_server`

### S41 A song that is gone can still have been played
- Kind: code
- Who: sonnet
- Needs: S39
- Files: `crates/ponticello-sync/src/state.rs`, `crates/ponticello-sync/src/intake.rs`, `crates/ponticello-sync/tests/past.rs`
- Red: A song that ends during a sync, after the listens were taken in, and is removed later in that sync, is unknown to the next one, and its listen was dropped. **a_removed_song_keeps_its_listen**: a line with its old path is taken in with its track ID. **so_does_a_forgotten_one**: after `forget`. **so_does_a_moved_one**: a `Commit` with a new path leaves the old path known. **the_song_there_now_wins**: another track that has the path today gets the listen. **an_older_state_file_opens**: one made by the version before, with songs in it, opens, keeps them, and remembers from then on. **a_removal_that_is_abandoned_changes_nothing**: `tracks` is as before *(guard)*.
- Fails with: `assertion`
- Green: A table `past(rel_path PRIMARY KEY, id)`, written in the same transaction as the change, and made at `open` where it is missing. `user_version` stays 1: the program on the owner's player must still open the file. `pub fn past(&self) -> Result<BTreeMap<String, String>, SyncError>`, path to track ID.
- Test: `cargo test -p ponticello-sync --locked --test past --test intake --test state_open --test state_edges --test state_intents --test recover`

### S42 A short look at the card
- Kind: code
- Who: sonnet
- Needs: S41
- Files: `crates/ponticello-sync/src/inventory.rs`, `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/tests/look.rs`, `crates/ponticello-sync/tests/inventory.rs`
- Red: On the owner's Y2 a sync with nothing to do took 107 s with 1,264 songs (2026-12-27), because every sync read 128 KB of every song. **a_song_of_the_right_size_is_not_read**: a recorded file of the right size that cannot be opened (mode 000) is Good. **an_edited_song_of_the_same_size_is_not_removed**: it is unwanted, stays with its bytes, and is in `kept` *(guard)*. **an_edited_song_of_the_same_size_is_not_replaced**: a new revision is wanted; the edited bytes stay, and it is in `kept` *(guard)*. **a_cancel_during_the_look_ends_it**: the flag is set once `fetch` has returned; the result is `Cancelled`, no download is asked for and nothing is removed. **a_cancel_before_the_list_is_asked_for_ends_it**: set in `ping`; `playlists` is not called. **a_missing_song_and_one_of_another_size_are_found**: Missing and Changed as before *(guard)*. Two old tests change in the red commit: **an_edited_file_is_changed** writes another size *(guard)*, and **an_unreadable_card_is_an_error** loses the case of the song itself *(guard)*.
- Fails with: `assertion`
- Green: `take` compares the size only. What protects the user's own files is the check of the fingerprint right before each replacement and each deletion, which stays as it is. The flag is looked at for each song and around each request. `take` keeps its form for the old tests.
- Test: `cargo test -p ponticello-sync --locked --test look --test inventory --test inventory_playlists --test run --test exec_rest --test exec_in_the_way --test unplaced --test playing`

### S43 Music comes even when the plays cannot be handed over
- Kind: code
- Who: sonnet
- Needs: S42
- Files: `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/run_history.rs`, `crates/ponticello-sync/tests/run.rs`, `crates/ponticello-sync/tests/intake.rs`, `crates/ponticello-sync/tests/pull_lines.rs`, `crates/ponticello-sync/tests/playing.rs`, `crates/ponticello-sync/tests/handover.rs`
- Red: Asked for by the Y2Reborn session: a source that cannot store listens stopped every sync before the first song. **a_failure_does_not_stop_the_sync** (takes the place of `a_failure_stops_the_sync`): sending fails, or the receipt leaves one out; the songs come, `listens_failed` is true, and what was not confirmed is still unsent. **the_next_sync_sends_them**: once, and `listens_failed` is false. **a_broken_history_does_not_stop_the_sync**: the history file is not a database; the songs come, and the file has its old bytes. **a_broken_history_keeps_the_listens_file**: with `--listens`, the program ends with 0, the songs are there, the listens file is unchanged. **a_failure_keeps_the_file** changes with it. **lines_name_it**: the `done` line has `listens_failed`. **the_text_names_it**: the text output says that the plays wait for the next sync. **no_mac_is_still_unreachable**: a source that is gone gives `Unreachable`, not a sync without listens. **a_refused_key_is_still_refused**: `RefusedKey` *(guard)*.
- Fails with: `assertion`
- Green: `Report` gets `listens_failed: bool`. `Unreachable`, `RefusedKey` and `Cancelled` still end the sync; every other failure to take in, date or send listens sets the flag and the sync goes on. The state is never repaired or replaced for it.
- Test: `cargo test -p ponticello-sync --locked --test handover --test run_history --test run --test intake --test pull_lines --test pull_history --test pull`

### S44 The test source keeps listens
- Kind: code
- Who: sonnet
- Needs: S40
- Files: `crates/ponticello-testkit/src/bin/ponticello-source.rs`, `crates/ponticello-testkit/Cargo.toml`, `Cargo.lock`, `crates/ponticello-testkit/tests/source_listens.rs`
- Red: **with_history_a_listen_is_stored**: started with `--history`, the program takes a sent listen, and the receipt names it. **listens_prints_them**: the line `listens` on standard input is answered with one JSON object per stored listen (`id`, `track`, `title`, `started`, `ended`, `duration_ms`, `left_at_ms`, `end`), oldest first, then `ok listens`. **twice_is_printed_once**: the same listen sent again. **fail_listens_and_store_listens**: after the first, sending gives an error and stores nothing, while the playlists still answer; after the second it works again. **without_history_it_says_so**: the answer to a sent listen is an error as before, and `listens` prints only `ok listens` *(guard)*. **the_history_goes_at_the_end**: its folder is removed when standard input closes.
- Fails with: `assertion`
- Green: The bridge's own `Ledger` in the temporary folder; nothing is written to Music.app. The bridge is not changed.
- Test: `cargo test -p ponticello-testkit --locked --test source_listens --test source`

### S45 A refused listen is not a sent one
- Kind: code
- Who: sonnet
- Needs: S43
- Files: `crates/ponticello-sync/src/intake.rs`, `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/refused.rs`, `crates/ponticello-sync/tests/run_history.rs`, `crates/ponticello-sync/tests/run.rs`, `crates/ponticello-sync/tests/playing.rs`, `crates/ponticello-sync/tests/handover.rs`, `crates/ponticello-sync/tests/pull_lines.rs`
- Red: Found by the Y2Reborn session on 2026-12-27: its ids were `boot:started:entry`, the Mac takes only 32 lower-case hex digits and refused them all, and the program called them sent. **a_free_id_is_made_a_good_one**: a line with such an id is taken in with the first 32 digits of `sha256_hex` of it, and the bridge's own router and `Ledger` store it. **a_good_id_stays**: 32 lower-case hex digits are not changed *(guard)*. **the_same_free_id_twice_is_one**: also from two files. **two_free_ids_are_two**: nothing is cut off before hashing. **refused_ones_are_counted**: `listens_refused` is their number, `listens_sent` counts only stored ones. **refused_ones_do_not_block** changes with it: those after them are sent, the next sync does not send the refused ones again, and they are still in `History::all`. **lines_and_text_name_them**: `listens_refused` is always in the `done` line; the text says how many the Mac did not accept, and only when there are some.
- Fails with: `assertion`
- Green: `Report` gets `listens_refused: usize`. Refused ones are marked as before, so they are not sent for ever. At least one test sends through the real router into a real `Ledger`: a fake that takes any id cannot find this fault.
- Test: `cargo test -p ponticello-sync --locked --test refused --test run_history --test run --test playing --test handover --test intake --test pull_lines --test pull_history`

### S46 The song that comes next is left alone too
- Kind: code
- Who: sonnet
- Needs: S45
- Files: `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/next.rs`
- Red: Asked for by the Y2Reborn session on 2026-12-27: Reborn holds the next song open for gapless play, and a card with a deleted open file cannot be made read-only again. **the_next_song_is_not_removed**: while another plays; both are in `deferred`. **the_next_song_is_not_replaced**: a new revision is wanted; the old bytes and its line in the playlist stay. **the_next_sync_deals_with_both**: nothing is named any more. **told_on_standard_input**: with `--lines`, `{"playing":"a","next":"b"}` defers both. **a_line_without_next_lifts_it**: a later `{"playing":"a"}`, and one with `"next":null`, leave only the first; `{"playing":null,"next":"b"}` keeps `b`. **a_strange_next_is_none**: a number as `next` counts as none, and `playing` still holds. **a_next_named_during_the_sync_counts**: named during a download, before the rename, and before the old file is deleted. **a_song_that_moves_between_the_two_is_not_missed**: it changes from `next` to `playing`, or back, while it is asked about. **playing_alone_works_as_before** *(guard)*.
- Fails with: `assertion`
- Green: `Sink` gets `fn next(&self) -> Option<String> { None }`, asked at the same places as `playing`. Each line replaces both values at once, under one lock.
- Test: `cargo test -p ponticello-sync --locked --test next --test playing --test pull_lines --test run --test exec_rest --test exec_downloads`

## Stage H: plays and skips

### H1 What Music.app does with plays and skips
- Kind: owner
- Who: coordinator
- Needs: G0
- Test: none
- Do: This writes to Music.app, so only with the owner's word for that day, and only on one throwaway track. Note whether Sync Library is on. Make a silent song of 60 seconds with an odd name, let the owner add it to Music.app, and note its persistent ID. Set played count, played date, skipped count and skipped date with JavaScript for Automation; read them back at once, after Music.app was restarted, and a day later. Does setting a count change its date? Does a smart playlist on `last played` and one on `last skipped` follow, and after how many seconds? If it is not at once, 2.5 and H9 need a wait: write it there. The cutoffs are not measured by hand: the owner said on 2026-12-27 not to wait for that and to use real listening later. Until then the table in 2.5 stands. The owner deletes the track after the reading of 2026-12-28. If the values do not stay, stop: stage H then ends at the ledger, and stage Q comes first.

### H2 Play, skip or nothing
- Kind: code
- Who: haiku
- Needs: P2
- Files: `crates/ponticello-proto/src/listen.rs`, `crates/ponticello-proto/tests/listen.rs`
- Red: The song is 200,000 ms long. **finished_is_a_play**: `Finished` at 200,000, and at 5,000 because a song's stated length can be wrong. **next_in_the_first_two_seconds_is_nothing**: `Next` at 1,999. **next_from_two_seconds_is_a_skip**: `Next` at 2,000 and at 19,999. **next_from_twenty_seconds_is_nothing**: `Next` at 20,000 and at 100,000. **the_last_ten_seconds_are_a_play**: `Next` and `Other` at 190,000. **just_before_the_last_ten_seconds_is_nothing**: `Next` at 189,999. **something_else_is_never_a_skip**: `Other` at 5,000. **a_short_song_prefers_the_play**: a song of 15,000 left with `Next` at 6,000 is a Play, and at 1,000 is Nothing. **past_the_end_does_not_panic**: `Next` at 300,000 is a Play. **json_uses_the_contract_names**: a `Listen` has the keys `leftAtMs` and `durationMs`, and `end` is `next` *(guard)*.
- Fails with: `not yet implemented`
- Green: `outcome`, with the table of 2.5.
- Test: `cargo test -p ponticello-proto --locked --test listen`

### H3 The player's own history
- Kind: code
- Who: sonnet
- Needs: P2
- Files: `crates/ponticello-sync/src/history.rs`, `crates/ponticello-sync/tests/history.rs`
- Red: **what_is_added_is_unsent**: one listen comes back equal. **the_same_id_twice_is_one**: `all` has one, and the first version stays. **oldest_first_and_limited**: three added out of order, limit 2, gives the two with the lowest `started`. **sent_ones_stay_in_all**: after `mark_sent` they are not in `unsent` and are in `all`. **it_survives_a_restart**: open again, and both lists are the same. **rubbish_is_refused_and_kept**: a file of 4096 bytes `x` is `State`, and its bytes do not change. **a_newer_schema_is_refused**: `PRAGMA user_version = 99` is `State`. **reading_while_another_adds**: a second `History` on the same file adds while the first is open; both see it.
- Fails with: `not yet implemented`
- Green: `History`. One table, `user_version` 1, `synchronous` FULL, a busy timeout of 2 seconds. Create the table only in a file that did not exist or is 0 bytes long.
- Test: `cargo test -p ponticello-sync --locked --test history`

### H4 The ledger on the Mac
- Kind: code
- Who: sonnet
- Needs: P2, W2
- Files: `crates/ponticello-bridge/src/ledger.rs`, `crates/ponticello-bridge/src/changes.rs`, `crates/ponticello-bridge/tests/ledger.rs`
- Red: **what_is_stored_is_pending**: two listens are in the receipt and in `pending`. **a_repeat_is_stored_once**: the same listen sent again is in `stored`, and `pending` has it once. **a_repeat_after_done_stays_done**: marked Done and sent again, it is not pending. **another_instance_is_refused**: a track ID of instance `ffffffff` is in `refused` and not in the ledger; the good one beside it is stored. **a_bad_listen_id_is_refused**: `x` is refused. **a_begun_step_hides_its_listens**: they are in `steps` and not in `pending`. **finish_marks_them**: neither pending nor in a step. **abandon_brings_them_back**: pending again. **a_step_survives_a_restart**: open again, and it is there and equal. **a_mark_can_be_read**: each of the four marks comes back from `mark_of`, and an unmarked one is None. **tally_counts**: one pending, one in an open step, one Done, one Doubt gives (2, 1). **the_file_is_private**: mode 0600. **rubbish_is_refused_and_kept**: an error, and the bytes do not change.
- Fails with: `not yet implemented`
- Green: `Ledger`, with a Mutex around the connection. `Mark` derives Debug, Clone, Copy, PartialEq. Nothing is ever deleted from it. In `changes.rs` write only the types, deriving Debug, Clone, PartialEq, and serde for `Step`; H5 does the functions.
- Test: `cargo test -p ponticello-bridge --locked --test ledger`

### H17 Listens without a time
- Kind: code
- Who: sonnet
- Needs: H3
- Files: `crates/ponticello-sync/src/history.rs`, `crates/ponticello-sync/tests/history_undated.rs`
- Red: **an_undated_listen_waits**: after `add_undated`, `undated` is 1 and `unsent` and `all` are empty. **it_survives_a_restart**: open again, `undated` is still 1. **this_boot_gets_the_exact_time**: ended at 60,000 ms and started at 40,000 ms, dated at 100,000 ms with now 1,798,000,100: `started` is 1,798,000,040, `ended` is 1,798,000,060, everything else is as given, and `undated` is 0. **an_earlier_boot_gets_the_start_of_this_one**: boot `a`, dated by boot `b` at 100,000 ms: both times are 1,798,000,000. **earlier_boots_keep_their_order**: three listens A, B, C added in that order with falling `started_ms`, in two earlier boots, come back from `unsent` as A, B, C. **the_same_id_twice_is_one**: undated twice, and undated after a dated `add` of that id, never gives two. **a_time_after_now_is_now**: `ended_ms` greater than `now_ms` in this boot gives `ended` equal to now, no panic. **dating_twice_changes_nothing**: the second `date` returns 0 and `all` is the same *(guard)*. **what_was_sent_stays_sent**: `date` leaves a sent listen sent *(guard)*.
- Fails with: `not yet implemented`
- Green: The three methods, with a second table `undated` in the same file. No player has such a file yet, so `user_version` stays 1 and the table is made together with the first. `date` moves the rows in one transaction.
- Test: `cargo test -p ponticello-sync --locked --test history_undated --test history`

### H16 The ledger's corner cases
- Kind: check
- Who: haiku
- Needs: H4
- Files: `crates/ponticello-bridge/tests/ledger_edges.rs`
- Do: Tests for what the ledger insists on in 2.5; the code exists, so there is no red. One test for each sentence there, with a clear name, and each refused call must leave `pending`, `steps` and `mark_of` as they were. Then the files: another instance's ledger, an empty file, a foreign SQLite file, and a good ledger cut to 50, 100, 4096 and all but 100 bytes are refused and keep their bytes; opening leaves no other file in the folder. For each test, damage `ledger.rs` once, see it fail, and undo; report what you damaged. If a test fails on the code as it is, stop and report.
- Test: `cargo test -p ponticello-bridge --locked --test ledger_edges --test ledger`

### H5 From listens to values for Music.app
- Kind: code
- Who: sonnet
- Needs: H2, H4
- Files: `crates/ponticello-bridge/src/changes.rs`, `crates/ponticello-bridge/tests/changes.rs`
- Red: **plays_of_one_track_are_one_change**: two plays ended at 100 and 300 give `add` 2, `at` 300 and both ids. **plays_and_skips_are_apart**: one of each gives two changes. **nothing_is_listed_apart**: its id is in the second list and in no change. **step_adds_and_dates**: 5 plays, last at 50, and a change of 2 at 300 give 7 and 300. **a_date_never_goes_back**: last play at 900 and a change at 300 give `date_after` 900. **never_played_has_no_date_before**: `date_before` None. **skips_use_the_skip_fields**: a skip step reads `skips` and `last_skip`. **done**, **not_done**, **half_done**: each row of the second table in 2.5. **a_play_on_the_mac_meanwhile_is_doubt**: count as after, and a date that is neither. **a_count_beyond_is_doubt**: count after plus 1. **a_full_counter_does_not_overflow**: `u32::MAX` plays stays `u32::MAX`.
- Fails with: `not yet implemented`
- Green: The three functions. Changes come in the order of their first listen.
- Test: `cargo test -p ponticello-bridge --locked --test changes`

### H6 The script for the history fields
- Kind: check
- Who: sonnet
- Needs: B3
- Files: `crates/ponticello-bridge/src/history.js`
- Do: JavaScript for Automation with `function run(argv)`; the same `PONTICELLO_NOT_RUNNING` check as `music.js`. `facts PID...` looks only at file tracks, as `set` does, and prints an object with one entry for each one found, `{"PID":{"plays":1,"lastPlay":1798318800,"skips":0,"lastSkip":null}}`, dates in Unix seconds; a pid that is not found is left out, and any other error is thrown. `set PID play|skip COUNT SECONDS` finds the one file track with that persistent ID, sets the count, then the date, and prints `{}`; no match or more than one is an error. Any other argument is an error. H1 may not be done yet; if it changes 2.5, this script is corrected then. Try only `facts` against the real Music.app. Do not run `set`: H15 does.
- Test: `osascript -l JavaScript - facts 0000000000000000 < crates/ponticello-bridge/src/history.js | python3 -c 'import json,sys; assert json.load(sys.stdin) == {}'`

### H7 Running that script
- Kind: code
- Who: sonnet
- Needs: B4, H5, H6
- Files: `crates/ponticello-bridge/src/counts.rs`, `crates/ponticello-bridge/src/osa.rs`, `crates/ponticello-bridge/tests/counts.rs`
- Red: The program is a stand-in, as in B4. **facts_are_parsed**: the example of H6 gives those `Facts`. **a_missing_track_is_absent**: two pids asked and one printed gives one entry. **set_passes_the_values**: pid, `play`, `7`, `300` arrive as separate arguments after `set`. **a_skip_is_called_skip**: `skip`. **setting_nothing_is_an_error**: kind `Nothing` is `Failed`, and the program never runs. **a_failure_reads_standard_error**: `(-1743)` is `NotAllowed`. **many_pids_are_split**: 450 pids make three runs of at most 200.
- Fails with: `not yet implemented`
- Green: The trait, and `Counts` for `MusicApp`. Give the runner in `osa.rs` the script as an argument; its behavior stays the same.
- Test: `cargo test -p ponticello-bridge --locked --test counts --test osa`

### H8 Write once, and settle after a break
- Kind: code
- Who: sonnet
- Needs: B11, H4, H5, H7
- Files: `crates/ponticello-bridge/src/apply.rs`, `crates/ponticello-testkit/src/fake_counts.rs`, `crates/ponticello-bridge/tests/apply.rs`
- Red: `FakeCounts` holds `Facts` by pid and logs each `set`. **a_play_arrives**: count and date are right, the listen is Done. **twice_writes_once**: a second `apply` sets nothing. **a_nothing_is_marked**: no `set`, and it is no longer pending. **a_deleted_track_is_gone**: marked Gone, and the others are still written. **a_failure_keeps_it_pending**: `set` fails and the facts are unchanged; the next `apply` writes it once. **set_worked_but_the_answer_was_lost**: the fake writes and then returns `Timeout`; after the next `apply` the count is one higher, not two. **half_a_write_is_completed**: the fake sets the count, not the date, and fails; the next `apply` leaves the right count and date. **doubt_is_never_written_again**: with an open step and other values in Music, it is marked Doubt with no `set`. **facts_failing_changes_nothing**: an error, and all stay pending. **an_empty_library_loses_nothing**: listens of two tracks and `facts` knows neither; an error, no mark, both still pending. **a_step_of_a_deleted_track_is_gone**: an open step whose track is absent, beside a known one, is marked Gone. **one_bad_track_does_not_block**: `set` fails for the first track only; the second is written, and `apply` returns the error at the end. **a_backlog_asks_twice**: 30 changes make 30 `set` calls and two `facts` calls.
- Fails with: `not yet implemented`
- Green: `apply`: settle `steps()`, then `pending()`. One `facts` call for all pids before the first `set` and one after the last, then `verdict` for each step; keep begin and set in order for each. A pid and kind whose step is still open, as after a failed second try of a HalfDone, is left for the next `apply`: `begin` would refuse it. At most 50 changes in one `apply`, so a refresh stays short; the rest wait and show in `unapplied`. Write all of `fake_counts.rs` in the red commit, not as a stub; `new`, `facts_of`, `remove`, `log`, `facts_calls`, `fail_set`, `lose_answer`, `half_set`, `fail_facts`, through `&self`, with Clone sharing the state.
- Test: `cargo test -p ponticello-bridge --locked --test apply`

### H18 A death at every point
- Kind: code
- Who: sonnet
- Needs: H8
- Files: `crates/ponticello-bridge/src/apply.rs`, `crates/ponticello-testkit/src/fake_counts.rs`, `crates/ponticello-bridge/tests/apply_breaks.rs`
- Red: **a_timeout_stops_the_writing**: ten changes, and the first `set` times out; no second `set` is sent, `apply` is an error, the other nine are still pending, and the next `apply` writes all ten once. The rest are guards: **death_after_begin** *(guard)*, **death_between_count_and_date** *(guard)*, **death_after_set** *(guard)*, **the_second_read_fails** *(guard)*, **a_late_write_is_not_doubled** *(guard)*, **a_listen_during_apply_waits** *(guard)*, **half_twice_with_a_new_listen** *(guard)*, **fifty_at_a_time** *(guard)*. After each death the count is exactly one higher in the end, never two.
- Fails with: `assertion`
- Green: As 2.5 says under "When Music.app does not answer".
- Test: `cargo test -p ponticello-bridge --locked --test apply_breaks --test apply`

### H9 The history belongs to a refresh
- Kind: code
- Who: sonnet
- Needs: B12, H18
- Files: `crates/ponticello-bridge/src/source.rs`, `crates/ponticello-bridge/tests/source_history.rs`
- Red: **listens_are_written_before_music_is_read**: one log shared by the two fakes shows `set` before `playlist`. **new_listens_end_the_60_seconds**: refresh, take one listen, refresh at the same second asks Music again. **repeated_listens_do_not**: the same listen again leaves the cache. **it_waits_for_the_smart_playlists**: the shared log shows `set`, `pause`, `playlist`. **nothing_to_write_no_wait**: a refresh with an empty ledger, and one with writing off, log no `pause` *(guard)*. **a_failed_write_still_reads**: `set` fails; the refresh is fresh and `unapplied` is 1. **writing_off_only_collects**: with None for `counts` there is no `set`, and `unapplied` is 1. **no_history_no_listens**: without `with_history`, `take_listens` is an error. **latest_tells_too**: with writing off, a listen taken after the refresh shows as `unapplied` 1 in `latest`.
- Fails with: `not yet implemented`
- Green: `with_history` and `take_listens`, and the order of 2.5 in `refresh`. `take_listens` holds the refresh lock while it adds and clears the 60 seconds; a listen is new when `tally().0` grows. `unapplied` is `tally().0` at the time of the call, in `latest` too, which must not wait for the refresh lock. The test wraps `FakeLibrary` and `FakeCounts` to share a log.
- Test: `cargo test -p ponticello-bridge --locked --test source_history --test source`

### H10 Routes: listens
- Kind: code
- Who: sonnet
- Needs: B17, H9
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/tests/routes_listens.rs`
- Red: **listens_are_received**: a POST with `listens`, a JSON list of two, gives both ids under `listens/stored`. **twenty_five_fit**: 25 listens with the longest possible values are accepted under the 16 KB limit. **twenty_six_are_refused**: code 0, and none is stored *(guard)*. **get_is_refused**: GET gives code 0, and nothing is stored *(guard)*. **not_json_is_an_error**: code 0 *(guard)*. **no_listens_is_10**: code 10. **no_key_is_10**: code 10, and nothing is stored *(guard)*. **the_playlist_says_what_waits**: `getPlaylist` has `ponticello/unapplied` equal to 1 when writing is off and one listen was sent. **a_playlist_does_not_wait_for_the_pause**: while `getPlaylists` is held in the pause after a write, `getPlaylist` answers *(guard)*. **a_list_taken_out_of_the_config_is_not_served**: a saved snapshot holds two playlists and the config only one, and Music does not answer; the other is neither listed nor found, nor is a song that only it holds *(guard)*.
- Fails with: `assertion`
- Green: `ponticelloListens`, and `unapplied` in the reply of `getPlaylist`.
- Test: `cargo test -p ponticello-bridge --locked --test routes_listens --test routes_playlists --test routes_basic`

### H11 The commands know the history
- Kind: code
- Who: sonnet
- Needs: B23, H7, H10
- Files: `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/tests/serve_history.rs`
- Red: **setup_leaves_writing_off**: `write_history` is false in the config, and true with `--write-history`. **serve_keeps_listens**: a listen sent to `serve` is still in `ledger.db` after a restart. **writing_off_never_calls_set**: the stand-in for osascript logs its arguments; after a listen and a refresh there is no `set` *(guard)*. **writing_on_calls_set**: with it on there is one `set`. **doctor_counts_them**: a line `history: 1 waiting, 0 in doubt, writing off`.
- Fails with: `assertion`
- Green: `serve` opens the ledger and calls `with_history` with a `pause` of 5 seconds; `doctor` and `setup` as tested.
- Test: `cargo test -p ponticello-bridge --locked --test serve_history --test serve --test setup`

### H12 The client: send listens
- Kind: code
- Who: sonnet
- Needs: S19
- Files: `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/http_listens.rs`
- Red: With the fault server. **they_go_in_the_body**: a POST to `/rest/ponticelloListens`; the form field `listens` parses to the same list, and the path has no `?`. **the_receipt_is_read**: stored and refused. **an_error_frame_is_an_error**: `Source`. **a_break_is_an_error_not_a_receipt**: a cut reply is `Source`. **twenty_six_are_refused**: `Source`, with no request.
- Fails with: `not yet implemented`
- Green: `send_listens`. No retry here: the next sync sends them again, and the ledger ignores repeats.
- Test: `cargo test -p ponticello-sync --locked --test http_listens --test http_calls`

### H13 The sync sends listens first
- Kind: code
- Who: sonnet
- Needs: H3, S34
- Files: `crates/ponticello-sync/src/run.rs`, `crates/ponticello-sync/tests/run.rs`, `crates/ponticello-sync/tests/run_history.rs`
- Red: With `FakeProvider`. **listens_go_before_the_playlists**: the log has `listens 2` after `ping` and before `playlists`. **sixty_go_in_three_calls**: 25, 25 and 10, and the report says 60. **sent_ones_are_not_sent_again**: the first run logs `listens 2`, and the second adds no `listens` line. **a_failure_stops_the_sync**: `fail_listens(1)` gives `Source`; nothing on the card changes, and all are still unsent. **refused_ones_do_not_block**: with `refuse_listen`, the first run logs `listens 1`, the second adds none, and the listen is still in `all`. **no_history_sends_none**: `history` None gives no `listens` line *(guard)*. **unapplied_is_reported**: the snapshot's number is in the report, with a history and without one. In `tests/run.rs` the helper `report()` expects the snapshot's number, 3, instead of 0, so these fail at red too: **first_sync_brings_everything**, **second_sync_does_nothing**, **a_dropped_track_is_removed**, **a_stale_source_adds_and_keeps**, **every_location_lost_changes_nothing**, **a_lock_left_by_a_crash_does_not_block**, **strangers_are_untouched**.
- Fails with: `assertion`
- Green: Send in batches of 25 until `unsent` is empty; mark each batch after its receipt. An id in neither list of the receipt is `Source`: it must not loop for ever. A failure stops the sync, because a playlist worked out without these listens is out of date.
- Test: `cargo test -p ponticello-sync --locked --test run_history --test run`

### H14 `ponticello-pull` with a history
- Kind: code
- Who: sonnet
- Needs: H10, H12, H13, S24
- Files: `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/pull_history.rs`
- Red: Against the real router with `FakeLibrary`, `FakeCounts` and a real ledger. **a_play_reaches_the_other_side**: one listen in `--history H`; after the run the fake's count is one higher, and the output has `1 listen sent`. **a_song_rotates_out**: the test's library drops a track once its last play is newer than 30 days; the track is played, then one sync removes it from the card and brings the one that took its place. **twice_counts_once**: the history file from before the first run is put back, and after a second run the count is exactly one higher than before the first. **waiting_ones_are_shown**: with writing off, the output has `1 waiting for Music`.
- Fails with: `assertion`
- Green: The option `--history`, and the two lines of output.
- Test: `cargo test -p ponticello-sync --locked --test pull_history --test pull`

### H15 A real rotation
- Kind: owner
- Who: coordinator
- Needs: B24, E2, H1, H11, H14
- Test: none
- Do: Only with the owner's word for that day: this writes play counts and dates to the real library. First copy the library file with Music.app closed. The owner picks five songs from a smart playlist whose rule is `last played is not in the last ...`. Write their facts down. Make a history file with one play for each, turn `write_history` on, and sync into a folder. Compare counts and dates with what was expected, see the five leave the playlist and the folder, and see that no other track's facts changed. Do the same with one skip and a `last skipped` rule. Look again a day later, in case Sync Library puts the old values back. The owner decides whether writing stays on.

## Stage Q: our own smart playlists

### Q1 Reading rules
- Kind: code
- Who: haiku
- Needs: P1
- Files: `crates/ponticello-rules/src/rule.rs`, `crates/ponticello-rules/tests/parse.rs`
- Red: **the_rotation_parses**: a list with `{"all":[{"number":{"field":"rating","op":"is","value":80}},{"inTheLast":{"field":"lastSkipped","count":3,"unit":"months","not":true}},{"inTheLast":{"field":"lastPlayed","count":1,"unit":"months","not":true}}]}` gives those rules in order. **a_list_of_lists_parses**: `any` of four `inPlaylist`, with a limit of 30000 megabytes by `highestRating` and `onlyChecked`. **an_unknown_field_is_named**: field `mood` is `Bad` and names it. **an_unknown_key_is_refused**: an extra key `lmit` is `Bad`. **one_id_twice_is_refused**: `Bad`, naming the ID. **an_empty_all_is_refused**: `Bad`, so a list can never mean everything by accident. **a_limit_of_zero_is_refused**: `Bad`. **zero_days_is_refused**: `Bad`.
- Fails with: `not yet implemented`
- Green: The types and `parse_lists`.
- Test: `cargo test -p ponticello-rules --locked --test parse`

### Q2 Matching text, numbers and dates
- Kind: code
- Who: haiku
- Needs: Q1
- Files: `crates/ponticello-rules/src/matches.rs`, `crates/ponticello-rules/tests/matches.rs`
- Red: **text_ignores_case**: `ROCK` is `rock`, for all six operations. **an_empty_text_contains_nothing**: `Contains` `x` in an empty text is false and `DoesNotContain` is true. **numbers_compare**: 80 against 80 and 60 for the four operations. **inside_the_window**: exactly one day ago is in the last 1 day; one second more is not. **weeks_and_months**: 604,800 s ago is in the last 1 week; 2,628,000 s ago is in the last 1 month, and one second more is not. **never_is_not_in_the_last**: None is false, so a song never played passes `not in the last month`. **the_future_counts_as_recent**: a date after `now` is true. **a_huge_count_does_not_overflow**: `u32::MAX` months is true for date 0.
- Fails with: `not yet implemented`
- Green: The three functions. Text: compare after `to_lowercase`.
- Test: `cargo test -p ponticello-rules --locked --test matches`

### Q3 Limits
- Kind: code
- Who: sonnet
- Needs: Q1
- Files: `crates/ponticello-rules/src/facts.rs`, `crates/ponticello-rules/src/limit.rs`, `crates/ponticello-rules/tests/limit.rs`
- Red: **songs**, **minutes**, **megabytes**: each cuts at the right place; a track that would go over is left out, and the cut ends there. **each_pick**: three tracks for each value of `Pick`. **never_played_is_oldest**: for `LastPlayedOldest` None comes first; for `LastPlayedNewest` last. **ties_are_steady**: equal ratings give the same choice whatever the order of the input. **exactly_full_fits**: a sum equal to the limit. **sizes_do_not_overflow**: two tracks of `u64::MAX` bytes.
- Fails with: `not yet implemented`
- Green: `TrackFacts` and `cut`. Ties go by ID.
- Test: `cargo test -p ponticello-rules --locked --test limit`

### Q4 Working out a list
- Kind: code
- Who: sonnet
- Needs: Q2, Q3
- Files: `crates/ponticello-rules/src/eval.rs`, `crates/ponticello-rules/tests/eval.rs`
- Red: **all_needs_every_rule** and **any_needs_one**: two rules, three tracks. **a_rotation**: four songs of rating 80: never played, played 40 days ago, played 10 days ago, skipped 60 days ago; the rules in the test `the_rotation_parses` of `tests/parse.rs` give the first two. **a_list_of_lists**: `any` of a smart list and a plain playlist from `fixed` gives both, each track once. **not_in_a_playlist**: the rest. **three_deep_works**: A in B in C. **the_inner_limit_counts**: a list whose member list is limited to 1 song gets only that song. **a_circle_is_refused**: A in B in A is `Circle` with both. **an_unknown_playlist_is_refused**: `UnknownPlaylist`, never an empty list. **only_checked**: an unchecked track is out. **order_is_that_of_the_tracks**: without a limit.
- Fails with: `not yet implemented`
- Green: `members`. Work out each list once.
- Test: `cargo test -p ponticello-rules --locked --test eval --test limit`

### Q5 All facts from Music.app
- Kind: code
- Who: sonnet
- Needs: B4, Q3
- Files: `crates/ponticello-bridge/src/music.js`, `crates/ponticello-bridge/src/music.rs`, `crates/ponticello-bridge/src/osa.rs`, `crates/ponticello-bridge/tests/facts.rs`
- Red: With the stand-in of B4. **facts_are_parsed**: columns for two tracks give two `TrackFacts`, with IDs made by the caller's function. **no_date_is_none**: null. **uneven_columns_are_refused**: `Failed`. **a_missing_column_is_refused**: `Failed`, naming it.
- Fails with: `not yet implemented`
- Green: `pub fn parse_facts(json: &str, id: &dyn Fn(&str) -> String) -> Result<Vec<TrackFacts>, LibraryError>` in `music.rs`, `MusicApp::all_facts`, and the command `facts` in `music.js`: one bulk call for each column over the library's file tracks. Run it once for real and report the time; it only reads.
- Test: `cargo test -p ponticello-bridge --locked --test facts --test music --test osa`

### Q6 Compare our answer with Music.app's
- Kind: code
- Who: sonnet
- Needs: B23, Q4, Q5
- Files: `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/src/compare.rs`, `crates/ponticello-bridge/tests/compare.rs`
- Red: **equal_is_exit_0**: `compare --rules FILE --list ID --playlist NAME` prints `same: 3 tracks`. **a_difference_is_exit_1**: it prints the numbers only here and only there, and up to 20 of each with title, rating, plays, last play, skips and last skip. **cloud_tracks_are_left_out**: a member that is no file track is counted apart, not as a difference. **an_unknown_list_is_exit_2**: with the lists that exist. **a_plain_playlist_is_read_from_music**: an `inPlaylist` id that is not in the file is the persistent ID of a playlist in Music.app; its members count. **a_playlist_nobody_has_is_exit_2**: naming the id.
- Fails with: `assertion`
- Green: The command, in a module `compare` that `main.rs` declares. It only reads. Members of plain playlists go into `fixed` as `make_id(Track, instance, pid)`, the same form as `TrackFacts.id`.
- Test: `cargo test -p ponticello-bridge --locked --test compare --test setup`

### Q7 Can Apple's own rules be read?
- Kind: owner
- Who: coordinator
- Needs: G0
- Test: none
- Do: Mostly answered on 2026-12-27: yes, from `Library.musicdb`. In the decoded data the first `SLst` after a playlist's persistent ID (8 bytes, little-endian) is its rule. `SLst`: big-endian, count at +8, any (1) or all (0) at +12, first rule at +136. A rule: field at +0, operator at +4, length of its value at +52, value at +56; field 0 holds another `SLst`. Known fields: 0x19 rating (a range, 80 to 89 is four stars), 0x17 last played, 0x45 last skipped, 0x28 playlist by persistent ID, 0x3c media kind, 0x9a favorite, 0x03 album. Operators: 0x100 between, 0x10 greater, 0x01 is, 0x02000200 not in the last (a negative number, then the unit in seconds), 0x01000002 contains. The limit lies before the `SLst`, at -132: live, one unknown byte, limit on, unit (2 MB, 3 songs, 5 GB); then little-endian the order (0x15 newest added, 0x1a with the second flag byte least recently played, 0x1c highest rating, 0x19 most played) and the amount; then flags, the first being only checked items. Applied to 3s, 4s and 5s, these rules and orders explained every file track in them. Left to do: the other fields, operators and orders, the unknown bytes, and the tasks. The original task: Read only, on a copy. Scripting tells that a playlist is smart, not its rules. Look for them in a copy of `Library.musicdb` (it decodes: AES-128-ECB on the first part after the header, then zlib) and in the XML that File, Library, Export Library writes, which the owner makes by hand. Test on three playlists whose rules the owner reads out: one nested, one with dates, one with a limit. Write down which file, which bytes, and what could not be understood. If it works, add the tasks for an importer here. If not, rules are typed in once as JSON.

### Q8 Our rules against the real library
- Kind: owner
- Who: coordinator
- Needs: Q6
- Test: none
- Do: Write the owner's nested playlist and every list in it as JSON, from what the owner reads out. Run `compare` for each, the inner ones first. Explain every difference: the length of a month, the size of a gigabyte, ties at a limit, unchecked songs, cloud songs. Correct 2.6 and make a task for each fault. Done when every list is the same, or each difference has a reason that the owner accepts.

### Q9 Write the tasks for using our own rules
- Kind: owner
- Who: coordinator
- Needs: Q7, Q8, H15
- Test: none
- Do: What Q7 and Q8 found decides these, so they are not written yet. Add tasks here, in the same form, for: rule lists in the bridge's configuration, served like any other playlist; facts and rules sent to the player; and the player working out its lists between syncs from those facts and its own `History`, among the songs on the card. Then a cold read by a fresh reader, then the owner.

## Stage E: end to end

### E1 A cut at every step
- Kind: check
- Who: sonnet
- Needs: S24, S35
- Files: `crates/ponticello-sync/tests/cuts.rs`, `crates/ponticello-sync/src/exec.rs`, `crates/ponticello-sync/src/files.rs`, `crates/ponticello-sync/src/state.rs`, `crates/ponticello-sync/src/recover.rs`
- Do: `cuts.rs` starts with `#![cfg(feature = "cuts")]`. Behind the Cargo feature `cuts`, off by default, call `cut("name")` before and after every rename, delete and state change; it ends the process when the variable `PONTICELLO_CUT` names it, with SIGKILL, because an abort leaves a crash report on the Mac each time. The test runs `ponticello-pull` once for each name, on a card that needs one addition, one replacement and one removal, then runs it again without a cut. After the second run the card must equal that of a run without a cut, with no part files and no intents, and a user's own files must be unchanged. The test reads the list of names from one constant and fails if a name was never reached. If a cut finds a real fault: stop and report; the fix is its own task.
- Test: `cargo test -p ponticello-sync --locked --features cuts --test cuts`

### E2 The real library to a folder
- Kind: owner
- Who: coordinator
- Needs: B24, S24
- Test: none
- Do: On the Mac, sync the real `Y2 Sync` playlist into an empty folder on the internal disk. Compare every file with its source. Run again: no downloads. Take one song out of the playlist and run again: only that file goes. Write down the times.

### E3 On the player, by hand
- Kind: owner
- Who: owner
- Needs: P3, E2
- Test: none
- Do: The owner agrees to try it on their Y2. Copy `ponticello-pull` and `pairing.json` over, and sync a playlist of about 20 songs over Wi-Fi as the player's own user, not root. Write down: MB each second, processor load, memory, whether playback stutters, and what Reborn shows after its own scan. If TLS is what limits the speed, that is a new task. Check that Reborn does not list `.ponticello`.

### G1 The engine is good enough for a button
- Kind: owner
- Who: owner
- Needs: E1, E3
- Test: none
- Do: The owner decides whether to go on to Reborn. Writing to Music.app (H15) comes later and does not hold this up: on 2026-12-27 the owner put syncing to the player first.

## Stage R: the button

### R1 Hand the Reborn work to its own session
- Kind: owner
- Who: coordinator
- Needs: G1, H17
- Test: none
- Do: The Y2Reborn session does this work in its own repository and tracker (1.1, 14); no R2 onward is written here. Send it a request with the interface of 2.4 and 2.5, how to build the crates, and what the owner wants to be able to do, and answer its questions. If it needs a change in our crates, that is a task here. The request covers: the crate in its vendored, offline build; a Sync Music entry in a fitting menu; the page with progress, cancel, result and last sync time; the worker thread and staying awake while it runs; starting the existing library scan (`ScanLibrary` on 2026-12-26) and saying "index pending" until it is done; not removing the song that is playing; choosing the pairing file from storage and moving it to protected internal storage; the question before many removals; writing one `Listen` for each song that ends, with the position where it was left and whether Next, the end or something else ended it, only for files that `State::tracks` knows, and never before the clock can be trusted (Reborn already stamps late in `scrobbling.rs`); no sync before that either, since our certificates start in 1975 and a player that thinks it is 1970 refuses them; `History` on internal storage, written off the playback path; a `root` that is a folder inside the card, never the mount point itself, because an unmounted mount point is an existing empty folder and would pass for a card. Settled with that session on 2026-12-27: power loss or a crash in the middle of a song records nothing; with Repeat One each pass that reaches the end is its own `Finished` listen; one rusqlite for their whole workspace (0.37.0 in both locks), and the request names exact versions and features, since their image builds offline. The clock can be untrusted for whole boots, so without a trusted time the player stores a listen with `add_undated` and calls `date` later (2.5, H17); the field to read there is `tls_ready` in `/run/y2/time-status.json`. On 2026-12-27 Reborn recorded counted plays only, with its own rule (half the song or 4 minutes), and no skips. Done when that session has landed it and the owner has tried it.

## Stage V: stars

### V2 Whose star counts
- Kind: code
- Who: sonnet
- Needs: P2
- Files: `crates/ponticello-proto/src/lib.rs`, `crates/ponticello-proto/src/stars.rs`, `crates/ponticello-proto/tests/stars.rs`
- Red: The table in 2.7, one test for each row and its exceptions. **a_new_star_on_the_mac_is_given**: no entry, Mac 80: given 80. **no_star_anywhere_says_nothing**: no entry, Mac 0. **agreed_is_silent**: 80, mac 80, Mac 80. **agreed_by_chance_is_told**: 80, mac 0, Mac 80: given 80. **the_mac_changed**: 60, mac 60, Mac 100: given 100. **the_mac_cleared_it**: 60, mac 60, Mac 0: given 0. **the_player_changed**: 100, mac 60, Mac 60: a wish 60 to 100, nothing given. **the_player_cleared_it**: 0, mac 60, Mac 60: a wish 60 to 0. **both_changed_the_mac_wins**: 20, mac 60, Mac 100: given 100, no wish. **over_100_is_no_entry**: 101, mac 60, Mac 60: given 60. **a_strange_track_is_left_out**: an entry the Mac does not know gives neither. **the_first_of_two_counts**: the same track with 100 and then 20, both mac 60, Mac 60: one wish, for 100. **in_order_of_track**: three of each, sent in reverse. **json_names** *(guard)*: `Star` reads `{"track":"t","rating":80,"mac":60}`, and `Stars` prints `{"given":[{"track":"t","rating":80}],"written":1,"waiting":2}`.
- Fails with: `not yet implemented`
- Green: The types and `settle`, without I/O. The types are complete in the red commit.
- Test: `cargo test -p ponticello-proto --locked --test stars`

### V3 The script for the stars
- Kind: check
- Who: sonnet
- Needs: H6
- Files: `crates/ponticello-bridge/src/stars.js`
- Do: As `history.js` (H6), with the same `PONTICELLO_NOT_RUNNING` and `PONTICELLO_LIBRARY_CHANGED` checks. `read` prints `{"pid":[...],"rating":[...]}` for all file tracks of the library, from whole columns; a track whose `ratingKind` is not `user` has 0. `set PID BEFORE RATING ...` takes 1 to 200 triples and checks all of them before it writes anything: a pid of 16 upper-case hex digits, numbers from 0 to 100. For each: find the file tracks with that persistent ID; if there is not exactly one, or its present value (0 when not `user`) is neither BEFORE nor RATING, leave it. If it has RATING already, it counts as done. Otherwise set `rating`, read it back, and count it as done only if it is RATING. An error with one track does not stop the others, except -1712 and -1743, which are thrown. Print the list of pids that are done. Any other argument is an error. Try only `read` against the real Music.app; do not run `set` there. Try `set` with `Application` replaced by a stand-in object in a copy under `tmp/`.
- Test: `osascript -l JavaScript - read < crates/ponticello-bridge/src/stars.js | python3 -c 'import json,sys; d=json.load(sys.stdin); assert len(d["pid"]) == len(d["rating"]) > 0 and all(0 <= r <= 100 for r in d["rating"])'`

### V4 Running that script
- Kind: code
- Who: sonnet
- Needs: H7, V3
- Files: `crates/ponticello-bridge/src/lib.rs`, `crates/ponticello-bridge/src/stars.rs`, `crates/ponticello-bridge/tests/stars.rs`
- Red: The program is a stand-in, as in H7. **stars_are_read**: two pids and `[80,0]` give both. **columns_of_two_lengths_are_an_error**: `Failed`. **over_100_is_an_error**: `Failed`. **set_passes_the_values**: two wishes arrive as `set`, then pid, before, rating of the first, then of the second. **set_returns_what_is_done**: the program prints one of two pids; that one is returned. **a_pid_nobody_asked_for_is_dropped**: the program prints another pid; it is not returned. **setting_nothing_does_not_run**: an empty list gives an empty list, and the program never runs. **more_than_200_is_an_error**: `Failed`, and the program never runs. **a_failure_reads_standard_error**: `(-1743)` is `NotAllowed`.
- Fails with: `not yet implemented`
- Green: `StarBook`, and its implementation for `MusicApp` with `ask` and `stars.js`.
- Test: `cargo test -p ponticello-bridge --locked --test stars --test counts --test osa`

### V5 The ledger remembers stars
- Kind: code
- Who: sonnet
- Needs: H16, V2
- Files: `crates/ponticello-bridge/src/ledger.rs`, `crates/ponticello-bridge/tests/ledger_stars.rs`
- Red: **they_wait**: two wishes kept are read back in order of track, also after opening the file again. **the_next_ones_replace_them**: then only the new ones wait. **none_replaces_them_too**: an empty list leaves none. **the_log_keeps_all**: two calls with times 100 and 200 are both there, oldest first, also after `keep_waiting`. **an_old_ledger_gets_the_tables**: a file made with the three tables of H4 only, with one listen in it, opens; the listen is still pending and stars can be kept. **a_repeated_track_is_refused**: the same track twice in one `keep_waiting` is an error, and what waited before still waits. **listens_do_not_notice** *(guard)*: `tally` stays `(0, 0)`.
- Fails with: `not yet implemented`
- Green: Two tables more, made at `open` when they are missing, in one transaction, after the checks that the file is ours. `user_version` stays 1.
- Test: `cargo test -p ponticello-bridge --locked --test ledger_stars --test ledger --test ledger_edges`

### V6 Stars at the source
- Kind: code
- Who: sonnet
- Needs: H9, V4, V5
- Files: `crates/ponticello-bridge/src/source.rs`, `crates/ponticello-bridge/tests/source_stars.rs`
- Red: The test has its own `StarBook` in memory, which logs its calls and can fail. **stars_of_served_tracks_are_given**: the library has a rated track in the playlist and one outside; only the first is given. **a_wish_waits_when_writing_is_off**: `waiting` 1, `written` 0, `set` never called, and it is in `waiting_stars` with its track id. **a_wish_taken_back_is_forgotten**: the next call has no wish; nothing waits. **a_wish_is_written**: with writing on, `set` gets the pid, before and rating; the reply gives the new value, `written` 1, `waiting` 0. **it_is_logged_before_it_is_written**: `set` fails; the wish is in `star_log`, the call still succeeds with `waiting` 1 and the Mac's own changes given. **one_that_was_not_done_waits**: two wishes, `set` returns one. **at_most_100**: 150 wishes; one `set` with 100, `waiting` 50. **writing_asks_music_again**: after a written star the next `refresh` reads the playlists although 60 seconds are not over; with writing off it does not. **reading_fails**: an error, and what waited before still waits. **no_playlists_yet**: an error, and Music is not asked. **without_stars_it_is_an_error**: a `Source` without `with_stars`.
- Fails with: `not yet implemented`
- Green: Under the lock `asked`, as `take_listens`. Tracks are those in `entry` of the last snapshot's playlists, with `make_id` and `parse_id` between pid and track id. The log and the waiting list are in the ledger of `with_history`; without one it is an error.
- Test: `cargo test -p ponticello-bridge --locked --test source_stars --test source --test source_history`

### V7 The bridge takes stars
- Kind: code
- Who: sonnet
- Needs: H11, V6
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/src/config.rs`, `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/tests/*.rs`, `crates/ponticello-sync/tests/*.rs`, `crates/ponticello-testkit/src/bin/ponticello-source.rs`
- Red: In `routes_stars.rs`: **stars_come_back**: a POST with one entry gets the reply of 2.7 under `stars`. **get_is_refused**: code 0. **the_key_comes_first**: a wrong key is refused and the library is not asked. **a_list_that_does_not_read_is_refused**: code 0, and nothing of the text is in the reply. **a_long_list_fits**: 25,000 entries with real ids are answered (the owner's library has 24,502 songs, 20,180 of them rated). **other_methods_keep_their_limit** *(guard)*: 20 KB sent to `ping` is still refused. **music_silent_is_an_error**: code 0, and no path is in the reply. In `serve_stars.rs`, with a stand-in for `osascript` as in `serve_history.rs`: **off_by_default**: a `config.toml` without `write_stars` serves, a wish waits, and the stand-in never gets `set`. **on_when_configured**: with `write_stars = true` it gets `set`. **doctor_counts_the_waiting**: prints `stars: 1 waiting, writing off`.
- Fails with: `assertion`
- Green: `write_stars` in `Config`, false when missing. A route of its own for `/rest/ponticelloStars` and `/rest/ponticelloStars.view` with a body limit of 8 MB, through the same `serve`. `serve` always gives the source a `StarBook`. Other test files change in one way only: `write_stars: false` in each `Config` they build.
- Test: `cargo test -p ponticello-bridge --locked`

### V8 The player's side
- Kind: code
- Who: sonnet
- Needs: S41, V2
- Files: `crates/ponticello-sync/src/lib.rs`, `crates/ponticello-sync/src/stars.rs`, `crates/ponticello-sync/src/provider.rs`, `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/tests/stars.rs`
- Red: The test has its own `Provider`, which keeps what it was sent and answers as told. **entries_go_out_by_track**: a line with a known path goes out with its track id, `rating` and `mac`. **paths_ignore_case**: `MUSIC/A.MP3` is `Music/a.mp3`. **no_mac_is_0**: `mac` null, and missing. **a_strange_path_is_left_out**, **a_line_that_does_not_read_is_left_out**: the others still go. **a_torn_last_line_is_left_out**: no newline at its end. **given_becomes_a_line**: given 100 for a song the player has at 80: `rating` 100, `mac` 100, `was` 80. **was_is_null_without_an_entry**. **a_song_not_on_the_card_gets_no_line**. **an_old_path_counts**: an entry under a past path goes out for its track; nothing given: the line has the present path, the old `rating` and `mac`, and `was` null. **the_present_path_wins**: entries under both; only the present one goes out. **a_failure_leaves_the_old_file**: the provider fails; the error comes back and `out` is unchanged. **no_file_is_no_entry**: `file` is missing; an empty list is sent and the Mac's stars arrive. **the_first_file_stays**: it is never changed or deleted. **the_client_sends_stars**: `Http` against a small server on 127.0.0.1 sends method `ponticelloStars` with field `stars`, and reads the reply.
- Fails with: `not yet implemented`
- Green: `exchange`, with `write_atomic` for `out`. Paths and track ids from `State`, as `known` in `intake.rs` does it; share that function rather than copy it only if `intake.rs` need not change.
- Test: `cargo test -p ponticello-sync --locked --test stars --test intake --test http_calls`

### V9 `ponticello-pull` with stars
- Kind: code
- Who: sonnet
- Needs: V7, V8
- Files: `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/pull_stars.rs`
- Red: The real router with a `StarBook` in memory. **a_star_goes_both_ways**: `--stars FILE --stars-out OUT --lines`: one star from the Mac is in OUT, and one of the player's waits. The last line has `stars_given` 1, `stars_written` 0, `stars_waiting` 1, `stars_failed` false. **the_next_sync_agrees**: OUT taken in as 2.7 says; the second sync gives nothing more. **a_new_song_gets_its_star_at_once**: a song downloaded in this sync. **without_the_options_nothing_changes** *(guard)*: no request `ponticelloStars`, and none of the four fields. **one_option_alone_is_an_error**: `arguments`, exit 2. **a_mac_that_does_not_know_stars**: the method is unknown there; the sync is `done`, exit 0, `stars_failed` true, the others 0. **a_failed_sync_sends_no_stars**: refused for space; no request. **a_cancelled_sync_sends_no_stars**. **features_are_told**: `--features` alone prints exactly the line of 2.7 and exits 0. **features_with_another_option_is_an_error**: exit 2.
- Fails with: `assertion`
- Green: After `run` succeeded and its lock is gone. Also in the summary without `--lines`: `1 star from the Mac`, `1 star waiting for Music`.
- Test: `cargo test -p ponticello-sync --locked --test pull_stars --test pull_lines --test pull_history --test pull`

### V10 The test source has stars
- Kind: code
- Who: sonnet
- Needs: V9
- Files: `crates/ponticello-testkit/src/bin/ponticello-source.rs`, `crates/ponticello-testkit/tests/source_stars.rs`
- Red: With `--history`. **a_star_set_there_arrives**: the command `star 1 80` gives the first song of the first list 80; a request gets it. **a_wish_waits**, and after `write_stars` **a_wish_is_written**. **stars_are_shown**: the command `stars` prints one line for each rated song, `{"track":...,"title":...,"rating":80}`, then `ok stars`. **keep_stars_stops_writing**. **a_star_that_is_none**: `star 1 101`, `star 99 80` and `star x` print `unknown` and the line. **stars_can_fail**: after `fail_stars` a request gets code 0, after `serve_stars` it works.
- Fails with: `assertion`
- Green: A `StarBook` in memory that the commands share.
- Test: `cargo test -p ponticello-testkit --locked`

### V11 Stars only of the playlists in the configuration
- Kind: code
- Who: sonnet
- Needs: V7
- Files: `crates/ponticello-bridge/src/source.rs`, `crates/ponticello-bridge/tests/stars_removed_list.rs`
- Red: Found by the worker of V7. After a restart while Music.app is silent, the saved snapshot can hold a playlist that is no longer in `config.toml`. **a_removed_playlist_gives_no_stars**: a snapshot of two playlists is saved, a new `Source` has only the first in its `Config`, the library fails, `refresh` gives the old list; a rated song only in the second is not given. **a_removed_playlist_takes_no_stars**: a wish for that song, with writing on: `set` is never called, nothing waits. **a_song_in_both_still_counts** *(guard)*: it is given.
- Fails with: `assertion`
- Green: `take_stars` looks only at lists whose id is made from `self.playlists`.
- Test: `cargo test -p ponticello-bridge --locked --test stars_removed_list --test source_stars`

### V1 Stars into Music.app
- Kind: owner
- Who: owner
- Needs: R1, V9
- Test: none
- Do: Only on the owner's word for that day. Back up the ratings first: `read` of `stars.js` into a file under the state folder. Rate the test song of H1 on the player, set `write_stars = true`, restart the bridge, sync; Music.app shows the star, `star_log` has it, and no other rating changed against the backup. Watch whether a smart playlist follows within the pause of 2.5.

## Stage F: photos

### F1 The script for Photos.app
- Kind: check
- Who: sonnet
- Needs: H6
- Files: `crates/ponticello-bridge/src/photos.js`
- Do: As `stars.js`: JavaScript for Automation with `function run(argv)`, a throw of `PONTICELLO_NOT_RUNNING` when Photos.app does not run, whole columns with the column of ids read again at the end and `PONTICELLO_LIBRARY_CHANGED` when it differs. `albums` prints `[[ID,NAME,COUNT],...]`. `album ID` prints `{"id":...,"name":...,"items":{"id":[...],"filename":[...],"taken":[...],"width":[...],"height":[...],"size":[...]}}`, `taken` in Unix seconds (0 when there is none), numbers that are missing as 0; an unknown album throws `PONTICELLO_ALBUM_MISSING`. `export ITEMID FOLDER` exports that one item, rendered, not the original, into the existing FOLDER and prints `{}`. Any other argument is an error. It uses no command that changes anything in Photos.app: no `delete`, `add`, `make`, `import`, no property is set. Against the real Photos.app only the album named `Y2` may be read and exported, into `tmp/`; print no other album's content.
- Test: `osascript -l JavaScript - albums < crates/ponticello-bridge/src/photos.js | python3 -c 'import json,sys; assert any(a[1] == "Y2" and a[2] > 0 for a in json.load(sys.stdin))'`

### F2 Types of photos
- Kind: code
- Who: sonnet
- Needs: V2
- Files: `crates/ponticello-proto/src/lib.rs`, `crates/ponticello-proto/src/photos.rs`, `crates/ponticello-proto/tests/photos.rs`
- Red: `photo_id(instance, item, filename, taken, width, height, size) -> String` and `photo_path(album: &str, photo: &Photo, clean: &dyn Fn(&str, usize) -> String) -> String`. **the_id_has_its_form**: `ph-5ca1ab1e-` and 16 lower-case hex. **each_part_changes_the_id**: one change of each of the six gives another id. **parts_do_not_run_together**: item `a` with filename `b1` and item `ab` with `1` differ. **the_path_is_as_agreed**: album `Y2`, name `IMG_0412.HEIC`, taken `2008-06-14 153012` gives `Y2/2008-06-14 153012 IMG_0412 ~XXXXXXXX.jpg` with the first 8 hex digits of the id's last part. **no_date_goes_last**: an empty `taken` gives `undated IMG_0412 ~XXXXXXXX.jpg`. **parts_are_cleaned**: album and name go through `clean`, with 60 and 80 bytes. **the_json_is_camel_case** *(guard)*: `Photos` reads `{"albums":[{"id":"a","name":"Y2","photos":[{"id":"p","name":"n.jpg","taken":"","size":3,"rev":"3-1"}]}],"pending":1,"failed":["ph-x"]}`.
- Fails with: `not yet implemented`
- Green: No I/O. `clean` is passed in because it lives in `ponticello-sync`.
- Test: `cargo test -p ponticello-proto --locked --test photos`

### F3 Running the script, and sips
- Kind: code
- Who: sonnet
- Needs: F1, F2, V4
- Files: `crates/ponticello-bridge/src/lib.rs`, `crates/ponticello-bridge/src/photobook.rs`, `crates/ponticello-bridge/tests/photobook.rs`
- Red: All programs are stand-ins. **albums_are_read**. **an_album_is_read**: two items with all six values. **columns_of_two_lengths_are_an_error**. **a_missing_album_is_named**: `PlaylistMissing` with the id. **one_picture_comes_out**: the stand-in writes `IMG 1.jpeg` into the folder it was given; `sips` gets it, and the result is the file `sips` wrote. **a_small_picture_is_not_enlarged**: `sips -g` says 678 by 276; it is not called with `-Z`. **a_large_one_is_made_smaller**: 4000 by 3000; `-Z 1440`. **no_file_is_a_failure**: the script succeeds and the folder stays empty: `Failed`. **photos_is_opened_once**: the first run says `PONTICELLO_NOT_RUNNING`; `open -gja Photos` runs, then the script again. **a_hanging_script_ends**: `Timeout`, with a limit of 200 ms. **an_id_is_passed_whole**: an id with `/` and spaces arrives as one argument. **private_parts_are_cut_out**: a small JPEG made in the test with APP0, APP1 (Exif with a GPS part), APP2, APP13, APP14 and COM comes out with APP0, APP2 and APP14 only, and the bytes from the start of the picture data on are the same. **a_file_that_is_no_jpeg_is_a_failure**, **a_torn_jpeg_is_a_failure**: a segment longer than the file. **a_rotation_left_in_is_a_failure**: Exif with orientation 6.
- Fails with: `not yet implemented`
- Green: `PhotosApp`. JPEG quality 85. The script exports into a new folder inside the one given, which is gone afterwards. Take the running of a script from `osa.rs`; if that needs a change there, stop and report.
- Test: `cargo test -p ponticello-bridge --locked --test photobook --test osa`

### F4 The gallery
- Kind: code
- Who: sonnet
- Needs: F3
- Files: `crates/ponticello-bridge/src/lib.rs`, `crates/ponticello-bridge/src/gallery.rs`, `crates/ponticello-bridge/tests/gallery.rs`
- Red: The test has its own `PhotoBook` in memory, which logs its calls, and a clock it moves. **a_picture_is_made_once**: two requests, one export; the reply has its size, and `rev` as `Opened::rev` gives it. **time_runs_out**: each export takes 12 seconds of the clock; the first reply has 3 ready and 2 `pending` of 5, the second all. **a_failure_is_named_and_rests**: `failed` has its id; no new try within an hour, one after it. **a_video_is_left_out**: `a.MOV` is in no number. **a_picture_in_two_albums_is_made_once**. **what_left_the_album_is_deleted**. **an_album_that_fails_deletes_nothing**: the second album fails; an error, and all files stay. **no_albums_ask_nobody**. **only_ids_of_ours_open**: `open` with another instance, with `ph-../../x`, and with an id no album names, gives nothing; with a right one the file. **strange_files_stay**: `notes.txt` in the folder is not deleted. **a_half_made_file_is_not_served**: a leftover of a cut write is neither listed nor opened, and goes; also what a cut export left, files and folders that begin with `export-`. **after_a_restart_nothing_is_made_again**: a new `Gallery` on the same folder.
- Fails with: `not yet implemented`
- Green: One request at a time, under a lock; `open` never waits for it.
- Test: `cargo test -p ponticello-bridge --locked --test gallery`

### F5 The bridge serves photos
- Kind: code
- Who: sonnet
- Needs: F4, V11
- Files: `crates/ponticello-bridge/src/routes.rs`, `crates/ponticello-bridge/src/config.rs`, `crates/ponticello-bridge/src/main.rs`, `crates/ponticello-bridge/tests/*.rs`, `crates/ponticello-sync/tests/*.rs`, `crates/ponticello-testkit/src/bin/ponticello-source.rs`, `crates/ponticello-testkit/tests/*.rs`
- Red: In `routes_photos.rs`: **photos_are_listed**. **get_is_refused**. **the_key_comes_first**: and the book is not asked. **a_photo_is_downloaded**: `image/jpeg`, its bytes and ETag. **a_range_works**: from byte 2 with the right `If-Range` gives 206. **a_strange_photo_is_not_found**: code 70. **a_failing_book_is_an_error**: code 0, and no path is in the reply. **without_photos_there_are_none**: an `App` without a gallery gives an empty list. In `serve_photos.rs`, with stand-ins: **configured_albums_are_served**, **a_config_without_albums_still_loads** *(guard)*, **albums_are_printed**: the command `albums` prints `ID<tab>NAME`, **doctor_tells_of_photos**: `photos: Y2, 2 pictures`.
- Fails with: `assertion`
- Green: `App` gets `gallery: Option<Gallery>`, `Config` gets `photo_albums`. The options `--osascript` and new ones for `sips` and `open` serve the tests. Time limits: 20 s for reading an album and for one export, because the player waits 60 s for an answer; 120 s for the command `albums`, which took 24 s on the owner's library. Other test files change only where they build a `Config` or an `App`.
- Test: `cargo test -p ponticello-bridge --locked`

### F6 The player's photos
- Kind: code
- Who: sonnet
- Needs: F2, S46
- Files: `crates/ponticello-sync/src/lib.rs`, `crates/ponticello-sync/src/photos.rs`, `crates/ponticello-sync/src/provider.rs`, `crates/ponticello-sync/src/http.rs`, `crates/ponticello-sync/src/model.rs`, `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/photos.rs`
- Red: The test has its own `Provider`. **pictures_arrive**: two albums; paths as in 2.8, bytes right, `added` right. **the_second_time_nothing_happens**: no download. **a_picture_that_left_is_removed**, and **its_empty_album_goes_too**. **pending_asks_again**: 3, 1, 0 pending: three requests. **pending_that_stays_stops**: 3 and 3: two requests, what is ready arrives, nothing is removed. **a_failed_one_stops_no_removals**: one picture failed, another left the album: that one goes. **a_failed_one_that_is_there_stays**: its file from an earlier sync is kept, although no album lists it. **strange_files_stay**: `cover.png`, `holiday.jpg` and `x ~12345678.png` and their folder stay. **a_wrong_size_is_fetched_again**. **a_missing_folder_is_storage**: and it is not created. **a_link_is_not_followed**: an album folder that is a link to elsewhere: an error, and nothing there is touched. **no_space_fetches_nothing**: `NoSpace`, and nothing is removed either. **cancel_stops_between_two**: what is there stays whole. **a_cut_download_leaves_no_picture**: the provider fails in the middle: no `.jpg`, and the next run removes the `.part` and completes. **an_old_mac_is_an_error**: the default of the trait. **an_album_name_cannot_leave**: `../x` stays inside. **a_strange_date_is_refused**: `taken` that is neither empty nor of the form `dddd-dd-dd dddddd`, such as `../../x`, is a `Source` error before anything is written. **progress_is_told**: 1 of 2, 2 of 2.
- Fails with: `not yet implemented`
- Green: `fn photos(&self) -> Result<Photos, SyncError>` in `Provider` with a default that is an error. Downloads go through `Provider::download` with a `TrackInfo` made from the photo. `Event` gets `Photos { done, of }`; the only change in `ponticello-pull.rs` is its line in `Lines`, as 2.8 gives it.
- Test: `cargo test -p ponticello-sync --locked --test photos --test http_calls --test http_download`

### F7 `ponticello-pull --photos`
- Kind: code
- Who: sonnet
- Needs: F5, F6, V9
- Files: `crates/ponticello-sync/src/bin/ponticello-pull.rs`, `crates/ponticello-sync/tests/pull_photos.rs`, `crates/ponticello-sync/tests/pull_stars.rs`
- Red: The real router with a `PhotoBook` in memory. **photos_come_with_a_sync**: with `--lines`; the four fields and at least one `photos` event. **without_the_option_nothing_changes** *(guard)*. **photos_fail_and_the_music_stays_done**: `photos_failed` true, exit 0. **a_failed_sync_brings_no_photos**. **features_name_photos**: `{"features":["listens","stars","photos"]}`. **features_are_told** (V9's test) changes to the same line. **cancelled_among_photos**: `cancel` while the photos come: `done`, with `photos_failed` true. **the_summary_tells**: without `--lines`: `2 photos added, 0 removed`.
- Fails with: `assertion`
- Green: After the stars. The test of V9 for the features changes to the new line; nothing else there does.
- Test: `cargo test -p ponticello-sync --locked --test pull_photos --test pull_stars --test pull_lines`

### F8 The test source has photos
- Kind: code
- Who: sonnet
- Needs: F7, V10
- Files: `crates/ponticello-testkit/src/bin/ponticello-source.rs`, `crates/ponticello-testkit/tests/source_photos.rs`
- Red: With the new option `--photos FOLDER`, a folder of folders with JPEGs that the user of the program gives. **its_folders_are_albums**. **a_new_file_is_seen**: put there while it runs. **a_deleted_one_goes**. **photos_can_fail**: `fail_photos`, then `serve_photos`. **without_the_option_there_are_none** *(guard)*.
- Fails with: `assertion`
- Green: A `PhotoBook` over that folder; `export` copies the file.
- Test: `cargo test -p ponticello-testkit --locked`
