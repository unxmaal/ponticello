use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Finished,
    Next,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listen {
    pub id: String,
    pub track: String,
    pub started: i64,
    pub ended: i64,
    pub duration_ms: u64,
    pub left_at_ms: u64,
    pub end: End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub stored: Vec<String>,
    pub refused: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Play,
    Skip,
    Nothing,
}

// The outcome table in RUNBOOK 2.5; saturating_sub keeps a position past the end from wrapping.
pub fn outcome(listen: &Listen) -> Outcome {
    if listen.end == End::Finished {
        return Outcome::Play;
    }
    if listen.left_at_ms < 2_000 {
        return Outcome::Nothing;
    }
    let left = listen.duration_ms.saturating_sub(listen.left_at_ms);
    if left <= 10_000 {
        return Outcome::Play;
    }
    if listen.end == End::Next && listen.left_at_ms < 20_000 {
        return Outcome::Skip;
    }
    Outcome::Nothing
}
