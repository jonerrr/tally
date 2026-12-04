use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Take};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::bufread::MultiGzDecoder;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use url::Url;
use uuid::Uuid;

use super::{
    Channel, m3u, xmltv,
    xtream::{self, Account, Output},
};
use crate::catalog::{self, normalized};

const LOGIN_LIMIT: u64 = 1024 * 1024;
const CATEGORY_LIMIT: u64 = 16 * 1024 * 1024;
const PLAYLIST_LIMIT: u64 = 1024 * 1024 * 1024;
const CATALOG_LIMIT: u64 = 64 * 1024 * 1024;
pub(crate) const GUIDE_LIMIT: u64 = 1024 * 1024 * 1024;

pub fn client() -> crate::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(600))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?)
}

pub async fn import_xtream(
    client: &reqwest::Client,
    data_dir: PathBuf,
    account: Account,
    requested_output: Option<Output>,
    db_write: &tokio::sync::Mutex<()>,
) -> crate::Result<()> {
    let login = download_bytes(client, account.api_url(None), "Xtream login", LOGIN_LIMIT).await?;
    let login: xtream::Login = decode_json(&login, "Xtream login", LOGIN_LIMIT)?;
    let output = login.output(requested_output)?;

    let (categories, streams) = tokio::try_join!(
        download_bytes(
            client,
            account.api_url(Some("get_live_categories")),
            "Xtream live categories",
            CATEGORY_LIMIT,
        ),
        download_bytes(
            client,
            account.api_url(Some("get_live_streams")),
            "Xtream live streams",
            CATALOG_LIMIT,
        ),
    )?;
    let categories = xtream::category_names(decode_json(
        &categories,
        "Xtream live categories",
        CATEGORY_LIMIT,
    )?);
    let channels = LiveCatalog {
        streams,
        categories,
        account,
        output,
    };
    let _guard = db_write.lock().await;
    tokio::task::spawn_blocking(move || ingest_catalog(&data_dir, channels)).await?
}

pub async fn import_m3u(
    client: &reqwest::Client,
    data_dir: PathBuf,
    url: Url,
    db_write: &tokio::sync::Mutex<()>,
) -> crate::Result<()> {
    let (file, base) =
        download_file(client, &data_dir, url, "M3U playlist", PLAYLIST_LIMIT).await?;
    let origin = base.origin().ascii_serialization();
    let channels = tokio::task::spawn_blocking(move || -> crate::Result<_> {
        let mut input = decoded_reader(file, PLAYLIST_LIMIT)?;
        let channels = m3u::parse(&mut input, &base)?;
        if input.into_inner().limit() == 0 {
            return Err("The decoded M3U playlist exceeds the size limit".into());
        }
        Ok(channels)
    })
    .await??;
    let _guard = db_write.lock().await;
    tokio::task::spawn_blocking(move || replace_channels(&data_dir, channels, &origin)).await?
}

pub async fn import_guide(
    client: &reqwest::Client,
    data_dir: PathBuf,
    guide_url: Url,
    guide_interval: Duration,
    db_write: &tokio::sync::Mutex<()>,
) -> crate::Result<u64> {
    let guide_dir = data_dir.join("guides");
    tokio::fs::create_dir_all(&guide_dir).await?;
    let (guide, _) =
        download_file(client, &guide_dir, guide_url, "XMLTV guide", GUIDE_LIMIT).await?;
    let bytes = guide.as_file().metadata()?.len();
    let _guard = db_write.lock().await;
    tokio::task::spawn_blocking(move || ingest_guide(&data_dir, &guide_dir, guide, guide_interval))
        .await??;
    Ok(bytes)
}

pub fn parse_url(value: &str, label: &str) -> crate::Result<Url> {
    let url = Url::parse(value.trim()).map_err(|_| format!("Invalid {label} URL"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(format!("The {label} URL must use HTTP or HTTPS").into());
    }
    Ok(url)
}

async fn send_download(
    client: &reqwest::Client,
    url: Url,
    label: &str,
    limit: u64,
) -> crate::Result<reqwest::Response> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        .send()
        .await
        .map_err(|error| download_error(label, &error))?;
    if !response.status().is_success() {
        return Err(format!(
            "{label} download returned HTTP {}",
            response.status().as_u16()
        )
        .into());
    }
    if response.content_length().is_some_and(|size| size > limit) {
        return Err(size_limit_error(label, limit).into());
    }
    Ok(response)
}

