use crate::changes::Facts;
use crate::library::LibraryError;
use crate::osa::MusicApp;
use ponticello_proto::listen::Outcome;
use serde::Deserialize;
use std::collections::BTreeMap;

const SCRIPT: &str = include_str!("history.js");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wire {
    plays: u32,
    last_play: Option<i64>,
    skips: u32,
    last_skip: Option<i64>,
}

pub trait Counts: Send + Sync {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError>;
    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError>;
}

impl Counts for MusicApp {
    fn facts(&self, pids: &[String]) -> Result<BTreeMap<String, Facts>, LibraryError> {
        let mut found = BTreeMap::new();
        for chunk in pids.chunks(200) {
            // The command word is ours and comes first, so no pid can make this a set.
            let args: Vec<&str> = std::iter::once("facts")
                .chain(chunk.iter().map(String::as_str))
                .collect();
            let json = self.ask(SCRIPT, &args, "")?;
            let wire: BTreeMap<String, Wire> =
                serde_json::from_str(&json).map_err(|e| LibraryError::Failed(e.to_string()))?;
            found.extend(wire.into_iter().map(|(pid, w)| {
                let facts = Facts {
                    plays: w.plays,
                    last_play: w.last_play,
                    skips: w.skips,
                    last_skip: w.last_skip,
                };
                (pid, facts)
            }));
        }
        Ok(found)
    }

    fn set(&self, pid: &str, kind: Outcome, count: u32, at: i64) -> Result<(), LibraryError> {
        let kind = match kind {
            Outcome::Play => "play",
            Outcome::Skip => "skip",
            Outcome::Nothing => return Err(LibraryError::Failed("nothing to set".to_string())),
        };
        let (count, at) = (count.to_string(), at.to_string());
        self.ask(SCRIPT, &["set", pid, kind, &count, &at], pid)?;
        Ok(())
    }
}
