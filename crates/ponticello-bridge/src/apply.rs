use crate::changes::{changes, step, verdict, Facts, Step, Verdict};
use crate::counts::Counts;
use crate::ledger::{Ledger, Mark};
use crate::library::LibraryError;
use std::collections::{BTreeMap, BTreeSet};

const MOST: usize = 50;

struct Written {
    n: i64,
    step: Step,
    timed_out: bool,
}

pub fn apply(ledger: &Ledger, counts: &dyn Counts, instance: &str) -> Result<(), String> {
    let open = ledger.steps()?;
    let (found, nothing) = changes(&ledger.pending()?, instance);
    let asked: BTreeSet<String> = open
        .iter()
        .map(|(_, step)| step.pid.clone())
        .chain(found.into_iter().map(|change| change.pid))
        .collect();
    let facts = read(counts, &asked)?;
    ledger.mark(&nothing, Mark::Nothing)?;

    let mut written = Vec::new();
    let mut failure = None;
    for (n, step) in open {
        let Some(now) = facts.get(&step.pid) else {
            ledger.finish(n, Mark::Gone)?;
            continue;
        };
        match verdict(&step, now) {
            Verdict::Done => ledger.finish(n, Mark::Done)?,
            Verdict::NotDone => ledger.abandon(n)?,
            Verdict::Doubt => ledger.finish(n, Mark::Doubt)?,
            Verdict::HalfDone if may_write(&written) => {
                written.push(write(counts, n, step, &mut failure));
            }
            Verdict::HalfDone => {}
        }
    }

    let held = ledger.steps()?;
    // Read again, as abandoned listens are pending now.
    for change in changes(&ledger.pending()?, instance).0 {
        // A listen that came in since the facts were read is not known to be gone.
        if !asked.contains(&change.pid) {
            continue;
        }
        let Some(now) = facts.get(&change.pid) else {
            ledger.mark(&change.listens, Mark::Gone)?;
            continue;
        };
        let busy = held
            .iter()
            .any(|(_, open)| open.pid == change.pid && open.kind == change.kind);
        if busy || !may_write(&written) {
            continue;
        }
        let step = step(&change, now);
        let n = ledger.begin(&step)?;
        written.push(write(counts, n, step, &mut failure));
    }

    let pids = written.iter().map(|w| w.step.pid.clone()).collect();
    let after = read(counts, &pids)?;
    for Written { n, step, timed_out } in written {
        let Some(now) = after.get(&step.pid) else {
            continue;
        };
        match verdict(&step, now) {
            Verdict::Done => ledger.finish(n, Mark::Done)?,
            // Music may still carry out a write that timed out, so that step is judged later.
            Verdict::NotDone if !timed_out => ledger.abandon(n)?,
            Verdict::Doubt => ledger.finish(n, Mark::Doubt)?,
            Verdict::NotDone | Verdict::HalfDone => {}
        }
    }
    failure.map_or(Ok(()), |error| Err(format!("{error:?}")))
}

// A Music.app that hangs would cost one timeout for each further write.
fn may_write(written: &[Written]) -> bool {
    written.len() < MOST && !written.iter().any(|w| w.timed_out)
}

// A library that lost many tracks at once is in doubt, and nothing is marked.
fn read(counts: &dyn Counts, pids: &BTreeSet<String>) -> Result<BTreeMap<String, Facts>, String> {
    if pids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: Vec<String> = pids.iter().cloned().collect();
    let facts = counts.facts(&asked).map_err(|e| format!("{e:?}"))?;
    let absent = asked.iter().filter(|pid| !facts.contains_key(*pid)).count();
    let many = absent >= 5 && absent * 10 > asked.len();
    let all = asked.len() >= 2 && absent == asked.len();
    if many || all {
        return Err(format!(
            "Music does not know {absent} of {} tracks",
            asked.len()
        ));
    }
    Ok(facts)
}

fn write(counts: &dyn Counts, n: i64, step: Step, failure: &mut Option<LibraryError>) -> Written {
    let answer = counts.set(
        &step.pid,
        step.kind.clone(),
        step.count_after,
        step.date_after,
    );
    let timed_out = answer == Err(LibraryError::Timeout);
    if let Err(error) = answer {
        failure.get_or_insert(error);
    }
    Written { n, step, timed_out }
}
