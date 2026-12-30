use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextOp {
    Is,
    IsNot,
    Contains,
    DoesNotContain,
    StartsWith,
    EndsWith,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NumberField {
    Year,
    Seconds,
    Size,
    Rating,
    Plays,
    Skips,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NumberOp {
    Is,
    IsNot,
    Greater,
    Less,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DateField {
    LastPlayed,
    LastSkipped,
    Added,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Days,
    Weeks,
    Months,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlagField {
    Favorite,
    Checked,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Rule {
    All(Vec<Rule>),
    Any(Vec<Rule>),
    Text {
        field: TextField,
        op: TextOp,
        value: String,
    },
    Number {
        field: NumberField,
        op: NumberOp,
        value: u64,
    },
    InTheLast {
        field: DateField,
        count: u32,
        unit: Unit,
        not: bool,
    },
    Flag {
        field: FlagField,
        value: bool,
    },
    InPlaylist {
        id: String,
        not: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitUnit {
    Songs,
    Minutes,
    Megabytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pick {
    HighestRating,
    LowestRating,
    MostPlayed,
    LeastPlayed,
    LastPlayedNewest,
    LastPlayedOldest,
    AddedNewest,
    AddedOldest,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limit {
    pub amount: u64,
    pub unit: LimitUnit,
    pub pick: Pick,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SmartList {
    pub id: String,
    pub name: String,
    pub rule: Rule,
    #[serde(default)]
    pub only_checked: bool,
    #[serde(default)]
    pub limit: Option<Limit>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuleError {
    Bad(String),
    UnknownPlaylist(String),
    Circle(Vec<String>),
}

pub fn parse_lists(json: &str) -> Result<Vec<SmartList>, RuleError> {
    let lists: Vec<SmartList> =
        serde_json::from_str(json).map_err(|e| RuleError::Bad(e.to_string()))?;
    let mut seen = BTreeSet::new();
    for list in &lists {
        if !seen.insert(list.id.as_str()) {
            return Err(RuleError::Bad(format!("list {} is given twice", list.id)));
        }
        check(&list.rule)?;
        if list.limit.as_ref().is_some_and(|l| l.amount == 0) {
            return Err(RuleError::Bad(format!(
                "list {} has a limit of zero",
                list.id
            )));
        }
    }
    Ok(lists)
}

fn check(rule: &Rule) -> Result<(), RuleError> {
    match rule {
        Rule::All(v) | Rule::Any(v) => {
            if v.is_empty() {
                return Err(RuleError::Bad(
                    "a group needs at least one rule".to_string(),
                ));
            }
            v.iter().try_for_each(check)
        }
        Rule::InTheLast { count: 0, .. } => Err(RuleError::Bad(
            "a span of time must be more than zero".to_string(),
        )),
        _ => Ok(()),
    }
}
