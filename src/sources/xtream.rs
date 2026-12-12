use std::collections::HashMap;
use std::io::Read;

use serde::Deserialize;
use url::Url;

#[derive(Clone)]
pub struct Account {
    base: Url,
    username: String,
    password: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Ts,
    Hls,
}

impl Output {
    pub fn parse(value: &str) -> crate::Result<Self> {
        match value {
            "ts" => Ok(Self::Ts),
            "m3u8" => Ok(Self::Hls),
            _ => Err("XTREAM_OUTPUT must be ts or m3u8".into()),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Ts => "ts",
            Self::Hls => "m3u8",
        }
    }
}

impl Account {
    pub fn new(base: &str, username: String, password: String) -> crate::Result<Self> {
        let base = super::import::parse_url(base, "Xtream base")?;
        if !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path().trim_end_matches('/').ends_with(".php")
        {
            return Err(
                "XTREAM_BASE_URL must be the server base, including any path prefix".into(),
            );
        }
        if username.is_empty()
            || password.is_empty()
            || matches!(username.as_str(), "." | "..")
            || matches!(password.as_str(), "." | "..")
        {
            return Err(
                "XTREAM_USERNAME and XTREAM_PASSWORD must be usable as stream URL path segments"
                    .into(),
            );
        }
        Ok(Self {
            base,
            username,
            password,
        })
    }

    pub fn api_url(&self, action: Option<&str>) -> Url {
        let mut url = self.credentialed_url("player_api.php");
        if let Some(action) = action {
            url.query_pairs_mut().append_pair("action", action);
        }
        url
    }

    pub fn guide_url(&self) -> Url {
        self.credentialed_url("xmltv.php")
    }

    fn credentialed_url(&self, endpoint: &str) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP(S) base URL")
            .pop_if_empty()
            .push(endpoint);
        url.query_pairs_mut()
            .append_pair("username", &self.username)
            .append_pair("password", &self.password);
        url
    }

    fn stream_url(&self, id: &str, output: Output) -> String {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP(S) base URL")
            .pop_if_empty()
            .extend([
                "live",
                &self.username,
                &self.password,
                &format!("{id}.{}", output.extension()),
            ]);
        url.into()
    }

    fn logo_url(&self, value: &str) -> Option<String> {
        if value.trim().is_empty() {
            return None;
        }
        let mut base = self.api_url(None);
        base.set_query(None);
        let url = base.join(value).ok()?;
        matches!(url.scheme(), "http" | "https").then(|| url.into())
    }
}

#[derive(Deserialize)]
pub struct Login {
    user_info: UserInfo,
}

#[derive(Deserialize)]
struct UserInfo {
    auth: serde_json::Value,
    allowed_output_formats: Option<Vec<String>>,
}

impl Login {
    pub fn output(self, choice: Option<Output>) -> crate::Result<Output> {
        let auth = &self.user_info.auth;
        if auth.as_u64() != Some(1) && auth.as_str() != Some("1") && auth.as_bool() != Some(true) {
            return Err("The Xtream server rejected the account credentials".into());
        }
        let formats = self.user_info.allowed_output_formats.unwrap_or_default();
        if formats.is_empty() {
            return Ok(choice.unwrap_or(Output::Ts));
        }
        let supports = |output: Output| {
            formats
                .iter()
                .any(|value| value.eq_ignore_ascii_case(output.extension()))
        };
        if let Some(choice) = choice {
            return supports(choice).then_some(choice).ok_or_else(|| {
                format!(
                    "The Xtream account does not offer {} as an output format",
                    choice.extension()
                )
                .into()
            });
        }
        [Output::Ts, Output::Hls]
            .into_iter()
            .find(|output| supports(*output))
            .ok_or_else(|| "The Xtream account offers neither MPEG-TS nor HLS".into())
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
    String(String),
    Number(u64),
}

impl Id {
    fn normalized(self) -> Option<String> {
        let id = match self {
            Self::String(value) => value.trim().parse::<u64>().ok()?,
            Self::Number(value) => value,
        };
        Some(id.to_string())
    }
}

#[derive(Deserialize)]
pub struct Category {
    category_id: Id,
    category_name: String,
}

pub fn category_names(rows: Vec<Category>) -> HashMap<String, String> {
    rows.into_iter()
        .filter_map(|row| Some((row.category_id.normalized()?, row.category_name)))
        .collect()
}

#[derive(Deserialize)]
struct Stream {
    stream_id: Option<Id>,
    name: Option<String>,
    category_id: Option<Id>,
    stream_icon: Option<String>,
    epg_channel_id: Option<String>,
}

pub fn parse_streams<R: Read>(
    input: R,
    account: &Account,
    output: Output,
    categories: &HashMap<String, String>,
) -> crate::Result<Vec<super::Channel>> {
    let rows: Vec<Option<Stream>> = serde_json::from_reader(input).map_err(|error| {
        format!(
            "Invalid Xtream live stream response near line {}",
            error.line()
        )
    })?;
    Ok(rows
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let stream_id = row
                .stream_id
                .and_then(Id::normalized)
                .filter(|id| id != "0")?;
            let name = row
                .name
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())?;
            Some(super::Channel {
                stream_url: account.stream_url(&stream_id, output),
                id: stream_id,
                name,
                group: row
                    .category_id
                    .and_then(Id::normalized)
                    .and_then(|id| categories.get(&id).cloned())
                    .unwrap_or_default(),
                epg_id: row.epg_channel_id.unwrap_or_default().trim().to_owned(),
                logo: row
                    .stream_icon
                    .as_deref()
                    .and_then(|value| account.logo_url(value)),
            })
        })
        .collect())
}
