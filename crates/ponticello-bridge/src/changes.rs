use ponticello_proto::ids::{parse_id, IdKind};
use ponticello_proto::listen::{outcome, Listen, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub plays: u32,
    pub last_play: Option<i64>,
    pub skips: u32,
    pub last_skip: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub pid: String,
    pub kind: Outcome,
    pub add: u32,
    pub at: i64,
    pub listens: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub pid: String,
    pub kind: Outcome,
    pub listens: Vec<String>,
    pub count_before: u32,
    pub date_before: Option<i64>,
    pub count_after: u32,
    pub date_after: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    NotDone,
    HalfDone,
    Done,
    Doubt,
}

pub fn changes(listens: &[Listen], instance: &str) -> (Vec<Change>, Vec<String>) {
    let mut found: Vec<Change> = Vec::new();
    let mut nothing = Vec::new();
    for listen in listens {
        let kind = outcome(listen);
        if kind == Outcome::Nothing {
            nothing.push(listen.id.clone());
            continue;
        }
        // The ledger refuses a track of another instance, so none is lost here.
        let Some(pid) = parse_id(IdKind::Track, instance, &listen.track) else {
            continue;
        };
        match found.iter_mut().find(|c| c.pid == pid && c.kind == kind) {
            Some(change) => {
                change.add = change.add.saturating_add(1);
                change.at = change.at.max(listen.ended);
                change.listens.push(listen.id.clone());
            }
            None => found.push(Change {
                pid,
                kind,
                add: 1,
                at: listen.ended,
                listens: vec![listen.id.clone()],
            }),
        }
    }
    (found, nothing)
}

fn count_and_date(facts: &Facts, kind: &Outcome) -> (u32, Option<i64>) {
    match kind {
        Outcome::Skip => (facts.skips, facts.last_skip),
        Outcome::Play | Outcome::Nothing => (facts.plays, facts.last_play),
    }
}

pub fn step(change: &Change, now: &Facts) -> Step {
    let (count, date) = count_and_date(now, &change.kind);
    Step {
        pid: change.pid.clone(),
        kind: change.kind.clone(),
        listens: change.listens.clone(),
        count_before: count,
        date_before: date,
        count_after: count.saturating_add(change.add),
        date_after: date.map_or(change.at, |date| date.max(change.at)),
    }
}

pub fn verdict(step: &Step, now: &Facts) -> Verdict {
    let (count, date) = count_and_date(now, &step.kind);
    let after = Some(step.date_after);
    if count == step.count_after && date == after {
        Verdict::Done
    } else if count == step.count_before && date == step.date_before {
        Verdict::NotDone
    } else if count == step.count_after && date == step.date_before {
        Verdict::HalfDone
    } else {
        Verdict::Doubt
    }
}
