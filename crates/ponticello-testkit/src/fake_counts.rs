use ponticello_bridge::changes::Facts;
use ponticello_bridge::counts::Counts;
use ponticello_bridge::library::LibraryError;
use ponticello_proto::listen::Outcome;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Fault {
    Fail,
    LoseAnswer,
    Half,
}

#[derive(Default)]
struct State {
    facts: BTreeMap<String, Facts>,
    log: Vec<(String, Outcome, u32, i64)>,
    faults: BTreeMap<String, Fault>,
    facts_calls: usize,
    fail_facts: bool,
}

#[derive(Clone)]
pub struct FakeCounts {
    state: Arc<Mutex<State>>,
}

impl FakeCounts {
    pub fn new(facts: BTreeMap<String, Facts>) -> FakeCounts {
        FakeCounts {
            state: Arc::new(Mutex::new(State {
                facts,
                ..State::default()
            })),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    pub fn facts_of(&self, pid: &str) -> Option<Facts> {
        self.with(|s| s.facts.get(pid).cloned())
    }

    pub fn remove(&self, pid: &str) {
        self.with(|s| s.facts.remove(pid));
    }

    // Every call of set, failed ones too.
    pub fn log(&self) -> Vec<(String, Outcome, u32, i64)> {
        self.with(|s| s.log.clone())
    }

    pub fn facts_calls(&self) -> usize {
        self.with(|s| s.facts_calls)
    }

    // Each fault happens once.
    pub fn fail_set(&self, pid: &str) {
        self.with(|s| s.faults.insert(pid.to_string(), Fault::Fail));
    }

    pub fn lose_answer(&self, pid: &str) {
        self.with(|s| s.faults.insert(pid.to_string(), Fault::LoseAnswer));
    }

    pub fn half_set(&self, pid: &str) {
        self.with(|s| s.faults.insert(pid.to_string(), Fault::Half));
    }

    pub fn fail_facts(&self) {
        self.with(|s| s.fail_facts = true);
    }
}

impl Counts for FakeCounts {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError> {
        self.with(|s| {
            s.facts_calls += 1;
            if std::mem::take(&mut s.fail_facts) {
                return Err(LibraryError::Failed("facts".to_string()));
            }
            Ok(pids
                .iter()
                .filter_map(|pid| Some((pid.clone(), s.facts.get(pid)?.clone())))
                .collect())
        })
    }

    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError> {
        self.with(|s| {
            s.log.push((pid.to_string(), kind.clone(), count, at));
            let fault = s.faults.remove(pid);
            if matches!(fault, Some(Fault::Fail)) {
                return Err(LibraryError::Failed("set".to_string()));
            }
            let facts = s
                .facts
                .get_mut(pid)
                .ok_or_else(|| LibraryError::Failed("no such track".to_string()))?;
            let (old_count, old_date) = match kind {
                Outcome::Play => (&mut facts.plays, &mut facts.last_play),
                Outcome::Skip => (&mut facts.skips, &mut facts.last_skip),
                Outcome::Nothing => return Err(LibraryError::Failed("nothing".to_string())),
            };
            *old_count = count;
            if matches!(fault, Some(Fault::Half)) {
                return Err(LibraryError::Failed("half".to_string()));
            }
            *old_date = Some(at);
            match fault {
                Some(Fault::LoseAnswer) => Err(LibraryError::Timeout),
                _ => Ok(()),
            }
        })
    }
}
