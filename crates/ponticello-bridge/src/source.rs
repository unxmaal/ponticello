use crate::apply::apply;
use crate::config::Config;
use crate::counts::Counts;
use crate::ledger::Ledger;
use crate::library::Library;
use crate::roots::{RootError, Roots};
use crate::snapshot::{build, Snapshot, SnapshotError};
use crate::stars::StarBook;
use crate::store;
use ponticello_proto::ids::{make_id, parse_id, IdKind};
use ponticello_proto::listen::{Listen, Receipt};
use ponticello_proto::stars::{settle, Given, Star, Stars, Wish};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const FRESH_SECONDS: i64 = 60;
// Each takes a tenth of a second or two, and the player waits 60 seconds.
const STARS_AT_ONCE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    Drive(String),
    Library(String),
    LooksBroken(String),
}

#[derive(Debug, Clone)]
pub struct Served {
    pub snapshot: Arc<Snapshot>,
    pub stale: bool,
    pub unapplied: u32,
}

struct History {
    ledger: Ledger,
    counts: Option<Box<dyn Counts>>,
    pause: Box<dyn Fn() + Send + Sync>,
}

struct StarKeeping {
    book: Box<dyn StarBook>,
    write: bool,
}

pub struct Source {
    library: Box<dyn Library>,
    roots: Arc<Roots>,
    instance: String,
    playlists: Vec<String>,
    file: PathBuf,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    // When the last fresh snapshot was made. Held for a whole refresh, which also guards the file.
    asked: Mutex<Option<i64>>,
    // Apart from `asked`, so `latest` never waits for Music.
    served: Mutex<Option<Served>>,
    history: Option<History>,
    stars: Option<StarKeeping>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn drive(error: RootError) -> SourceError {
    SourceError::Drive(format!("{error:?}"))
}

impl Source {
    pub fn new(
        library: Box<dyn Library>,
        roots: Arc<Roots>,
        config: &Config,
        file: PathBuf,
        clock: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Source {
        Source {
            library,
            roots,
            instance: config.instance.clone(),
            playlists: config.playlists.clone(),
            file,
            clock,
            asked: Mutex::new(None),
            served: Mutex::new(None),
            history: None,
            stars: None,
        }
    }

    pub fn with_history(
        mut self,
        ledger: Ledger,
        counts: Option<Box<dyn Counts>>,
        pause: Box<dyn Fn() + Send + Sync>,
    ) -> Source {
        self.history = Some(History {
            ledger,
            counts,
            pause,
        });
        self
    }

    pub fn take_listens(&self, listens: &[Listen]) -> Result<Receipt, String> {
        let history = self.history.as_ref().ok_or("no history is kept")?;
        let mut asked = lock(&self.asked);
        let before = history.ledger.tally()?.0;
        let receipt = history.ledger.add(listens)?;
        // They are stored by now, so a failed count only costs one more read.
        if history
            .ledger
            .tally()
            .map_or(true, |after| after.0 > before)
        {
            *asked = None;
        }
        Ok(receipt)
    }

    pub fn with_stars(mut self, book: Box<dyn StarBook>, write: bool) -> Source {
        self.stars = Some(StarKeeping { book, write });
        self
    }

    pub fn take_stars(&self, player: &[Star]) -> Result<Stars, String> {
        let stars = self.stars.as_ref().ok_or("no stars are kept")?;
        let ledger = &self.history.as_ref().ok_or("no history is kept")?.ledger;
        let mut asked = lock(&self.asked);
        let served = self.latest().ok_or("no playlists yet")?;
        // An old snapshot can hold a playlist since removed from the configuration.
        let configured: BTreeSet<String> = self
            .playlists
            .iter()
            .map(|pid| make_id(IdKind::Playlist, &self.instance, pid))
            .collect();
        let tracks: BTreeSet<&str> = served
            .snapshot
            .playlists
            .iter()
            .filter(|list| configured.contains(&list.info.id))
            .flat_map(|list| &list.entry)
            .map(|song| song.id.as_str())
            .collect();
        let mac: BTreeMap<String, u32> = stars
            .book
            .read()
            .map_err(|error| format!("{error:?}"))?
            .into_iter()
            .map(|(pid, rating)| (make_id(IdKind::Track, &self.instance, &pid), rating))
            .filter(|(id, _)| tracks.contains(id.as_str()))
            .collect();
        let player: Vec<Star> = player
            .iter()
            .filter(|star| tracks.contains(star.track.as_str()))
            .cloned()
            .collect();
        let (mut given, mut waiting) = settle(&player, &mac);
        let mut written = 0;
        if stars.write && !waiting.is_empty() {
            let batch: Vec<Wish> = waiting.iter().take(STARS_AT_ONCE).cloned().collect();
            let sets: Vec<(String, u32, u32)> = batch
                .iter()
                .filter_map(|wish| {
                    let pid = parse_id(IdKind::Track, &self.instance, &wish.track)?;
                    Some((pid, wish.before, wish.rating))
                })
                .collect();
            ledger.log_stars(&batch, (self.clock)())?;
            let done: BTreeSet<String> = match stars.book.set(&sets) {
                Ok(pids) => pids
                    .iter()
                    .map(|pid| make_id(IdKind::Track, &self.instance, pid))
                    .collect(),
                Err(error) => {
                    eprintln!("cannot write the stars: {error:?}");
                    // It may have written some before it failed.
                    *asked = None;
                    BTreeSet::new()
                }
            };
            for wish in batch.into_iter().filter(|wish| done.contains(&wish.track)) {
                given.push(Given {
                    track: wish.track,
                    rating: wish.rating,
                });
                written += 1;
                *asked = None;
            }
            waiting.retain(|wish| !done.contains(&wish.track));
            given.sort_by(|a, b| a.track.cmp(&b.track));
        }
        ledger.keep_waiting(&waiting)?;
        Ok(Stars {
            given,
            written,
            waiting: waiting.len() as u32,
        })
    }

    pub fn refresh(&self) -> Result<Served, SourceError> {
        let mut asked = lock(&self.asked);
        if let (Some(at), Some(served)) = (*asked, self.latest()) {
            if (self.clock)() - at < FRESH_SECONDS {
                return Ok(served);
            }
        }
        *asked = None;
        self.write_history();
        let raw: Result<Vec<_>, _> = self
            .playlists
            .iter()
            .map(|pid| self.library.playlist(pid))
            .collect();
        let raw = match raw {
            Ok(raw) => raw,
            Err(error) => return self.old(format!("{error:?}")),
        };
        let now = (self.clock)();
        let snapshot =
            build(&raw, &self.roots, &self.instance, now).map_err(|error| match error {
                SnapshotError::Drive(error) => drive(error),
                SnapshotError::LooksBroken { held, of } => {
                    SourceError::LooksBroken(format!("{held} of {of} files are in doubt"))
                }
            })?;
        // The answer is good without the file; only a restart would miss it.
        if let Err(error) = store::save(&self.file, &snapshot) {
            eprintln!("cannot save {}: {error}", self.file.display());
        }
        *asked = Some(now);
        Ok(self.serve(Arc::new(snapshot), false))
    }

    pub fn latest(&self) -> Option<Served> {
        let mut served = lock(&self.served).clone()?;
        served.unapplied = self.unapplied();
        Some(served)
    }

    fn unapplied(&self) -> u32 {
        let Some(history) = &self.history else {
            return 0;
        };
        history.ledger.tally().map_or_else(
            |error| {
                eprintln!("cannot count the listens: {error}");
                0
            },
            |tally| tally.0,
        )
    }

    // A failure leaves the listens in the ledger for the next refresh.
    fn write_history(&self) {
        let Some(history) = &self.history else {
            return;
        };
        let Some(counts) = &history.counts else {
            return;
        };
        let ledger = &history.ledger;
        if let (Ok(open), Ok(pending)) = (ledger.steps(), ledger.pending()) {
            if open.is_empty() && pending.is_empty() {
                return;
            }
        }
        if let Err(error) = apply(ledger, counts.as_ref(), &self.instance) {
            eprintln!("cannot write the history: {error}");
        }
        (history.pause)();
    }

    // The last snapshot, for when Music does not answer.
    fn old(&self, why: String) -> Result<Served, SourceError> {
        self.roots.verify().map_err(drive)?;
        let snapshot = match self.latest() {
            Some(served) => served.snapshot,
            None => match store::load(&self.file, &self.instance) {
                Some(saved) if self.has_every_playlist(&saved) => Arc::new(saved),
                _ => return Err(SourceError::Library(why)),
            },
        };
        Ok(self.serve(snapshot, true))
    }

    fn has_every_playlist(&self, snapshot: &Snapshot) -> bool {
        self.playlists.iter().all(|pid| {
            let id = make_id(IdKind::Playlist, &self.instance, pid);
            snapshot.playlists.iter().any(|list| list.info.id == id)
        })
    }

    fn serve(&self, snapshot: Arc<Snapshot>, stale: bool) -> Served {
        let served = Served {
            snapshot,
            stale,
            unapplied: self.unapplied(),
        };
        *lock(&self.served) = Some(served.clone());
        served
    }
}
