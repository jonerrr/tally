use std::num::NonZeroU32;
use std::time::Duration;

use url::Url;

use super::{
    import,
    xtream::{Account, Output},
};
use crate::lineup::published::LineupStore;
use crate::{Result, optional_env};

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
    interval: Duration,
    settings: ImportSettings,
    client: reqwest::Client,
}

impl Schedule {
    pub fn from_env() -> Result<Option<Self>> {
        let Some(settings) = ImportSettings::from_env()? else {
            return Ok(None);
        };
        let interval = optional_env("REFRESH_INTERVAL_MINUTES")?
            .map(|value| value.parse::<NonZeroU32>())
            .transpose()
            .map_err(|_| "REFRESH_INTERVAL_MINUTES must be a positive integer")?
            .map_or(360, NonZeroU32::get);
        Ok(Some(Self {
            interval: Duration::from_secs(u64::from(interval) * 60),
            settings,
            client: import::client()?,
        }))
    }

    pub async fn run(self, store: LineupStore) {
        loop {
            match self.refresh_catalog(&store).await {
                Ok(()) => println!("Refreshed the Xtream catalog"),
                Err(error) => eprintln!("Xtream catalog refresh failed: {error}"),
            }
            if let Some(url) = &self.settings.guide_url {
                match self.refresh_guide(&store, url.clone()).await {
                    Ok(Some(programs)) => {
                        println!(
                            "Refreshed the XMLTV guide and published {programs} program listings"
                        );
                    }
                    Ok(None) => println!("Refreshed the XMLTV guide"),
                    Err(error) => eprintln!("XMLTV guide refresh failed: {error}"),
                }
            }
            tokio::time::sleep(self.interval).await;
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

    async fn refresh_guide(&self, store: &LineupStore, url: Url) -> Result<Option<usize>> {
        import::import_guide(&self.client, store.data_dir().to_owned(), url).await?;
        store.refresh_guide().await
    }
}
