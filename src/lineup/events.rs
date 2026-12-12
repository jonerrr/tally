use jiff::Timestamp;
use regex::{RegexSet, RegexSetBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::UserError;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PoolSettings {
    pub slots: u32,
    pub exclusions: String,
}

impl PoolSettings {
    pub fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Self>> {
        row.get::<_, Option<u32>>(3)?
            .map(|slots| {
                Ok(Self {
                    slots,
                    exclusions: row.get(4)?,
                })
            })
            .transpose()
    }

    pub fn validate(&self) -> crate::Result<()> {
        if !(1..=256).contains(&self.slots) {
            return Err(
                UserError("Choose between 1 and 256 virtual channels per group".into()).into(),
            );
        }
        compile_exclusions(&self.exclusions)?;
        Ok(())
    }

    pub fn filter(&self) -> crate::Result<RegexSet> {
        compile_exclusions(&self.exclusions)
    }
}

pub fn compile_exclusions(exclusions: &str) -> crate::Result<RegexSet> {
    let patterns = exclusions.lines().map(str::trim).filter(|s| !s.is_empty());
    RegexSetBuilder::new(patterns)
        .case_insensitive(true)
        .build()
        .map_err(|e| {
            for (index, line) in exclusions.lines().enumerate() {
                if let Err(error) = RegexSetBuilder::new([line.trim()])
                    .case_insensitive(true)
                    .build()
                {
                    return UserError(format!("Exclusion line {}: {error}", index + 1)).into();
                }
            }
            UserError(format!("Invalid event title exclusions: {e}")).into()
        })
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Pool {
    pub id: String,
    pub start_number: u32,
    pub settings: PoolSettings,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub guide_id: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ScheduledSlot {
    pub source: String,
    pub start: i64,
    pub stop: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Listing {
    pub title: String,
    pub source: String,
    pub start: i64,
    pub stop: i64,
    pub number: Option<String>,
    pub source_conflict: bool,
}

pub fn now() -> i64 {
    Timestamp::now().as_second()
}

pub struct Candidate<T> {
    pub listing: Listing,
    pub priority: usize,
    pub payload: T,
}

pub fn schedule<T>(
    pool: &Pool,
    mut candidates: Vec<Candidate<T>>,
    previous: &HashMap<(&str, i64), usize>,
) -> Vec<Candidate<T>> {
    candidates.sort_by_key(|event| (event.listing.start, event.priority));
    let mut ends = vec![i64::MIN; pool.settings.slots as usize];
    let mut source_ends = vec![i64::MIN; pool.sources.len()];
    // Equal starts on one feed are adjacent. Bound deduplication memory to that batch.
    let mut batch = None;
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|event| {
        let listing = &event.listing;
        let key = (event.priority, listing.start);
        if batch != Some(key) {
            batch = Some(key);
            seen.clear();
        }
        seen.insert((listing.stop, listing.title.clone()))
    });

    let mut i = 0;
    while i < candidates.len() {
        let start = candidates[i].listing.start;
        let mut j = i + 1;
        while j < candidates.len() && candidates[j].listing.start == start {
            j += 1;
        }
        let free_count = ends.iter().filter(|&&end| end <= start).count();
        let mut winners = Vec::new();
        for (k, event) in candidates[i..j].iter_mut().enumerate() {
            if source_ends[event.priority] > start {
                event.listing.source_conflict = true;
            } else if winners.len() < free_count {
                source_ends[event.priority] = event.listing.stop;
                winners.push(i + k);
            }
        }
        for &k in &winners {
            let listing = &mut candidates[k].listing;
            if let Some(slot) = previous
                .get(&(listing.source.as_str(), start))
                .copied()
                .filter(|&slot| ends.get(slot).is_some_and(|&end| end <= start))
            {
                ends[slot] = listing.stop;
                listing.number = Some((pool.start_number + slot as u32).to_string());
            }
        }
        for &k in &winners {
            let listing = &mut candidates[k].listing;
            if listing.number.is_none()
                && let Some(slot) = ends.iter().position(|&end| end <= start)
            {
                ends[slot] = listing.stop;
                listing.number = Some((pool.start_number + slot as u32).to_string());
            }
        }
        i = j;
    }
    candidates
}
