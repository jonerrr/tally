use super::events::PoolSettings;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::UserError;
use crate::catalog::{AUTO_GUIDE, GUIDE_NAMES};

pub const PLEX_CATEGORIES: &[&str] = &["News", "Sports", "Movie", "Series", "Kids"];

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub groups: Vec<SelectedGroup>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedGroup {
    pub id: String,
    pub name: String,
    pub start_number: u32,
    pub pool: Option<PoolSettings>,
    #[serde(default)]
    pub entries: Vec<SelectedEntry>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedEntry {
    pub id: String,
    pub name: Option<String>,
    pub guide_id: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UnpublishedGroup {
    pub id: String,
    pub name: String,
    pub start_number: u32,
    pub pool: Option<PoolSettings>,
    pub entries: Vec<UnpublishedEntry>,
}

#[derive(Debug, Serialize)]
pub struct UnpublishedEntry {
    pub(super) id: String,
    pub(super) number: String,
    pub(super) name: String,
    pub(super) category: Option<String>,
    pub(super) available: bool,
    pub(super) has_logo: bool,
    pub(super) guide_id: Option<String>,
    guide_name: Option<String>,
    name_override: Option<String>,
    guide_override: Option<String>,
    provider_name: String,
    guide_status: GuideStatus,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum GuideStatus {
    Matched,
    MissingGuideEntry,
    NoGuideId,
    AmbiguousName,
}

pub fn save(data_dir: &Path, selection: Selection) -> crate::Result<Vec<UnpublishedGroup>> {
    let mut connection = crate::catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let groups = replace(&transaction, selection)?;
    transaction.commit()?;
    Ok(groups)
}

const SELECT_GROUPS: &str = "SELECT id, name, start_number, pool_slots, filter_mode, rules, deduplicate FROM unpublished_groups ORDER BY start_number";

pub(crate) fn current_selection(connection: &Connection) -> crate::Result<Selection> {
    let mut group_query = connection.prepare(SELECT_GROUPS)?;
    let mut groups = group_query
        .query_map([], |row| {
            Ok(SelectedGroup {
                id: row.get(0)?,
                name: row.get(1)?,
                start_number: row.get(2)?,
                pool: PoolSettings::from_row(row)?,
                entries: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let group_index = groups
        .iter()
        .enumerate()
        .map(|(index, group)| (group.id.clone(), index))
        .collect::<HashMap<_, _>>();

    let mut entry_query = connection.prepare(
        "SELECT group_id, channel_id, name_override, guide_override, category
         FROM unpublished_entries ORDER BY group_id, position",
    )?;
    let mut rows = entry_query.query([])?;
    while let Some(row) = rows.next()? {
        let group_id: String = row.get(0)?;
        let entry = SelectedEntry {
            id: row.get(1)?,
            name: row.get(2)?,
            guide_id: row.get(3)?,
            category: row.get(4)?,
        };
        if let Some(&index) = group_index.get(&group_id) {
            groups[index].entries.push(entry);
        }
    }

    Ok(Selection { groups })
}

pub(super) fn replace(
    connection: &Connection,
    selection: Selection,
) -> crate::Result<Vec<UnpublishedGroup>> {
    validate(&selection)?;
    let has_entries = selection
        .groups
        .iter()
        .any(|group| !group.entries.is_empty());
    if has_entries && !crate::catalog::catalog_ready(connection)? {
        return Err(UserError("The channel catalog is still unavailable".into()).into());
    }

    connection.execute("DELETE FROM unpublished_groups", [])?;
    {
        let mut insert_group = connection.prepare(
            "INSERT INTO unpublished_groups (id, name, start_number, pool_slots, filter_mode, rules, deduplicate)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        let mut insert_entry = connection.prepare(
            "INSERT INTO unpublished_entries (
                channel_id, group_id, position, name_override,
                original_name, guide_override, category
             )
             SELECT id, ?1, ?2, ?3, name, ?4, ?5
             FROM source_channels WHERE id = ?6",
        )?;
        for group in &selection.groups {
            let trimmed_name = group.name.trim();
            insert_group.execute(params![
                group.id,
                trimmed_name,
                group.start_number,
                group.pool.as_ref().map(|p| p.slots),
                group.pool.as_ref().map(|p| p.filter_mode.as_str()),
                group.pool.as_ref().map(|p| &p.rules),
                group.pool.as_ref().map(|p| p.deduplicate)
            ])?;
            for (entry_index, entry) in group.entries.iter().enumerate() {
                let inserted = insert_entry.execute(params![
                    group.id,
                    i64::try_from(entry_index)?,
                    entry.name.as_deref().map(str::trim),
                    entry.guide_id,
                    entry.category,
                    entry.id,
                ])?;
                if inserted == 0 {
                    let label = entry_label(group, entry_index)?;
                    return Err(UserError(format!(
                        "Channel {label} in group {trimmed_name:?} does not belong to the imported catalog"
                    ))
                    .into());
                }
            }
        }
    }
    load(connection)
}

#[cfg(test)]
fn show(data_dir: &Path) -> crate::Result<Vec<UnpublishedGroup>> {
    let mut connection = crate::catalog::open_read_only(data_dir)?;
    let transaction = connection.transaction()?;
    let groups = load(&transaction)?;
    transaction.commit()?;
    Ok(groups)
}

pub(crate) fn load(connection: &Connection) -> crate::Result<Vec<UnpublishedGroup>> {
    let mut group_query = connection.prepare(SELECT_GROUPS)?;
    let mut groups = group_query
        .query_map([], |row| {
            Ok(UnpublishedGroup {
                id: row.get(0)?,
                name: row.get(1)?,
                start_number: row.get(2)?,
                pool: PoolSettings::from_row(row)?,
                entries: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let group_index = groups
        .iter()
        .enumerate()
        .map(|(index, group)| (group.id.clone(), index))
        .collect::<HashMap<_, _>>();

    let mut entry_query = connection.prepare(&format!(
        "WITH {GUIDE_NAMES}, selected AS (
            SELECT selection.group_id, selection.position, selection.channel_id,
                COALESCE(selection.name_override, channel.name, selection.original_name) AS display_name,
                channel.id IS NOT NULL AS available,
                CASE WHEN selection.guide_override IS NULL THEN {AUTO_GUIDE}
                     ELSE NULLIF(selection.guide_override, '') END AS guide_id,
                selection.category, channel.logo IS NOT NULL AS has_logo,
                selection.name_override, selection.guide_override,
                COALESCE(channel.name, selection.original_name) AS provider_name,
                selection.guide_override IS NULL AND exact.guide_id IS NULL
                    AND coalesce(named.matches, 0)>1 AS ambiguous
            FROM unpublished_entries AS selection
            LEFT JOIN source_channels AS channel ON channel.id = selection.channel_id
            LEFT JOIN guide_channels AS exact ON exact.guide_id=channel.tvg_id
            LEFT JOIN guide_names AS named ON named.name_key=channel.name_key
        )
        SELECT selected.group_id, selected.channel_id, selected.display_name, selected.available,
               selected.guide_id, guide.name, guide.guide_id IS NOT NULL, selected.category,
               selected.has_logo, selected.name_override, selected.guide_override,
               selected.provider_name, selected.ambiguous
        FROM selected
        LEFT JOIN guide_channels AS guide ON guide.guide_id = selected.guide_id
        ORDER BY selected.group_id, selected.position"
    ))?;

    let mut rows = entry_query.query([])?;
    while let Some(row) = rows.next()? {
        let group_id: String = row.get(0)?;
        let Some(&index) = group_index.get(&group_id) else {
            continue;
        };
        let group = &mut groups[index];
        let guide_id: Option<String> = row.get(4)?;
        let matched: bool = row.get(6)?;
        let ambiguous: bool = row.get(12)?;
        let guide_status = match (guide_id.is_some(), matched) {
            (_, true) => GuideStatus::Matched,
            (_, false) if ambiguous => GuideStatus::AmbiguousName,
            (true, false) => GuideStatus::MissingGuideEntry,
            (false, false) => GuideStatus::NoGuideId,
        };
        let offset = u32::try_from(group.entries.len())?;
        let number = if group.pool.is_some() {
            format!("#{}", offset + 1)
        } else {
            group
                .start_number
                .checked_add(offset)
                .ok_or_else(|| {
                    UserError(format!("Group {:?} channel number overflow", group.name))
                })?
                .to_string()
        };

        group.entries.push(UnpublishedEntry {
            id: row.get(1)?,
            number,
            name: row.get(2)?,
            category: row.get(7)?,
            available: row.get(3)?,
            has_logo: row.get(8)?,
            guide_id,
            guide_name: row.get(5)?,
            name_override: row.get(9)?,
            guide_override: row.get(10)?,
            provider_name: row.get(11)?,
            guide_status,
        });
    }

    Ok(groups)
}

fn entry_label(group: &SelectedGroup, index: usize) -> crate::Result<String> {
    if group.pool.is_some() {
        return Ok(format!("#{}", index + 1));
    }
    let number = group
        .start_number
        .checked_add(u32::try_from(index)?)
        .ok_or_else(|| {
            UserError(format!(
                "Group {:?} channel number overflow",
                group.name.trim()
            ))
        })?;
    Ok(number.to_string())
}

fn group_end(group: &SelectedGroup) -> crate::Result<u32> {
    let name = group.name.trim();
    if group.start_number < 1 {
        return Err(UserError(format!("Group {name:?} must start at channel 1 or higher")).into());
    }
    let count = if let Some(pool) = &group.pool {
        pool.validate()
            .map_err(|e| UserError(format!("Group {name:?}: {e}")))?;
        pool.slots as usize
    } else {
        group.entries.len()
    };
    let span = u32::try_from(count.saturating_sub(1))
        .map_err(|_| UserError(format!("Group {name:?} has too many channels")))?;
    group.start_number.checked_add(span).ok_or_else(|| {
        UserError(format!("Group {name:?} exceeds the maximum channel number")).into()
    })
}

fn validate(selection: &Selection) -> crate::Result<()> {
    let mut group_ids = HashSet::new();
    let mut entry_ids = HashSet::new();
    let mut ordered_groups = Vec::with_capacity(selection.groups.len());

    for group in &selection.groups {
        if group.id.trim().is_empty() {
            return Err(UserError("A lineup group has a blank identifier".into()).into());
        }
        if !group_ids.insert(group.id.as_str()) {
            return Err(UserError(
                "A lineup group appears more than once in the unpublished lineup".into(),
            )
            .into());
        }
        let group_name = group.name.trim();
        if group_name.is_empty() {
            return Err(UserError("Lineup groups must have a non-empty name".into()).into());
        }
        let end = group_end(group)?;
        ordered_groups.push((group, end));

        for (entry_index, entry) in group.entries.iter().enumerate() {
            if entry.id.trim().is_empty() {
                return Err(UserError("A lineup entry has a blank identifier".into()).into());
            }
            if !entry_ids.insert(entry.id.as_str()) {
                return Err(UserError(
                    "A catalog channel appears more than once in the unpublished lineup".into(),
                )
                .into());
            }
            let label = entry_label(group, entry_index)?;
            if entry
                .name
                .as_deref()
                .is_some_and(|name| name.trim().is_empty())
            {
                return Err(UserError(format!(
                    "Channel {label} in group {group_name:?} has a blank display name"
                ))
                .into());
            }
            if let Some(category) = entry.category.as_deref()
                && !PLEX_CATEGORIES.contains(&category)
            {
                return Err(UserError(format!(
                    "Channel {label} has an unsupported category {category:?}"
                ))
                .into());
            }
        }
    }

    ordered_groups.sort_by_key(|(group, _)| group.start_number);
    for pair in ordered_groups.windows(2) {
        let (prev, prev_end) = pair[0];
        let (next, _) = pair[1];
        if prev.start_number == next.start_number {
            return Err(UserError(format!(
                "Groups {:?} and {:?} both start at channel {}",
                prev.name.trim(),
                next.name.trim(),
                prev.start_number
            ))
            .into());
        }
        if prev_end >= next.start_number {
            return Err(UserError(format!(
                "Group {:?} ({}–{}) overlaps group {:?} (starts at {})",
                prev.name.trim(),
                prev.start_number,
                prev_end,
                next.name.trim(),
                next.start_number
            ))
            .into());
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/unpublished.rs"]
mod tests;
