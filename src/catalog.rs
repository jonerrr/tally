use std::fs::OpenOptions;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};
use serde::Serialize;

pub(crate) const GUIDE_NAMES: &str = "guide_names AS (
    SELECT name_key, COUNT(*) AS matches,
           CASE WHEN COUNT(*)=1 THEN MIN(guide_id) END AS guide_id
    FROM guide_channels WHERE name_key!=''
    GROUP BY name_key
)";

pub(crate) const AUTO_GUIDE: &str =
    "COALESCE(exact.guide_id, named.guide_id, NULLIF(channel.tvg_id, ''))";

#[derive(Serialize)]
pub struct Category {
    name: String,
    channels: i64,
}

#[derive(Serialize)]
pub struct CatalogPage {
    channels: Vec<CatalogChannel>,
    total: i64,
}

#[derive(Serialize)]
struct CatalogChannel {
    id: String,
    name: String,
    category: String,
    guide_id: Option<String>,
    guide_name: Option<String>,
    guide_ambiguous: bool,
    has_logo: bool,
}

#[derive(Serialize)]
pub struct GuideEntry {
    id: String,
    name: String,
}

pub(crate) fn open_read_only(data_dir: &Path) -> crate::Result<Connection> {
    let connection = Connection::open_with_flags(
        data_dir.join("catalog.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    Ok(connection)
}

pub fn catalog_ready(connection: &Connection) -> crate::Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM state WHERE id = 1 AND catalog_imported = 1)",
        [],
        |row| row.get(0),
    )?)
}

pub fn categories(data_dir: &Path) -> crate::Result<Vec<Category>> {
    let connection = open_read_only(data_dir)?;
    let mut query = connection.prepare(
        "SELECT group_name, COUNT(*) FROM source_channels
         GROUP BY group_name ORDER BY group_name COLLATE NOCASE, group_name",
    )?;
    Ok(query
        .query_map([], |row| {
            Ok(Category {
                name: row.get(0)?,
                channels: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn search(
    data_dir: &Path,
    query: &str,
    category: Option<&str>,
    offset: u32,
    limit: u32,
) -> crate::Result<CatalogPage> {
    const FILTER: &str = "(?2 IS NULL OR group_name=?2)
        AND (instr(name_key, ?1)>0 OR instr(group_key, ?1)>0)";
    let mut connection = open_read_only(data_dir)?;
    let snapshot = connection.transaction()?;
    let search = normalized(query);
    let total = snapshot.query_row(
        &format!("SELECT COUNT(*) FROM source_channels WHERE {FILTER}"),
        params![search, category],
        |row| row.get(0),
    )?;
    let channels = {
        let mut statement = snapshot.prepare(&format!(
            "WITH page AS (
                SELECT id, name, group_name, name_key, tvg_id, logo, position FROM source_channels
                WHERE {FILTER} ORDER BY position, id LIMIT ?3 OFFSET ?4
            ), {GUIDE_NAMES}
            SELECT channel.id, channel.name, channel.group_name, resolved.guide_id, resolved.name,
                exact.guide_id IS NULL AND coalesce(named.matches, 0)>1,
                channel.logo IS NOT NULL
            FROM page AS channel
            LEFT JOIN guide_channels AS exact ON exact.guide_id=channel.tvg_id
            LEFT JOIN guide_names AS named ON named.name_key=channel.name_key
            LEFT JOIN guide_channels AS resolved ON resolved.guide_id={AUTO_GUIDE}
            ORDER BY channel.position, channel.id"
        ))?;
        statement
            .query_map(params![search, category, limit, offset], |row| {
                Ok(CatalogChannel {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    category: row.get(2)?,
                    guide_id: row.get(3)?,
                    guide_name: row.get(4)?,
                    guide_ambiguous: row.get(5)?,
                    has_logo: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
    };
    snapshot.commit()?;
    Ok(CatalogPage { channels, total })
}

pub fn search_guide(data_dir: &Path, query: &str) -> crate::Result<Vec<GuideEntry>> {
    let connection = open_read_only(data_dir)?;
    let mut statement = connection.prepare(
        "SELECT guide_id, name FROM guide_channels
         WHERE (instr(name_key, ?1)>0 OR instr(id_key, ?1)>0)
         ORDER BY (id_key=?1 OR name_key=?1) DESC, name_key, guide_id
         LIMIT 20",
    )?;
    Ok(statement
        .query_map(params![normalized(query)], |row| {
            Ok(GuideEntry {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn init(data_dir: &Path) -> crate::Result<Connection> {
    let path = data_dir.join("catalog.sqlite3");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&path)?;
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(10))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    transaction.execute_batch(include_str!("sql/schema.sql"))?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == 0 {
        transaction.execute_batch(
            "ALTER TABLE guide_channels ADD COLUMN name_key TEXT NOT NULL DEFAULT '';
             ALTER TABLE guide_channels ADD COLUMN id_key TEXT NOT NULL DEFAULT '';
             CREATE INDEX guide_channels_name_key ON guide_channels (name_key);",
        )?;
        {
            let mut query = transaction.prepare("SELECT guide_id, name FROM guide_channels")?;
            let rows = query
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut update = transaction
                .prepare("UPDATE guide_channels SET name_key=?2, id_key=?3 WHERE guide_id=?1")?;
            for (id, name) in rows {
                update.execute(params![id, normalized(&name), normalized(&id)])?;
            }
        }
        transaction.pragma_update(None, "user_version", 1)?;
    }
    transaction.commit()?;
    Ok(connection)
}

pub(crate) fn open(data_dir: &Path) -> crate::Result<Connection> {
    let connection = Connection::open_with_flags(
        data_dir.join("catalog.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    connection.busy_timeout(Duration::from_secs(10))?;
    Ok(connection)
}

pub(crate) fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
