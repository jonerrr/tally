use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Take};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::bufread::MultiGzDecoder;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use url::Url;
use uuid::Uuid;

use super::{
    xmltv,
    xtream::{self, Account, Output},
};
use crate::catalog::{self, normalized};

const LOGIN_LIMIT: u64 = 1024 * 1024;
const CATEGORY_LIMIT: u64 = 16 * 1024 * 1024;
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

pub async fn import_catalog(
    client: &reqwest::Client,
    data_dir: PathBuf,
    account: Account,
    requested_output: Option<Output>,
) -> crate::Result<()> {
    let login = download_bytes(client, account.api_url(None), "Xtream login", LOGIN_LIMIT).await?;
    let login: xtream::Login = decode_json(&login, "Xtream login", LOGIN_LIMIT)?;
    let output = login.output(requested_output)?;

    let categories = download_bytes(
        client,
        account.api_url(Some("get_live_categories")),
        "Xtream live categories",
        CATEGORY_LIMIT,
    )
    .await?;
    let categories = xtream::category_names(decode_json(
        &categories,
        "Xtream live categories",
        CATEGORY_LIMIT,
    )?);
    let streams = download_bytes(
        client,
        account.api_url(Some("get_live_streams")),
        "Xtream live streams",
        CATALOG_LIMIT,
    )
    .await?;
    let channels = LiveCatalog {
        streams,
        categories,
        account,
        output,
    };
    tokio::task::spawn_blocking(move || ingest_catalog(&data_dir, channels)).await?
}

pub async fn import_guide(
    client: &reqwest::Client,
    data_dir: PathBuf,
    guide_url: Url,
) -> crate::Result<()> {
    let guide_dir = data_dir.join("guides");
    tokio::fs::create_dir_all(&guide_dir).await?;
    let guide = download_file(client, &guide_dir, guide_url, "XMLTV guide", GUIDE_LIMIT).await?;
    tokio::task::spawn_blocking(move || ingest_guide(&data_dir, &guide_dir, guide)).await?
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
) -> crate::Result<NamedTempFile> {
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
    Ok(file)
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
    let entries = xtream::parse_streams(&mut streams, &catalog.account, catalog.output)?;
    if streams.into_inner().limit() == 0 {
        return Err("The decoded Xtream live catalog exceeds the size limit".into());
    }
    if entries.is_empty() {
        return Err("The Xtream live catalog has no named channels with stream IDs".into());
    }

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
            let group = entry
                .category_id
                .as_ref()
                .and_then(|id| catalog.categories.get(id))
                .map(String::as_str)
                .unwrap_or_default();
            insert.execute(params![
                entry.stream_id,
                i64::try_from(index + 1)?,
                entry.name,
                group,
                normalized(&entry.name),
                normalized(group),
                entry.epg_id,
                entry.logo,
                entry.stream_url,
            ])?;
        }
    }

    transaction.execute(
        "INSERT INTO state (id, catalog_imported) VALUES (1, 1)
         ON CONFLICT(id) DO UPDATE SET catalog_imported = 1",
        [],
    )?;
    transaction.commit()?;
    Ok(())
}

fn ingest_guide(data_dir: &Path, guide_dir: &Path, guide: NamedTempFile) -> crate::Result<()> {
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let old_revision: Option<String> = transaction
        .query_row("SELECT guide_revision FROM state WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();

    transaction.execute("DELETE FROM guide_channels", [])?;
    let mut input = decoded_reader(guide.reopen()?, GUIDE_LIMIT)?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO guide_channels (guide_id, name, name_key, id_key) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(guide_id) DO UPDATE SET name = excluded.name, name_key = excluded.name_key
             WHERE guide_channels.name = ''",
        )?;
        xmltv::read(&mut input, |channel| {
            insert.execute(params![
                channel.id,
                channel.name,
                normalized(&channel.name),
                normalized(&channel.id)
            ])?;
            Ok(())
        })?;
    }
    if input.into_inner().limit() == 0 {
        return Err("The decoded XMLTV guide exceeds the size limit".into());
    }
    let revision = Uuid::new_v4().to_string();
    let path = guide_dir.join(format!("{revision}.xmltv"));
    guide.as_file().sync_all()?;
    guide.persist_noclobber(&path)?;

    let finish = || -> crate::Result<()> {
        fs::File::open(guide_dir)?.sync_all()?;
        transaction.execute(
            "INSERT INTO state (id, guide_revision) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET guide_revision = excluded.guide_revision",
            [revision],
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

#[cfg(test)]
#[path = "../tests/import.rs"]
mod tests;
