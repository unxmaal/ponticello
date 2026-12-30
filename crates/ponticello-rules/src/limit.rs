use std::cmp::Reverse;

use crate::facts::TrackFacts;
use crate::rule::{Limit, LimitUnit, Pick};

pub fn cut<'a>(mut tracks: Vec<&'a TrackFacts>, limit: &Limit) -> Vec<&'a TrackFacts> {
    tracks.sort_by(|a, b| {
        match limit.pick {
            Pick::HighestRating => b.rating.cmp(&a.rating),
            Pick::LowestRating => a.rating.cmp(&b.rating),
            Pick::MostPlayed => b.plays.cmp(&a.plays),
            Pick::LeastPlayed => a.plays.cmp(&b.plays),
            // None sorts below every date
            Pick::LastPlayedNewest => Reverse(a.last_play).cmp(&Reverse(b.last_play)),
            Pick::LastPlayedOldest => a.last_play.cmp(&b.last_play),
            Pick::AddedNewest => Reverse(a.added).cmp(&Reverse(b.added)),
            Pick::AddedOldest => a.added.cmp(&b.added),
        }
        .then_with(|| a.id.cmp(&b.id))
    });
    // u128 holds any sum of u64 sizes and any amount times its unit
    let (each, unit): (fn(&TrackFacts) -> u128, u128) = match limit.unit {
        LimitUnit::Songs => (|_| 1, 1),
        LimitUnit::Minutes => (|t| t.seconds.into(), 60),
        LimitUnit::Megabytes => (|t| t.size.into(), 1_000_000),
    };
    let room = u128::from(limit.amount) * unit;
    let mut used = 0;
    let fit = tracks
        .iter()
        .take_while(|t| {
            used += each(t);
            used <= room
        })
        .count();
    tracks.truncate(fit);
    tracks
}
