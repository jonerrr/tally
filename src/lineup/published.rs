use super::events::{Pool, ScheduledSlot};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use url::Url;
use uuid::Uuid;

use super::publishing::{self, PublishReport};
use super::unpublished::Selection;
use crate::catalog;
use crate::sources::import::parse_url;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct Channel {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_id: Option<String>,
    pub id: String,
    pub number: String,
    pub name: String,
    pub category: Option<String>,
    pub has_logo: bool,
    pub guide_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct PublishedLineup {
    pub channels: Vec<Channel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) pools: Vec<Pool>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Publication {
    #[serde(flatten)]
    pub lineup: PublishedLineup,
    pub programs_revision: String,
    pub schedule: HashMap<String, Vec<ScheduledSlot>>,
}

impl Publication {
    /// Keep slot positions across renumbering, even if other groups moved too.
    pub(super) fn assignments(&self, pool_id: &str) -> HashMap<(&str, i64), usize> {
        let mut slots = HashMap::new();
        if let Some(pool) = self.lineup.pools.iter().find(|p| p.id == pool_id) {
            for index in 0..pool.settings.slots {
                let number = (pool.start_number + index).to_string();
                if let Some(listings) = self.schedule.get(&number) {
                    for event in listings {
                        slots.insert((event.source.as_str(), event.start), index as usize);
                    }
                }
            }
        }
        slots
    }

    pub fn source_at<'a>(&'a self, channel: &'a Channel, now: i64) -> Option<&'a str> {
        if channel.pool_id.is_none() {
            return Some(&channel.id);
        }
        let event = self.current_or_next(channel, now)?;
        (event.start <= now).then_some(event.source.as_str())
    }

    pub(super) fn current_or_next(&self, channel: &Channel, now: i64) -> Option<&ScheduledSlot> {
        let listings = self.schedule.get(&channel.number)?;
        // The planner emits non-overlapping intervals in start order.
        let index = listings.partition_point(|event| event.stop <= now);
        listings.get(index)
    }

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
    pub(super) guide_revision: Option<String>,
}

#[derive(Clone)]
pub struct LineupStore {
    data_dir: PathBuf,
    publication: Arc<RwLock<Option<Arc<Publication>>>>,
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
        Ok(Self {
            data_dir,
            publication: Arc::new(RwLock::new(publication)),
            update_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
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

    fn activate(&self, publication: Publication, previous: Option<Arc<Publication>>) {
        *self.publication.blocking_write() = Some(Arc::new(publication));
        let published = self.data_dir.join("published");
        if let Err(error) = File::open(published).and_then(|dir| dir.sync_all()) {
            eprintln!("Could not sync the publication directory: {error}");
        } else if let Some(previous) = previous {
            let _ = std::fs::remove_file(previous.programs_path(&self.data_dir));
        }
    }

    pub async fn publish(&self, request: PublishRequest) -> crate::Result<PublishReport> {
        let guard = self.update_lock.clone().lock_owned().await;
        let store = self.clone();
        // The worker owns activation even when the HTTP request is cancelled.
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let previous = store.publication.blocking_read().clone();
            let (publication, report) =
                publishing::publish(&store.data_dir, previous.as_deref(), request)?;
            store.activate(publication, previous);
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
                    let Some((next, total)) =
                        publishing::refresh_published_guide(&store.data_dir, &publication)?
                    else {
                        return Ok(None);
                    };
                    store.activate(next, Some(publication));
                    Ok(Some(total))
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

    pub async fn logo_source(&self, channel_id: String) -> crate::Result<Option<Url>> {
        let data_dir = self.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            let connection = catalog::open_read_only(&data_dir)?;
            let logo: Option<String> = connection
                .query_row(
                    "SELECT logo FROM source_channels WHERE id = ?1 AND logo IS NOT NULL",
                    [channel_id],
                    |row| row.get(0),
                )
                .optional()?;
            logo.map(|logo| parse_url(&logo, "logo")).transpose()
        })
        .await?
    }
}

pub struct LineupSnapshot(pub(super) Arc<Publication>);

impl LineupSnapshot {
    pub fn logo_source_id(&self, channel: &Channel) -> Option<String> {
        if channel.pool_id.is_none() {
            return Some(channel.id.clone());
        }
        self.0
            .current_or_next(channel, super::events::now())
            .map(|event| event.source.clone())
    }

    pub fn source(&self, channel: &Channel) -> Option<String> {
        self.0
            .source_at(channel, super::events::now())
            .map(str::to_owned)
    }
}

impl std::ops::Deref for LineupSnapshot {
    type Target = PublishedLineup;

    fn deref(&self) -> &Self::Target {
        &self.0.lineup
    }
}
