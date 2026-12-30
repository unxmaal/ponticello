use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ponticello_bridge::library::{Library, LibraryError};
use ponticello_bridge::osa::MusicApp;
use ponticello_proto::dates::iso;
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_rules::eval::members;
use ponticello_rules::facts::TrackFacts;
use ponticello_rules::rule::{parse_lists, Rule, RuleError, SmartList};

const SHOWN: usize = 20;

pub enum Problem {
    Refused(String),
    Music(LibraryError),
}

pub struct Answer {
    pub report: String,
    pub same: bool,
}

pub struct Rules {
    lists: Vec<SmartList>,
    id: String,
}

// Read before Music is asked anything.
pub fn rules(text: &str, id: &str) -> Result<Rules, Problem> {
    let lists = parse_lists(text).map_err(refused)?;
    if !lists.iter().any(|list| list.id == id) {
        let there: String = lists
            .iter()
            .map(|list| format!("\n{}  {}", list.id, list.name))
            .collect();
        return Err(Problem::Refused(format!("no list {id}; there are:{there}")));
    }
    Ok(Rules {
        lists,
        id: id.to_owned(),
    })
}

fn refused(error: RuleError) -> Problem {
    Problem::Refused(match error {
        RuleError::Bad(why) => format!("the rules cannot be read: {why}"),
        RuleError::UnknownPlaylist(id) => format!("no playlist has the ID {id}"),
        RuleError::Circle(ids) => format!("lists name each other: {}", ids.join(", ")),
    })
}

// The playlists the chosen list leads to that the file does not hold.
fn plain(rules: &Rules) -> BTreeSet<&str> {
    let smart: HashMap<&str, &Rule> = rules
        .lists
        .iter()
        .map(|list| (list.id.as_str(), &list.rule))
        .collect();
    let mut plain = BTreeSet::new();
    let mut seen = HashSet::new();
    let mut open: Vec<&Rule> = smart.get(rules.id.as_str()).copied().into_iter().collect();
    while let Some(rule) = open.pop() {
        match rule {
            Rule::All(inner) | Rule::Any(inner) => open.extend(inner),
            Rule::InPlaylist { id, .. } => match smart.get(id.as_str()) {
                Some(next) if seen.insert(id.as_str()) => open.push(next),
                Some(_) => {}
                None => {
                    plain.insert(id.as_str());
                }
            },
            _ => {}
        }
    }
    plain
}

pub fn compare(
    rules: &Rules,
    music: &MusicApp,
    playlist: &str,
    instance: &str,
    now: i64,
) -> Result<Answer, Problem> {
    let id = |pid: &str| make_id(IdKind::Track, instance, pid);
    let there = music.playlist(playlist).map_err(Problem::Music)?;
    let mut fixed = BTreeMap::new();
    for pid in plain(rules) {
        let found = music.playlist(pid).map_err(|error| match error {
            LibraryError::PlaylistMissing(_) => refused(RuleError::UnknownPlaylist(pid.to_owned())),
            other => Problem::Music(other),
        })?;
        let tracks: BTreeSet<String> = found.tracks.iter().map(|track| id(&track.pid)).collect();
        fixed.insert(pid.to_owned(), tracks);
    }
    let facts = music.all_facts(&id).map_err(Problem::Music)?;
    let here = members(&rules.id, &rules.lists, &fixed, &facts, now).map_err(refused)?;

    let mut left_out = 0;
    let mut theirs = Vec::new();
    let mut seen = HashSet::new();
    for track in &there.tracks {
        if track.class != "fileTrack" {
            left_out += 1;
        } else if seen.insert(id(&track.pid)) {
            theirs.push(id(&track.pid));
        }
    }
    let ours: HashSet<&String> = here.iter().collect();
    let only_here: Vec<&String> = here.iter().filter(|id| !seen.contains(*id)).collect();
    let only_there: Vec<&String> = theirs.iter().filter(|id| !ours.contains(id)).collect();

    let mut report = String::new();
    if left_out > 0 {
        report.push_str(&format!("left out: {left_out} members that are no file\n"));
    }
    let same = only_here.is_empty() && only_there.is_empty();
    if same {
        report.push_str(&format!("same: {} tracks\n", here.len()));
    } else {
        let known: HashMap<&str, &TrackFacts> = facts
            .iter()
            .map(|track| (track.id.as_str(), track))
            .collect();
        for (side, ids) in [("here", only_here), ("there", only_there)] {
            report.push_str(&format!("only {side}: {}\n", ids.len()));
            for id in ids.iter().take(SHOWN) {
                report.push_str(&line(id, known.get(id.as_str()).copied()));
            }
        }
    }
    Ok(Answer { report, same })
}

fn line(id: &str, track: Option<&TrackFacts>) -> String {
    // A file added between the two reads has no facts.
    let Some(track) = track else {
        return format!("  {id} | not among the library's files\n");
    };
    let date = |at: Option<i64>| at.map_or_else(|| "never".to_owned(), iso);
    format!(
        "  {} | rating {} | plays {} | last play {} | skips {} | last skip {}\n",
        track.title,
        track.rating,
        track.plays,
        date(track.last_play),
        track.skips,
        date(track.last_skip),
    )
}