async fn download_bytes(
    client: &reqwest::Client,
    url: Url,
    label: &str,
    limit: u64,
) -> crate::Result<Vec<u8>> {
    let mut response = send_download(client, url, label, limit).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| download_error(label, &error))?
    {
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err(size_limit_error(label, limit).into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn download_file(
    client: &reqwest::Client,
    directory: &Path,
    url: Url,
    label: &str,
    limit: u64,
) -> crate::Result<(NamedTempFile, Url)> {
    let mut response = send_download(client, url, label, limit).await?;
    let file = NamedTempFile::new_in(directory)?;
    let mut output = tokio::io::BufWriter::new(tokio::fs::File::from_std(file.reopen()?));
    let mut bytes = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| download_error(label, &error))?
    {
        bytes += chunk.len() as u64;
        if bytes > limit {
            return Err(size_limit_error(label, limit).into());
        }
        output.write_all(&chunk).await?;
    }
    output.flush().await?;
    Ok((file, response.url().clone()))
}

fn size_limit_error(label: &str, limit: u64) -> String {
    format!(
        "{label} download exceeds the {} MiB size limit",
        limit / (1024 * 1024)
    )
}

fn download_error(label: &str, error: &reqwest::Error) -> String {
    let reason = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "could not connect"
    } else if error.is_redirect() {
        "redirect failed"
    } else {
        "response could not be downloaded"
    };
    format!("{label} download {reason}")
}

pub(crate) fn decoded_reader<R: Read + 'static>(
    reader: R,
    limit: u64,
) -> crate::Result<BufReader<Take<Box<dyn Read>>>> {
    let mut raw = BufReader::new(reader);
    let decoded: Box<dyn Read> = if raw.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        Box::new(MultiGzDecoder::new(raw))
    } else {
        Box::new(raw)
    };
    Ok(BufReader::new(decoded.take(limit + 1)))
}

fn decode_json<T: DeserializeOwned>(bytes: &[u8], label: &str, limit: u64) -> crate::Result<T> {
    let mut input = decoded_reader(Cursor::new(bytes.to_vec()), limit)?;
    let value = serde_json::from_reader(&mut input)
        .map_err(|error| format!("Invalid {label} response near line {}", error.line()))?;
    if input.into_inner().limit() == 0 {
        return Err(format!("The decoded {label} exceeds the size limit").into());
    }
    Ok(value)
}

struct LiveCatalog {
    streams: Vec<u8>,
    categories: HashMap<String, String>,
    account: Account,
    output: Output,
}

fn ingest_catalog(data_dir: &Path, catalog: LiveCatalog) -> crate::Result<()> {
    let mut streams = decoded_reader(Cursor::new(catalog.streams), CATALOG_LIMIT)?;
    let entries = xtream::parse_streams(
        &mut streams,
        &catalog.account,
        catalog.output,
        &catalog.categories,
    )?;
    if streams.into_inner().limit() == 0 {
        return Err("The decoded Xtream live catalog exceeds the size limit".into());
    }
    if entries.is_empty() {
        return Err("The Xtream live catalog has no named channels with stream IDs".into());
    }

    replace_channels(
        data_dir,
        entries,
        &catalog.account.api_url(None).origin().ascii_serialization(),
    )
}

fn replace_channels(data_dir: &Path, entries: Vec<Channel>, origin: &str) -> crate::Result<()> {
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute("DELETE FROM source_channels", [])?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO source_channels (id, position, name, group_name, name_key, group_key, tvg_id, logo, stream_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO NOTHING",
        )?;
        for (index, entry) in entries.into_iter().enumerate() {
            insert.execute(params![
                entry.id,
                i64::try_from(index + 1)?,
                entry.name,
                entry.group,
                normalized(&entry.name),
                normalized(&entry.group),
                entry.epg_id,
                entry.logo,
                entry.stream_url,
            ])?;
        }
    }

    transaction.execute(
        "INSERT INTO state (id, catalog_imported, catalog_origin) VALUES (1, 1, ?1)
         ON CONFLICT(id) DO UPDATE SET catalog_imported = 1, catalog_origin = excluded.catalog_origin",
        [origin],
    )?;
    transaction.commit()?;
    Ok(())
}

struct IndexedGuide {
    channels: HashMap<String, String>,
    programmes: Vec<(String, i64, i64, String)>,
    has_programmes: bool,
}

