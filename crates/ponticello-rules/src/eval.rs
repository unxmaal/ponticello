use crate::facts::TrackFacts;
use crate::limit::cut;
use crate::matches::{in_the_last, number, text};
use crate::rule::{DateField, FlagField, NumberField, Rule, RuleError, SmartList, TextField};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type Fixed = BTreeMap<String, BTreeSet<String>>;
type Done<'a> = HashMap<&'a str, HashSet<&'a str>>;

enum Step<'a> {
    Enter(&'a str),
    Leave(&'a SmartList),
}

pub fn members(
    id: &str,
    lists: &[SmartList],
    fixed: &Fixed,
    tracks: &[TrackFacts],
    now: i64,
) -> Result<Vec<String>, RuleError> {
    let smart: HashMap<&str, &SmartList> = lists.iter().map(|l| (l.id.as_str(), l)).collect();
    let mut done = Done::new();
    let mut open: Vec<&str> = Vec::new();
    // our own stack: a long chain or a circle must not recurse
    let mut steps = vec![Step::Enter(id)];
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(id) => {
                if done.contains_key(id) {
                    continue;
                }
                if let Some(from) = open.iter().position(|o| *o == id) {
                    let circle = open[from..].iter().map(|o| o.to_string()).collect();
                    return Err(RuleError::Circle(circle));
                }
                if let Some(list) = smart.get(id) {
                    open.push(id);
                    steps.push(Step::Leave(list));
                    references(&list.rule, &mut steps);
                } else if !fixed.contains_key(id) {
                    return Err(RuleError::UnknownPlaylist(id.to_string()));
                }
            }
            Step::Leave(list) => {
                open.pop();
                let mut chosen: Vec<&TrackFacts> = tracks
                    .iter()
                    .filter(|t| !list.only_checked || t.checked)
                    .filter(|t| holds(&list.rule, t, &done, fixed, now))
                    .collect();
                if let Some(limit) = &list.limit {
                    chosen = cut(chosen, limit);
                }
                if steps.is_empty() {
                    return Ok(chosen.iter().map(|t| t.id.clone()).collect());
                }
                let set = chosen.iter().map(|t| t.id.as_str()).collect();
                done.insert(list.id.as_str(), set);
            }
        }
    }
    // only a plain playlist gets here
    let plain = tracks
        .iter()
        .filter(|t| fixed.get(id).is_some_and(|set| set.contains(&t.id)));
    Ok(plain.map(|t| t.id.clone()).collect())
}

fn references<'a>(rule: &'a Rule, steps: &mut Vec<Step<'a>>) {
    match rule {
        Rule::All(rules) | Rule::Any(rules) => rules.iter().for_each(|r| references(r, steps)),
        Rule::InPlaylist { id, .. } => steps.push(Step::Enter(id)),
        _ => {}
    }
}

fn holds(rule: &Rule, t: &TrackFacts, done: &Done, fixed: &Fixed, now: i64) -> bool {
    match rule {
        Rule::All(rules) => rules.iter().all(|r| holds(r, t, done, fixed, now)),
        Rule::Any(rules) => rules.iter().any(|r| holds(r, t, done, fixed, now)),
        Rule::Text { field, op, value } => {
            let have = match field {
                TextField::Title => &t.title,
                TextField::Artist => &t.artist,
                TextField::Album => &t.album,
                TextField::AlbumArtist => &t.album_artist,
                TextField::Genre => &t.genre,
                TextField::Kind => &t.kind,
            };
            text(op, have, value)
        }
        Rule::Number { field, op, value } => {
            let have = match field {
                NumberField::Year => t.year.into(),
                NumberField::Seconds => t.seconds.into(),
                NumberField::Size => t.size,
                NumberField::Rating => t.rating.into(),
                NumberField::Plays => t.plays.into(),
                NumberField::Skips => t.skips.into(),
            };
            number(op, have, *value)
        }
        Rule::InTheLast {
            field,
            count,
            unit,
            not,
        } => {
            let at = match field {
                DateField::LastPlayed => t.last_play,
                DateField::LastSkipped => t.last_skip,
                DateField::Added => t.added,
            };
            in_the_last(at, *count, unit, now) != *not
        }
        Rule::Flag { field, value } => {
            let have = match field {
                FlagField::Favorite => t.favorite,
                FlagField::Checked => t.checked,
            };
            have == *value
        }
        Rule::InPlaylist { id, not } => {
            let inside = match done.get(id.as_str()) {
                Some(set) => set.contains(t.id.as_str()),
                None => fixed.get(id).is_some_and(|set| set.contains(&t.id)),
            };
            inside != *not
        }
    }
}
