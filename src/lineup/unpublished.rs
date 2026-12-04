use std::collections::HashSet;
use std::path::Path;

use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::UserError;
use crate::catalog::{AUTO_GUIDE, GUIDE_NAMES};

pub const PLEX_CATEGORIES: &[&str] = &["News", "Sports", "Movie", "Series", "Kids"];

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    channels: Vec<SelectedChannel>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct SelectedChannel {
    id: String,
    number: String,
    name: Option<String>,
    guide_id: Option<String>,
    category: Option<String>,
    event_slot: bool,
}

#[derive(Debug, Serialize)]
pub struct UnpublishedChannel {
    pub(super) id: String,
    pub(super) number: String,
    pub(super) name: String,
    group: Option<String>,
    pub(super) category: Option<String>,
    pub(super) event_slot: bool,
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

pub fn save(data_dir: &Path, selection: Selection) -> crate::Result<Vec<UnpublishedChannel>> {
    let mut connection = crate::catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let channels = replace(&transaction, selection)?;
    transaction.commit()?;
    Ok(channels)
}

pub(crate) fn current_selection(connection: &Connection) -> crate::Result<Selection> {
    let mut query = connection.prepare(
        "SELECT channel_id, number, name_override, guide_override, category, event_slot
         FROM unpublished_channels ORDER BY position",
    )?;
    let channels = query
        .query_map([], |row| {
            Ok(SelectedChannel {
                id: row.get(0)?,
                number: row.get(1)?,
                name: row.get(2)?,
                guide_id: row.get(3)?,
                category: row.get(4)?,
                event_slot: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Selection { channels })
}

pub(super) fn replace(
    connection: &Connection,
    selection: Selection,
) -> crate::Result<Vec<UnpublishedChannel>> {
    validate(&selection)?;
    if !selection.channels.is_empty() && !crate::catalog::catalog_ready(connection)? {
        return Err(UserError("The channel catalog is still unavailable".into()).into());
    }

    connection.execute("DELETE FROM unpublished_channels", [])?;
    {
        let mut insert = connection.prepare(
            "INSERT INTO unpublished_channels (position, channel_id, number, name_override, original_name, guide_override, category, event_slot)
             SELECT ?1, id, ?2, ?3, name, ?4, ?5, ?6 FROM source_channels WHERE id = ?7",
        )?;
        for (index, channel) in selection.channels.iter().enumerate() {
            let inserted = insert.execute(params![
                i64::try_from(index)?,
                channel.number,
                channel.name,
                channel.guide_id,
                channel.category,
                channel.event_slot,
                channel.id
            ])?;
            if inserted == 0 {
                return Err(UserError(format!(
                    "Channel {} does not belong to the imported catalog",
                    channel.number
                ))
                .into());
            }
        }
    }
    load(connection)
}

#[cfg(test)]
fn show(data_dir: &Path) -> crate::Result<Vec<UnpublishedChannel>> {
    let mut connection = crate::catalog::open_read_only(data_dir)?;
    let transaction = connection.transaction()?;
    let channels = load(&transaction)?;
    transaction.commit()?;
    Ok(channels)
}

pub(crate) fn load(connection: &Connection) -> crate::Result<Vec<UnpublishedChannel>> {
    let mut query = connection.prepare(&format!(
        "WITH {GUIDE_NAMES}, selected AS (
            SELECT selection.position, selection.channel_id, selection.number,
                COALESCE(selection.name_override, channel.name, selection.original_name) AS display_name,
                channel.group_name, channel.id IS NOT NULL AS available,
                CASE WHEN selection.guide_override IS NULL THEN {AUTO_GUIDE}
                     ELSE NULLIF(selection.guide_override, '') END AS guide_id,
                selection.category, selection.event_slot, channel.logo IS NOT NULL AS has_logo,
                selection.name_override, selection.guide_override,
                COALESCE(channel.name, selection.original_name) AS provider_name,
                selection.guide_override IS NULL AND exact.guide_id IS NULL
                    AND coalesce(named.matches, 0)>1 AS ambiguous
            FROM unpublished_channels AS selection
            LEFT JOIN source_channels AS channel ON channel.id = selection.channel_id
            LEFT JOIN guide_channels AS exact ON exact.guide_id=channel.tvg_id
            LEFT JOIN guide_names AS named ON named.name_key=channel.name_key
        )
        SELECT selected.channel_id, selected.number, selected.display_name, selected.group_name, selected.available,
               selected.guide_id, guide.name, guide.guide_id IS NOT NULL, selected.category, selected.has_logo,
               selected.name_override, selected.guide_override, selected.provider_name, selected.ambiguous,
               selected.event_slot
        FROM selected
        LEFT JOIN guide_channels AS guide ON guide.guide_id = selected.guide_id
        ORDER BY selected.position"
    ))?;
    Ok(query
        .query_map([], |row| {
            let guide_id: Option<String> = row.get(5)?;
            let matched: bool = row.get(7)?;
            let ambiguous: bool = row.get(13)?;
            let guide_status = match (guide_id.is_some(), matched) {
                (_, true) => GuideStatus::Matched,
                (_, false) if ambiguous => GuideStatus::AmbiguousName,
                (true, false) => GuideStatus::MissingGuideEntry,
                (false, false) => GuideStatus::NoGuideId,
            };
            Ok(UnpublishedChannel {
                id: row.get(0)?,
                number: row.get(1)?,
                name: row.get(2)?,
                group: row.get(3)?,
                category: row.get(8)?,
                event_slot: row.get(14)?,
                available: row.get(4)?,
                has_logo: row.get(9)?,
                guide_id,
                guide_name: row.get(6)?,
                name_override: row.get(10)?,
                guide_override: row.get(11)?,
                provider_name: row.get(12)?,
                guide_status,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn validate(selection: &Selection) -> crate::Result<()> {
    let mut ids = HashSet::new();
    let mut numbers = HashSet::new();
    for channel in &selection.channels {
        if !ids.insert(channel.id.as_str()) {
            return Err(UserError(
                "A catalog channel appears more than once in the unpublished lineup".into(),
            )
            .into());
        }
        let (major, minor) = channel
            .number
            .split_once('.')
            .unwrap_or((&channel.number, "0"));
        if ![major, minor]
            .into_iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return Err(
                UserError(format!("Invalid tuner channel number {:?}", channel.number)).into(),
            );
        }
        let normalized = (major.trim_start_matches('0'), minor.trim_start_matches('0'));
        if !numbers.insert(normalized) {
            return Err(UserError(format!(
                "Duplicate tuner channel number {:?}",
                channel.number
            ))
            .into());
        }
        if channel
            .name
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(UserError(format!(
                "Channel {} has a blank display name",
                channel.number
            ))
            .into());
        }
        if channel.event_slot && channel.name.is_none() {
            return Err(UserError(format!(
                "Give event slot {} a stable display name",
                channel.number
            ))
            .into());
        }
        if let Some(category) = channel.category.as_deref()
            && !PLEX_CATEGORIES.contains(&category)
        {
            return Err(UserError(format!(
                "Channel {} has an unsupported category {:?}",
                channel.number, category
            ))
            .into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unpublished.rs"]
mod tests;
