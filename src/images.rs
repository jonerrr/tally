use std::sync::Arc;
use std::time::Duration;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::sync::Semaphore;
use url::{Origin, Url};

const MAX_IMAGE_SIZE: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;

pub fn logo_url(origin: &str, channel_id: &str) -> String {
    let id = utf8_percent_encode(channel_id, NON_ALPHANUMERIC);
    format!("{origin}/images/channels/{id}")
}

#[derive(Clone)]
pub struct Images {
    pub origin: String,
    client: reqwest::Client,
    slots: Arc<Semaphore>,
    allowed_origins: Arc<[String]>,
}

impl Images {
    pub fn new(origin: String, allowed_origins: Vec<String>) -> crate::Result<Self> {
        Ok(Self {
            origin,
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            slots: Arc::new(Semaphore::new(8)),
            allowed_origins: allowed_origins.into(),
        })
    }

    pub async fn fetch(&self, url: Url, provider: Origin) -> Response {
        let Ok(_slot) = self.slots.acquire().await else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let fetched = tokio::time::timeout(Duration::from_secs(8), self.download(url, provider));
        match fetched.await {
            Ok(response) => response,
            Err(_) => StatusCode::BAD_GATEWAY.into_response(),
        }
    }

    async fn download(&self, url: Url, provider: Origin) -> Response {
        let mut response = match self.open(url, provider).await {
            Ok(response) => response,
            Err(status) => return status.into_response(),
        };
        let Some(content_type) = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|content_type| content_type.to_str().ok())
            .and_then(|content_type| image_type(content_type.split(';').next()?.trim()))
        else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        if response
            .content_length()
            .is_some_and(|size| size > MAX_IMAGE_SIZE as u64)
        {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let mut image = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if chunk.len() <= MAX_IMAGE_SIZE - image.len() => {
                    image.extend_from_slice(&chunk);
                }
                Ok(None) if !image.is_empty() => break,
                _ => return StatusCode::BAD_GATEWAY.into_response(),
            }
        }

        (
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "public, max-age=3600"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; sandbox",
                ),
            ],
            image,
        )
            .into_response()
    }

    async fn open(&self, mut url: Url, provider: Origin) -> Result<reqwest::Response, StatusCode> {
        for hop in 0..=MAX_REDIRECTS {
            if !logo_allowed(&url, &provider, &self.allowed_origins) {
                return Err(StatusCode::NOT_FOUND);
            }
            let response = self
                .client
                .get(url.clone())
                .send()
                .await
                .map_err(|_| StatusCode::BAD_GATEWAY)?;
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }
            if status == StatusCode::NOT_FOUND {
                return Err(status);
            }
            if !status.is_redirection() || hop == MAX_REDIRECTS {
                break;
            }
            url = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .ok_or(StatusCode::BAD_GATEWAY)?;
        }
        Err(StatusCode::BAD_GATEWAY)
    }
}

fn logo_allowed(url: &Url, provider: &Origin, allowed_origins: &[String]) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && (&url.origin() == provider
            || allowed_origins.contains(&url.origin().ascii_serialization()))
}

fn image_type(content_type: &str) -> Option<&'static str> {
    [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "image/avif",
    ]
    .into_iter()
    .find(|allowed| content_type.eq_ignore_ascii_case(allowed))
}

#[cfg(test)]
#[path = "tests/images.rs"]
mod tests;