fn ingest_guide(
    data_dir: &Path,
    guide_dir: &Path,
    guide: NamedTempFile,
    guide_interval: Duration,
) -> crate::Result<()> {
    let now = Timestamp::now().as_second();
    let window = guide_interval
        .saturating_mul(2)
        .max(Duration::from_secs(24 * 3600));
    let horizon = now.saturating_add(i64::try_from(window.as_secs()).unwrap_or(i64::MAX / 2));
    let indexed = parse_guide(guide.reopen()?, now, horizon)?;

    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (old_revision, had_programmes): (Option<String>, bool) = transaction
        .query_row(
            "SELECT guide_revision, guide_has_programmes FROM state WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();

    if had_programmes && !indexed.has_programmes {
        return Err("The replacement XMLTV guide contains no programme entries".into());
    }
    write_guide_index(&transaction, &indexed)?;

    let revision = Uuid::new_v4().to_string();
    let path = guide_dir.join(format!("{revision}.xmltv"));
    guide.as_file().sync_all()?;
    guide.persist_noclobber(&path)?;

    let finish = || -> crate::Result<()> {
        fs::File::open(guide_dir)?.sync_all()?;
        transaction.execute(
            "INSERT INTO state (id, guide_revision, guide_updated_at, guide_has_programmes)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET guide_revision = excluded.guide_revision,
                 guide_updated_at = excluded.guide_updated_at,
                 guide_has_programmes = excluded.guide_has_programmes,
                 guide_refresh_failed = 0",
            params![revision, now, indexed.has_programmes],
        )?;
        transaction.commit()?;
        Ok(())
    };
    if let Err(error) = finish() {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    if let Some(old) = old_revision.and_then(|value| Uuid::parse_str(&value).ok()) {
        let _ = fs::remove_file(guide_dir.join(format!("{old}.xmltv")));
    }
    Ok(())
}

fn parse_guide(file: fs::File, now: i64, horizon: i64) -> crate::Result<IndexedGuide> {
    let mut channels: HashMap<String, String> = HashMap::new();
    let mut in_window: HashMap<String, Vec<(i64, i64, String)>> = HashMap::new();
    let mut next_after: HashMap<String, (i64, i64, String)> = HashMap::new();
    let mut input = decoded_reader(file, GUIDE_LIMIT)?;
    let has_programmes = xmltv::read(
        &mut input,
        |channel| {
            match channels.entry(channel.id) {
                Entry::Vacant(entry) => {
                    entry.insert(channel.name);
                }
                Entry::Occupied(mut entry)
                    if entry.get().is_empty() && !channel.name.is_empty() =>
                {
                    *entry.get_mut() = channel.name;
                }
                Entry::Occupied(_) => {}
            }
            Ok(())
        },
        |programme| {
            if programme.start <= horizon {
                in_window.entry(programme.guide_id).or_default().push((
                    programme.start,
                    programme.stop,
                    programme.title,
                ));
            } else {
                match next_after.entry(programme.guide_id) {
                    Entry::Vacant(entry) => {
                        entry.insert((programme.start, programme.stop, programme.title));
                    }
                    Entry::Occupied(mut entry) if programme.start < entry.get().0 => {
                        *entry.get_mut() = (programme.start, programme.stop, programme.title);
                    }
                    Entry::Occupied(_) => {}
                }
            }
            Ok(())
        },
        now,
    )?;
    if input.into_inner().limit() == 0 {
        return Err("The decoded XMLTV guide exceeds the size limit".into());
    }
    let mut programmes =
        Vec::with_capacity(in_window.values().map(Vec::len).sum::<usize>() + next_after.len());
    for (guide_id, entries) in in_window {
        for (start, stop, title) in entries {
            programmes.push((guide_id.clone(), start, stop, title));
        }
    }
    for (guide_id, (start, stop, title)) in next_after {
        programmes.push((guide_id, start, stop, title));
    }
    Ok(IndexedGuide {
        channels,
        programmes,
        has_programmes,
    })
}

fn write_guide_index(
    connection: &rusqlite::Connection,
    indexed: &IndexedGuide,
) -> crate::Result<()> {
    connection.execute("DELETE FROM guide_channels", [])?;
    connection.execute("DELETE FROM guide_programmes", [])?;
    let mut insert_channel = connection.prepare(
        "INSERT INTO guide_channels (guide_id, name, name_key, id_key) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (id, name) in &indexed.channels {
        insert_channel.execute(params![id, name, normalized(name), normalized(id)])?;
    }
    let mut insert_programme = connection.prepare(
        "INSERT OR IGNORE INTO guide_programmes (guide_id, start, stop, title) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (guide_id, start, stop, title) in &indexed.programmes {
        insert_programme.execute(params![guide_id, start, stop, title])?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/import.rs"]
mod tests;
