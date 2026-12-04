use std::num::NonZeroU32;
use std::time::Duration;

use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{
    import,
    xtream::{Account, Output},
};
use crate::lineup::published::LineupStore;
use crate::{Result, catalog, optional_env};

enum CatalogSource {
    M3u(Url),
    Xtream {
        account: Account,
        output: Option<Output>,
    },
}

struct ImportSettings {
    source: CatalogSource,
    guide_url: Option<Url>,
}

impl ImportSettings {
    fn from_env() -> Result<Option<Self>> {
        let playlist = optional_env("M3U_URL")?;
        let base = optional_env("XTREAM_BASE_URL")?;
        let username = optional_env("XTREAM_USERNAME")?;
        let password = optional_env("XTREAM_PASSWORD")?;
        let output = optional_env("XTREAM_OUTPUT")?;
        let guide_url = optional_env("EPG_URL")?;
        let source = match (playlist, base, username, password, output) {
            (Some(url), None, None, None, None) => {
                CatalogSource::M3u(import::parse_url(&url, "M3U playlist")?)
            }
            (Some(_), ..) => {
                return Err("M3U_URL and Xtream settings are mutually exclusive".into());
            }
            (None, Some(base), Some(username), Some(password), output) => CatalogSource::Xtream {
                account: Account::new(&base, username, password)?,
                output: output.as_deref().map(Output::parse).transpose()?,
            },
            (None, None, None, None, None) => {
                if guide_url.is_some() {
                    return Err("EPG_URL requires an M3U or Xtream source".into());
                }
                return Ok(None);
            }
            _ => {
                return Err(
                    "Set XTREAM_BASE_URL, XTREAM_USERNAME, and XTREAM_PASSWORD together".into(),
                );
            }
        };
        Ok(Some(Self {
            source,
            guide_url: guide_url
                .map(|url| import::parse_url(&url, "XMLTV guide"))
                .transpose()?,
        }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RefreshReport {
    pub catalog_updated: bool,
    pub guide_updated: Option<bool>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RefreshError {
    InProgress,
    Unavailable,
}

type RefreshReply = oneshot::Sender<std::result::Result<RefreshReport, RefreshError>>;

#[derive(Clone)]
pub struct Refresher(mpsc::Sender<RefreshReply>);

struct Timers {
    next_catalog: Instant,
    next_guide: Option<Instant>,
    guide_backoff: Duration,
}

impl Timers {
    fn next_due(&self) -> Instant {
        self.next_guide
            .map_or(self.next_catalog, |guide| guide.min(self.next_catalog))
    }
}

struct Runner {
    schedule: Schedule,
    store: LineupStore,
    db_write: Mutex<()>,
}

pub struct Schedule {
    catalog_interval: Duration,
    guide_interval: Duration,
    settings: ImportSettings,
    client: reqwest::Client,
}

impl Schedule {
    pub fn from_env() -> Result<Option<Self>> {
        let Some(settings) = ImportSettings::from_env()? else {
            return Ok(None);
        };
        let (catalog_interval, guide_interval) = intervals()?;
        Ok(Some(Self {
            catalog_interval,
            guide_interval,
            settings,
            client: import::client()?,
        }))
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        base_url: &str,
        guide_url: Option<&str>,
        catalog_interval: Duration,
        guide_interval: Duration,
    ) -> Result<Self> {
        Ok(Self {
            catalog_interval,
            guide_interval,
            settings: ImportSettings {
                source: CatalogSource::Xtream {
                    account: Account::new(base_url, "user".into(), "pass".into())?,
                    output: None,
                },
                guide_url: guide_url
                    .map(|url| import::parse_url(url, "XMLTV guide"))
                    .transpose()?,
            },
            client: import::client()?,
        })
    }

    pub fn guide_interval(&self) -> Option<Duration> {
        self.settings
            .guide_url
            .as_ref()
            .map(|_| self.guide_interval)
    }

    pub fn start(
        self,
        store: LineupStore,
        shutdown: CancellationToken,
    ) -> (Refresher, tokio::task::JoinHandle<()>) {
        let (sender, requests) = mpsc::channel(1);
        let runner = Runner {
            schedule: self,
            store,
            db_write: Mutex::new(()),
        };
        let task = tokio::spawn(runner.run(requests, shutdown));
        (Refresher(sender), task)
    }

    async fn refresh_catalog(&self, store: &LineupStore, db_write: &Mutex<()>) -> Result<()> {
        let data_dir = store.data_dir().to_owned();
        match &self.settings.source {
            CatalogSource::M3u(url) => {
                import::import_m3u(&self.client, data_dir, url.clone(), db_write).await
            }
            CatalogSource::Xtream { account, output } => {
                import::import_xtream(&self.client, data_dir, account.clone(), *output, db_write)
                    .await
            }
        }
    }

    async fn refresh_guide(
        &self,
        store: &LineupStore,
        url: Url,
        db_write: &Mutex<()>,
    ) -> Result<(u64, Option<usize>)> {
        let bytes = import::import_guide(
            &self.client,
            store.data_dir().to_owned(),
            url,
            self.guide_interval,
            db_write,
        )
        .await?;
        Ok((bytes, store.refresh_guide().await?))
    }
}

impl Refresher {
    pub async fn refresh(&self) -> std::result::Result<RefreshReport, RefreshError> {
        let (reply, report) = oneshot::channel();
        self.0.try_send(reply).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => RefreshError::InProgress,
            mpsc::error::TrySendError::Closed(_) => RefreshError::Unavailable,
        })?;
        report.await.map_err(|_| RefreshError::Unavailable)?
    }
}

impl Runner {
    async fn run(self, mut requests: mpsc::Receiver<RefreshReply>, shutdown: CancellationToken) {
        let now = Instant::now();
        let mut timers = Timers {
            next_catalog: now,
            next_guide: self.schedule.settings.guide_url.as_ref().map(|_| now),
            guide_backoff: self.schedule.guide_interval,
        };
        loop {
            let reply = tokio::select! {
                biased;
                _ = shutdown.cancelled() => return,
                request = requests.recv() => match request {
                    Some(reply) => Some(reply),
                    None => return,
                },
                _ = tokio::time::sleep_until(timers.next_due()) => None,
            };

            let refresh = self.execute(&mut timers, reply.is_some());
            tokio::pin!(refresh);
            let report = loop {
                tokio::select! {
                    biased;
                    _ = shutdown.cancelled() => return,
                    request = requests.recv() => match request {
                        Some(reply) => { let _ = reply.send(Err(RefreshError::InProgress)); }
                        None => return,
                    },
                    report = &mut refresh => break report,
                }
            };

            if let Some(reply) = reply {
                let _ = reply.send(Ok(report));
            }
        }
    }

    async fn execute(&self, timers: &mut Timers, manual: bool) -> RefreshReport {
        let mut report = RefreshReport::default();
        let now = Instant::now();
        let run_catalog = manual || timers.next_catalog <= now;
        let guide_url = self
            .schedule
            .settings
            .guide_url
            .as_ref()
            .filter(|_| manual || timers.next_guide.is_some_and(|due| due <= now))
            .cloned();

        let catalog_future = async {
            if run_catalog {
                Some(
                    self.schedule
                        .refresh_catalog(&self.store, &self.db_write)
                        .await,
                )
            } else {
                None
            }
        };
        let guide_future = async {
            match guide_url {
                Some(url) => {
                    let started = Instant::now();
                    Some((
                        started,
                        self.schedule
                            .refresh_guide(&self.store, url, &self.db_write)
                            .await,
                    ))
                }
                None => None,
            }
        };

        let (catalog_result, guide_result) = tokio::join!(catalog_future, guide_future);

        if let Some(result) = catalog_result {
            match result {
                Ok(()) => {
                    report.catalog_updated = true;
                    println!("Refreshed the channel catalog");
                    timers.next_catalog = Instant::now() + self.schedule.catalog_interval;
                }
                Err(error) => {
                    eprintln!("Channel catalog refresh failed: {error}");
                    if !manual || timers.next_catalog <= Instant::now() {
                        timers.next_catalog = Instant::now() + self.schedule.catalog_interval;
                    }
                }
            }
        }

        if let Some((started, result)) = guide_result {
            match result {
                Ok((bytes, programs)) => {
                    report.guide_updated = Some(true);
                    let elapsed = started.elapsed().as_secs_f32();
                    if let Some(programs) = programs {
                        println!(
                            "Refreshed the XMLTV guide ({bytes} bytes in {elapsed:.1}s) and published {programs} program listings"
                        );
                    } else {
                        println!("Refreshed the XMLTV guide ({bytes} bytes in {elapsed:.1}s)");
                    }
                    timers.guide_backoff = self.schedule.guide_interval;
                    timers.next_guide = Some(Instant::now() + self.schedule.guide_interval);
                }
                Err(error) => {
                    report.guide_updated = Some(false);
                    eprintln!("XMLTV guide refresh failed: {error}");
                    if let Err(error) = record_guide_failure(&self.store, &self.db_write).await {
                        eprintln!("Could not record the XMLTV guide refresh failure: {error}");
                    }
                    if !manual || timers.next_guide.is_some_and(|due| due <= Instant::now()) {
                        timers.next_guide = Some(Instant::now() + timers.guide_backoff);
                    }
                    if !manual {
                        timers.guide_backoff = timers
                            .guide_backoff
                            .saturating_mul(2)
                            .min(self.schedule.guide_interval.max(Duration::from_secs(3600)));
                    }
                }
            }
        }

        report
    }
}

fn intervals() -> Result<(Duration, Duration)> {
    let read = |name: &'static str| -> Result<Option<Duration>> {
        Ok(optional_env(name)?
            .map(|value| value.parse::<NonZeroU32>())
            .transpose()
            .map_err(|_| format!("{name} must be a positive integer"))?
            .map(|minutes| Duration::from_secs(u64::from(minutes.get()) * 60)))
    };
    let catalog = read("REFRESH_INTERVAL_MINUTES")?.unwrap_or(Duration::from_secs(6 * 3600));
    Ok((
        catalog,
        read("GUIDE_REFRESH_INTERVAL_MINUTES")?.unwrap_or(catalog),
    ))
}

async fn record_guide_failure(store: &LineupStore, db_write: &Mutex<()>) -> Result<()> {
    let path = store.data_dir().to_owned();
    let _guard = db_write.lock().await;
    tokio::task::spawn_blocking(move || {
        catalog::open(&path)?.execute(
            "INSERT INTO state (id, guide_refresh_failed) VALUES (1, 1)
             ON CONFLICT(id) DO UPDATE SET guide_refresh_failed = 1",
            [],
        )?;
        Ok(())
    })
    .await?
}

#[cfg(test)]
#[path = "../tests/refresh.rs"]
mod tests;
