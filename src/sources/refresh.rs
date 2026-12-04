use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{
    import,
    xtream::{Account, Output},
};
use crate::lineup::published::LineupStore;
use crate::{Result, catalog, optional_env};

struct ImportSettings {
    account: Account,
    output: Option<Output>,
    guide_url: Option<Url>,
}

impl ImportSettings {
    fn from_env() -> Result<Option<Self>> {
        let base = optional_env("XTREAM_BASE_URL")?;
        let username = optional_env("XTREAM_USERNAME")?;
        let password = optional_env("XTREAM_PASSWORD")?;
        let account = match (base, username, password) {
            (Some(base), Some(username), Some(password)) => {
                Account::new(&base, username, password)?
            }
            (None, None, None) => return Ok(None),
            _ => {
                return Err(
                    "Set XTREAM_BASE_URL, XTREAM_USERNAME, and XTREAM_PASSWORD together".into(),
                );
            }
        };
        let output = optional_env("XTREAM_OUTPUT")?
            .as_deref()
            .map(Output::parse)
            .transpose()?;
        let guide_url = optional_env("XMLTV_URL")?;
        let guide_url = match optional_env("XTREAM_SKIP_XMLTV")?.as_deref() {
            None | Some("0" | "false") => Some(match guide_url {
                Some(url) => import::parse_url(&url, "XMLTV guide")?,
                None => account.guide_url(),
            }),
            Some("1" | "true") => None,
            _ => return Err("XTREAM_SKIP_XMLTV must be true or false".into()),
        };
        Ok(Some(Self {
            account,
            output,
            guide_url,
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

#[derive(Clone)]
pub struct Refresher(Arc<Runner>);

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
    timers: Arc<Mutex<Timers>>,
    db_write: Arc<Mutex<()>>,
    reschedule: Notify,
    shutdown: CancellationToken,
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
                account: Account::new(base_url, "user".into(), "pass".into())?,
                output: None,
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

    pub fn into_refresher(self, store: LineupStore, shutdown: CancellationToken) -> Refresher {
        let now = Instant::now();
        let next_guide = self.settings.guide_url.as_ref().map(|_| now);
        let guide_backoff = self.guide_interval;
        Refresher(Arc::new(Runner {
            schedule: self,
            store,
            timers: Arc::new(Mutex::new(Timers {
                next_catalog: now,
                next_guide,
                guide_backoff,
            })),
            db_write: Arc::new(Mutex::new(())),
            reschedule: Notify::new(),
            shutdown,
        }))
    }

    async fn refresh_catalog(&self, store: &LineupStore, db_write: &Mutex<()>) -> Result<()> {
        import::import_catalog(
            &self.client,
            store.data_dir().to_owned(),
            self.settings.account.clone(),
            self.settings.output,
            db_write,
        )
        .await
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
    pub fn spawn(&self) -> tokio::task::JoinHandle<()> {
        let runner = self.0.clone();
        tokio::spawn(async move { runner.run_schedule().await })
    }

    pub async fn refresh(&self) -> std::result::Result<RefreshReport, RefreshError> {
        if self.0.shutdown.is_cancelled() {
            return Err(RefreshError::Unavailable);
        }
        let Ok(mut guard) = self.0.timers.clone().try_lock_owned() else {
            return Err(RefreshError::InProgress);
        };
        let runner = self.0.clone();
        tokio::spawn(async move {
            let report = tokio::select! {
                biased;
                _ = runner.shutdown.cancelled() => return Err(RefreshError::Unavailable),
                report = runner.execute(&mut guard, true) => report,
            };
            runner.reschedule.notify_one();
            Ok(report)
        })
        .await
        .map_err(|_| RefreshError::Unavailable)?
    }
}

impl Runner {
    async fn run_schedule(&self) {
        while !self.shutdown.is_cancelled() {
            let due = {
                let mut timers = tokio::select! {
                    biased;
                    _ = self.shutdown.cancelled() => return,
                    guard = self.timers.lock() => guard,
                };
                let due = timers.next_due();
                if due <= Instant::now() {
                    tokio::select! {
                        biased;
                        _ = self.shutdown.cancelled() => return,
                        _ = self.execute(&mut timers, false) => {}
                    }
                    timers.next_due()
                } else {
                    due
                }
            };
            tokio::select! {
                biased;
                _ = self.shutdown.cancelled() => return,
                _ = tokio::time::sleep_until(due) => {},
                _ = self.reschedule.notified() => {},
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
                    println!("Refreshed the Xtream catalog");
                    timers.next_catalog = Instant::now() + self.schedule.catalog_interval;
                }
                Err(error) => {
                    eprintln!("Xtream catalog refresh failed: {error}");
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
