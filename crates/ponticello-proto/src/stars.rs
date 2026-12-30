use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Star {
    pub track: String,
    pub rating: u32,
    pub mac: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    pub track: String,
    pub before: u32,
    pub rating: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Given {
    pub track: String,
    pub rating: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stars {
    pub given: Vec<Given>,
    pub written: u32,
    pub waiting: u32,
}

pub fn settle(player: &[Star], mac: &BTreeMap<String, u32>) -> (Vec<Given>, Vec<Wish>) {
    let mut first = BTreeMap::new();
    for star in player {
        first.entry(star.track.as_str()).or_insert(star);
    }
    let mut given = Vec::new();
    let mut wishes = Vec::new();
    for (track, &m) in mac {
        let give = match first.get(track.as_str()).filter(|star| star.rating <= 100) {
            None => m != 0,
            Some(star) if star.rating == m => star.mac != m,
            Some(star) if star.rating != star.mac && m == star.mac => {
                wishes.push(Wish {
                    track: track.clone(),
                    before: m,
                    rating: star.rating,
                });
                false
            }
            // Either only the Mac changed, or both did and the Mac wins.
            Some(_) => true,
        };
        if give {
            given.push(Given {
                track: track.clone(),
                rating: m,
            });
        }
    }
    (given, wishes)
}
