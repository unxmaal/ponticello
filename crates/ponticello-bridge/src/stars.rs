use crate::library::LibraryError;
use crate::osa::MusicApp;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const SCRIPT: &str = include_str!("stars.js");

#[derive(Deserialize)]
struct Columns {
    pid: Vec<String>,
    rating: Vec<u32>,
}

pub trait StarBook: Send + Sync {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError>;
    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError>;
}

impl StarBook for MusicApp {
    fn read(&self) -> Result<BTreeMap<String, u32>, LibraryError> {
        let columns: Columns = parse(&self.ask(SCRIPT, &["read"], "")?)?;
        if columns.pid.len() != columns.rating.len() {
            return Err(failed("columns of two lengths"));
        }
        if columns.rating.iter().any(|&rating| rating > 100) {
            return Err(failed("a rating over 100"));
        }
        Ok(columns.pid.into_iter().zip(columns.rating).collect())
    }

    fn set(&self, wishes: &[(String, u32, u32)]) -> Result<Vec<String>, LibraryError> {
        if wishes.is_empty() {
            return Ok(Vec::new());
        }
        if wishes.len() > 200 {
            return Err(failed("more than 200 stars to set"));
        }
        // The command word is ours and comes first, so no pid can change it.
        let mut args = vec!["set".to_string()];
        for (pid, before, rating) in wishes {
            args.extend([pid.clone(), before.to_string(), rating.to_string()]);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut done: Vec<String> = parse(&self.ask(SCRIPT, &args, "")?)?;
        let asked: BTreeSet<&str> = wishes.iter().map(|(pid, ..)| pid.as_str()).collect();
        done.retain(|pid| asked.contains(pid.as_str()));
        Ok(done)
    }
}

fn parse<'a, T: Deserialize<'a>>(json: &'a str) -> Result<T, LibraryError> {
    serde_json::from_str(json).map_err(|e| LibraryError::Failed(e.to_string()))
}

fn failed(why: &str) -> LibraryError {
    LibraryError::Failed(why.to_string())
}
