use jiff::Timestamp;
use regex::{RegexSet, RegexSetBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::UserError;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PoolSettings {
    pub slots: u32,
    pub filter_mode: FilterMode,
    pub rules: String,
    pub deduplicate: bool,
}

impl PoolSettings {
    pub fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Self>> {
        row.get::<_, Option<u32>>(3)?
            .map(|slots| {
                Ok(Self {
                    slots,
                    filter_mode: match row.get::<_, String>(4)?.as_str() {
                        "include" => FilterMode::Include,
                        "exclude" => FilterMode::Exclude,
                        _ => return Err(rusqlite::Error::InvalidQuery),
                    },
                    rules: row.get(5)?,
                    deduplicate: row.get(6)?,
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
        compile_rules(&self.rules)?;
        Ok(())
    }

    pub fn filter(&self) -> crate::Result<RegexSet> {
        compile_rules(&self.rules)
    }
}

pub fn compile_rules(rules: &str) -> crate::Result<RegexSet> {
    let patterns = rules.lines().map(str::trim).filter(|s| !s.is_empty());
    RegexSetBuilder::new(patterns)
        .case_insensitive(true)
        .build()
        .map_err(|e| {
            for (index, line) in rules.lines().enumerate() {
                if let Err(error) = RegexSetBuilder::new([line.trim()])
                    .case_insensitive(true)
                    .build()
                {
                    return UserError(format!("Title filter line {}: {error}", index + 1)).into();
                }
            }
            UserError(format!("Invalid event title rules: {e}")).into()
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
    let mut keep = vec![true; candidates.len()];
    let mut seen = HashMap::new();
    let mut i = 0;
    while i < candidates.len() {
        let start = candidates[i].listing.start;
        let mut j = i + 1;
        while j < candidates.len() && candidates[j].listing.start == start {
            j += 1;
        }
        let free_count = ends.iter().filter(|&&end| end <= start).count();
        let mut winners = Vec::new();
        seen.clear();
        for k in i..j {
            let event = &candidates[k];
            let busy = source_ends[event.priority] > start;
            let source = (!pool.settings.deduplicate).then_some(event.priority);
            let key = (source, event.listing.stop, event.listing.title.clone());
            // Keep one skipped copy unless another feed can carry this event.
            let first = seen.entry(key).or_insert(k);
            if *first != k {
                if busy || !candidates[*first].listing.source_conflict {
                    keep[k] = false;
                    continue;
                }
                keep[*first] = false;
                *first = k;
            }
            if busy {
                candidates[k].listing.source_conflict = true;
            } else if winners.len() < free_count {
                source_ends[event.priority] = event.listing.stop;
                winners.push(k);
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
    let mut keep = keep.into_iter();
    candidates.retain(|_| keep.next().unwrap());
    candidates
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FilterMode {
    Include,
    Exclude,
}

impl FilterMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Include => "include",
            Self::Exclude => "exclude",
        }
    }

    pub fn allows(self, rules: &RegexSet, title: &str) -> bool {
        rules.is_empty() || rules.is_match(title) == (self == Self::Include)
    }
}
