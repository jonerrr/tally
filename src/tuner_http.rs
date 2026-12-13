use axum::body::{Body, Bytes};
use axum::extract::{Path as RoutePath, Query, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use quick_xml::escape::escape;
use serde::Deserialize;
use serde_json::json;
use tokio_stream::{StreamExt, once};
use tokio_util::io::ReaderStream;

use crate::lineup::{published::Channel, publishing::guide_header};
use crate::server::{AppState, no_published_lineup, store_error};
use crate::stream;

const FRIENDLY_NAME: &str = "Tally";
const MODEL: &str = "HDHR3-CC";
const MANUFACTURER: &str = "Silicondust";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(device))
        .route("/device.xml", get(device))
        .route("/discover.json", get(discover))
        .route("/lineup_status.json", get(lineup_status))
        .route("/lineup.json", get(lineup))
        .route("/lineup.post", post(scan))
        .route("/guide.xml", get(guide))
        .route("/images/channels/{id}", get(channel_logo))
        .route("/stream/{id}", any(stream_by_id))
        .route("/auto/{number}", any(stream_by_number))
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .route("/readyz", get(ready))
}

async fn ready(State(app): State<AppState>) -> StatusCode {
    match app.store.open_guide().await {
        Ok(Some(_)) => StatusCode::NO_CONTENT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

async fn discover(State(app): State<AppState>) -> impl IntoResponse {
    Json(json!({
        "FriendlyName": FRIENDLY_NAME,
        "Manufacturer": MANUFACTURER,
        "ModelNumber": MODEL,
        "FirmwareName": "hdhomerun3_cablecard",
        "FirmwareVersion": "20261130",
        "DeviceID": app.device_id,
        "DeviceAuth": "tally",
        "BaseURL": app.base_url,
        "LineupURL": format!("{}/lineup.json", app.base_url),
        "TunerCount": app.tuner_count,
    }))
}

async fn device(State(app): State<AppState>) -> impl IntoResponse {
    let base_url = escape(&app.base_url);
    let friendly_name = escape(FRIENDLY_NAME);
    xml(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <URLBase>{base_url}</URLBase>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>{friendly_name}</friendlyName>
    <manufacturer>{MANUFACTURER}</manufacturer>
    <modelName>{MODEL}</modelName>
    <modelNumber>{MODEL}</modelNumber>
    <UDN>uuid:{}</UDN>
  </device>
</root>
"#,
        app.device_id,
    ))
}

async fn lineup_status() -> impl IntoResponse {
    Json(json!({
        "ScanInProgress": 0,
        "ScanPossible": 1,
        "Source": "Cable",
        "SourceList": ["Cable"],
    }))
}

#[derive(Deserialize)]
struct Scan {
    scan: String,
}

async fn scan(Query(scan): Query<Scan>) -> StatusCode {
    match scan.scan.as_str() {
        // The lineup is already materialized, so scanning completes immediately.
        "start" | "abort" => StatusCode::OK,
        _ => StatusCode::BAD_REQUEST,
    }
}

async fn lineup(State(app): State<AppState>) -> Response {
    let Some(lineup) = app.store.read().await else {
        return no_published_lineup();
    };
    Json(
        lineup
            .channels
            .iter()
            .map(|channel| {
                json!({
                    "GuideNumber": channel.number,
                    "GuideName": channel.name,
                    "URL": format!("{}/stream/{}", app.base_url, channel.id),
                })
            })
            .collect::<Vec<_>>(),
    )
    .into_response()
}

async fn guide(State(app): State<AppState>) -> Response {
    let (lineup, file) = match app.store.open_guide().await {
        Ok(Some(guide)) => guide,
        Ok(None) => return no_published_lineup(),
        Err(error) => return store_error(error.into()),
    };
    match published_guide(file, &lineup.channels, &app.images.origin).await {
        Ok(response) => response,
        Err(error) => store_error(error),
    }
}

async fn published_guide(
    file: tokio::fs::File,
    channels: &[Channel],
    image_origin: &str,
) -> crate::Result<Response> {
    let size = file.metadata().await?.len();
    let prefix = Bytes::from(guide_header(channels, Some(image_origin))?);
    let suffix = Bytes::from_static(b"</tv>\n");
    let length = u64::try_from(prefix.len())? + size + u64::try_from(suffix.len())?;
    let stream = once(Ok(prefix))
        .chain(ReaderStream::with_capacity(file, 64 * 1024))
        .chain(once(Ok(suffix)));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".into(),
            ),
            (header::CONTENT_LENGTH, length.to_string()),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

async fn channel_logo(State(app): State<AppState>, RoutePath(id): RoutePath<String>) -> Response {
    let Some(lineup) = app.store.read().await else {
        return no_published_lineup();
    };
    let Some(channel) = lineup
        .channels
        .iter()
        .find(|channel| channel.id == id && channel.has_logo)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(source) = lineup.logo_source_id(channel) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match app.store.logo_source(source).await {
        Ok(Some(url)) => {
            let mut response = app.images.fetch(url).await;
            if channel.pool_id.is_some() {
                // The same URL can serve a different team's logo at the next request.
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
            }
            response
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => store_error(error),
    }
}

fn xml(body: String) -> Response {
    (
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        body,
    )
        .into_response()
}

async fn stream_by_id(
    State(app): State<AppState>,
    RoutePath(id): RoutePath<String>,
    method: Method,
) -> Response {
    tune(app, method, |channel| channel.id == id).await
}

async fn stream_by_number(
    State(app): State<AppState>,
    RoutePath(number): RoutePath<String>,
    method: Method,
) -> Response {
    let Some(number) = number.strip_prefix('v') else {
        return unknown_channel();
    };
    tune(app, method, |channel| channel.number == number).await
}

async fn tune(
    app: AppState,
    method: Method,
    matches_channel: impl Fn(&Channel) -> bool,
) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    let Some(lineup) = app.store.read().await else {
        return no_published_lineup();
    };
    let Some(channel) = lineup
        .channels
        .iter()
        .find(|channel| matches_channel(channel))
    else {
        return unknown_channel();
    };
    let Some(source) = lineup.source(channel) else {
        return stream::tune_error(StatusCode::SERVICE_UNAVAILABLE, "806", "No event scheduled");
    };
    match app.store.stream_url(source).await {
        Ok(Some(_)) if method == Method::HEAD => stream::transport_stream(Body::empty()),
        Ok(Some(url)) => app.tuner.tune_upstream(url).await,
        Ok(None) => stream::tune_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "806",
            "Channel is missing from the source catalog",
        ),
        Err(error) => store_error(error),
    }
}

fn unknown_channel() -> Response {
    stream::tune_error(StatusCode::NOT_FOUND, "801", "Unknown channel")
}
