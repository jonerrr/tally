use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use jiff::Timestamp;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use url::{Origin, Url};
use uuid::Uuid;

use super::publishing::{self, PublishReport};
use super::unpublished::Selection;
use crate::catalog;
use crate::sources::import::parse_url;

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Channel {
    pub id: String,
    pub number: String,
    pub name: String,
    pub category: Option<String>,
    pub event_slot: bool,
    pub has_logo: bool,
    pub guide_id: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct PublishedLineup {
    pub channels: Vec<Channel>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Publication {
    #[serde(flatten)]
    pub lineup: PublishedLineup,
    pub programs_revision: String,
}

impl Publication {
    pub(super) fn programs_path(&self, data_dir: &Path) -> PathBuf {
        data_dir
            .join("published")
            .join(format!("{}.xml", self.programs_revision))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishRequest {
    pub(super) draft: Selection,
    pub(super) selection: Selection,
    pub(super) previous: Option<PublishedLineup>,
    pub(super) expected: PublishedLineup,
}

const NO_TIMESTAMP: i64 = i64::MIN;

#[derive(Clone)]
pub struct LineupStore {
    data_dir: PathBuf,
    publication: Arc<RwLock<Option<Arc<Publication>>>>,
    guide_updated_at: Arc<AtomicI64>,
    update_lock: Arc<Mutex<()>>,
}

impl LineupStore {
    pub fn open(data_dir: PathBuf) -> crate::Result<Self> {
        let publication = match File::open(data_dir.join("published/lineup.json")) {
            Ok(file) => {
                let publication: Publication = serde_json::from_reader(BufReader::new(file))?;
                Uuid::parse_str(&publication.programs_revision)?;
                Some(Arc::new(publication))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let guide_updated_at = publication
            .as_ref()
            .and_then(|publication| file_modified_seconds(&publication.programs_path(&data_dir)))
            .unwrap_or(NO_TIMESTAMP);
        Ok(Self {
            data_dir,
            publication: Arc::new(RwLock::new(publication)),
            guide_updated_at: Arc::new(AtomicI64::new(guide_updated_at)),
            update_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn guide_updated_at(&self) -> Option<i64> {
        match self.guide_updated_at.load(Ordering::Relaxed) {
            NO_TIMESTAMP => None,
            timestamp => Some(timestamp),
        }
    }

    pub async fn read(&self) -> Option<LineupSnapshot> {
        self.publication.read().await.clone().map(LineupSnapshot)
    }

    pub async fn open_guide(&self) -> std::io::Result<Option<(LineupSnapshot, tokio::fs::File)>> {
        let guard = self.publication.read().await;
        let Some(publication) = guard.as_ref() else {
            return Ok(None);
        };
        // Keep this revision active until the request has its own file handle.
        let file = tokio::fs::File::open(publication.programs_path(&self.data_dir)).await?;
        Ok(Some((LineupSnapshot(publication.clone()), file)))
    }

    pub async fn publish(&self, request: PublishRequest) -> crate::Result<PublishReport> {
        let guard = self.update_lock.clone().lock_owned().await;
        let store = self.clone();
        // The worker owns activation even when the HTTP request is cancelled.
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let previous = store.publication.blocking_read().clone();
            let (publication, report) = publishing::publish(
                &store.data_dir,
                previous.as_ref().map(|previous| &previous.lineup),
                request,
            )?;
            *store.publication.blocking_write() = Some(Arc::new(publication));
            store
                .guide_updated_at
                .store(Timestamp::now().as_second(), Ordering::Relaxed);
            let published = store.data_dir.join("published");
            if let Err(error) = File::open(published).and_then(|dir| dir.sync_all()) {
                eprintln!("Could not sync the publication directory: {error}");
            } else if let Some(previous) = previous {
                let _ = std::fs::remove_file(previous.programs_path(&store.data_dir));
            }
            Ok(report)
        })
        .await?
    }

    pub async fn refresh_guide(&self) -> crate::Result<Option<usize>> {
        let guard = self.update_lock.clone().lock_owned().await;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let publication = store.publication.blocking_read().clone();
            match publication {
                Some(publication) => {
                    let count = publishing::refresh_published_guide(&store.data_dir, &publication)?;
                    if count.is_some() {
                        store
                            .guide_updated_at
                            .store(Timestamp::now().as_second(), Ordering::Relaxed);
                    }
                    Ok(count)
                }
                None => Ok(None),
            }
        })
        .await?
    }

    pub fn device_id(&self) -> crate::Result<String> {
        let connection = catalog::open(&self.data_dir)?;
        let id = Uuid::new_v4().simple().to_string()[..8].to_ascii_uppercase();
        connection.execute(
            "INSERT INTO state (id, device_id) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET device_id = COALESCE(state.device_id, excluded.device_id)",
            [id],
        )?;
        Ok(
            connection.query_row("SELECT device_id FROM state WHERE id = 1", [], |row| {
                row.get(0)
            })?,
        )
    }

    pub async fn stream_url(&self, channel_id: String) -> crate::Result<Option<Url>> {
        let data_dir = self.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            let connection = catalog::open_read_only(&data_dir)?;
            let stream: Option<String> = connection
                .query_row(
                    "SELECT stream_url FROM source_channels WHERE id = ?1",
                    [channel_id],
                    |row| row.get(0),
                )
                .optional()?;
            stream
                .map(|stream| parse_url(&stream, "upstream stream"))
                .transpose()
        })
        .await?
    }

    pub async fn logo_source(&self, channel_id: String) -> crate::Result<Option<(Url, Origin)>> {
        let data_dir = self.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            let connection = catalog::open_read_only(&data_dir)?;
            let source: Option<(String, String)> = connection
                .query_row(
                    "SELECT c.logo, s.catalog_origin FROM source_channels c JOIN state s ON s.id = 1
                     WHERE c.id = ?1 AND c.logo IS NOT NULL AND s.catalog_origin IS NOT NULL",
                    [channel_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            source
                .map(|(logo, origin)| {
                    Ok((
                        parse_url(&logo, "logo")?,
                        parse_url(&origin, "catalog origin")?.origin(),
                    ))
                })
                .transpose()
        })
        .await?
    }
}

pub struct LineupSnapshot(Arc<Publication>);

impl std::ops::Deref for LineupSnapshot {
    type Target = PublishedLineup;

    fn deref(&self) -> &Self::Target {
        &self.0.lineup
    }
}

fn file_modified_seconds(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Timestamp::try_from(modified).ok().map(Timestamp::as_second)
}
