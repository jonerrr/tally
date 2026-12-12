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
pub struct CatalogChannel {
    id: String,
    name: String,
    category: String,
    suggested_category: Option<&'static str>,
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

pub fn list(data_dir: &Path) -> crate::Result<Vec<CatalogChannel>> {
    let connection = open_read_only(data_dir)?;
    let mut statement = connection.prepare(&format!(
        "WITH {GUIDE_NAMES}
        SELECT channel.id, channel.name, channel.group_name, resolved.guide_id, resolved.name,
            exact.guide_id IS NULL AND coalesce(named.matches, 0)>1,
            channel.logo IS NOT NULL
        FROM source_channels AS channel
        LEFT JOIN guide_channels AS exact ON exact.guide_id=channel.tvg_id
        LEFT JOIN guide_names AS named ON named.name_key=channel.name_key
        LEFT JOIN guide_channels AS resolved ON resolved.guide_id={AUTO_GUIDE}
        ORDER BY channel.position, channel.id"
    ))?;
    let channels = statement
        .query_map([], |row| {
            let name: String = row.get(1)?;
            let category: String = row.get(2)?;
            Ok(CatalogChannel {
                id: row.get(0)?,
                suggested_category: suggested_category(&category, &name),
                name,
                category,
                guide_id: row.get(3)?,
                guide_name: row.get(4)?,
                guide_ambiguous: row.get(5)?,
                has_logo: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(channels)
}

fn suggested_category(group: &str, name: &str) -> Option<&'static str> {
    let words = |text: &str| {
        format!(
            " {} ",
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        )
    };
    let group = words(group);
    let name = words(name);
    let mut matches = [
        (
            "News",
            &[" news "][..],
            &[" bbc news ", " cnn ", " fox news "][..],
        ),
        (
            "Sports",
            &[" sports ", " nfl ", " nhl ", " epl ", " efl ", " nba "],
            &[
                " espn ",
                " nfl network ",
                " nhl network ",
                " nfl game pass ",
                " nhl game pass ",
            ],
        ),
        (
            "Movie",
            &[" movie ", " movies ", " cinema "],
            &[" sky cinema "],
        ),
        ("Series", &[" series "], &[]),
        (
            "Kids",
            &[" kids "],
            &[" cartoon network ", " nick jr ", " disney junior "],
        ),
    ]
    .into_iter()
    .filter(|(_, groups, names)| {
        groups.iter().any(|word| group.contains(word))
            || names.iter().any(|word| name.contains(word))
    });
    let (category, _, _) = matches.next()?;
    matches.next().is_none().then_some(category)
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

pub(crate) const SCHEMA_VERSION: i64 = 6;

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
    connection.pragma_update(None, "foreign_keys", "ON")?;
    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let existing_tables: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
        [],
        |row| row.get(0),
    )?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if existing_tables > 0 && version != SCHEMA_VERSION {
        return Err(format!(
            "Incompatible database schema version {version} (expected {SCHEMA_VERSION}); remove catalog.sqlite3 and published/ to reinitialize"
        )
        .into());
    }
    transaction.execute_batch(include_str!("sql/schema.sql"))?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    transaction.commit()?;
    Ok(connection)
}

pub(crate) fn open(data_dir: &Path) -> crate::Result<Connection> {
    let connection = Connection::open_with_flags(
        data_dir.join("catalog.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    connection.busy_timeout(Duration::from_secs(10))?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(connection)
}

pub(crate) fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
