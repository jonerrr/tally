use std::num::NonZeroU32;
use std::time::Duration;

use tokio::time::Instant;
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

    pub fn guide_interval(&self) -> Option<Duration> {
        self.settings
            .guide_url
            .as_ref()
            .map(|_| self.guide_interval)
    }

    pub async fn run(self, store: LineupStore) {
        let mut next_catalog = Instant::now();
        let mut next_guide = self.settings.guide_url.as_ref().map(|_| next_catalog);
        let mut guide_backoff = self.guide_interval;
        loop {
            let now = Instant::now();
            if next_catalog <= now {
                match self.refresh_catalog(&store).await {
                    Ok(()) => println!("Refreshed the Xtream catalog"),
                    Err(error) => eprintln!("Xtream catalog refresh failed: {error}"),
                }
                next_catalog = Instant::now() + self.catalog_interval;
            }
            if let Some(url) = &self.settings.guide_url
                && next_guide.is_some_and(|due| due <= Instant::now())
            {
                let started = Instant::now();
                match self.refresh_guide(&store, url.clone()).await {
                    Ok((bytes, programs)) => {
                        let elapsed = started.elapsed().as_secs_f32();
                        if let Some(programs) = programs {
                            println!(
                                "Refreshed the XMLTV guide ({bytes} bytes in {elapsed:.1}s) and published {programs} program listings"
                            );
                        } else {
                            println!("Refreshed the XMLTV guide ({bytes} bytes in {elapsed:.1}s)");
                        }
                        guide_backoff = self.guide_interval;
                        next_guide = Some(Instant::now() + self.guide_interval);
                    }
                    Err(error) => {
                        eprintln!("XMLTV guide refresh failed: {error}");
                        if let Err(error) = record_guide_failure(&store).await {
                            eprintln!("Could not record the XMLTV guide refresh failure: {error}");
                        }
                        next_guide = Some(Instant::now() + guide_backoff);
                        guide_backoff = guide_backoff
                            .saturating_mul(2)
                            .min(self.guide_interval.max(Duration::from_secs(3600)));
                    }
                }
            }
            tokio::time::sleep_until(
                next_guide.map_or(next_catalog, |guide| guide.min(next_catalog)),
            )
            .await;
        }
    }

    async fn refresh_catalog(&self, store: &LineupStore) -> Result<()> {
        import::import_catalog(
            &self.client,
            store.data_dir().to_owned(),
            self.settings.account.clone(),
            self.settings.output,
        )
        .await
    }

    async fn refresh_guide(&self, store: &LineupStore, url: Url) -> Result<(u64, Option<usize>)> {
        let bytes = import::import_guide(
            &self.client,
            store.data_dir().to_owned(),
            url,
            self.guide_interval,
        )
        .await?;
        Ok((bytes, store.refresh_guide().await?))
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

async fn record_guide_failure(store: &LineupStore) -> Result<()> {
    let path = store.data_dir().to_owned();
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
