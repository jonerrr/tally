use std::io::Write;
use std::path::Path;

use axum::extract::{Path as RoutePath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use flate2::{Compression, write::GzEncoder};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::catalog;
use crate::lineup::published::PublishRequest;
use crate::lineup::publishing;
use crate::lineup::unpublished::{self, Selection};
use crate::server::{AppState, no_published_lineup};
use crate::sources::refresh::RefreshError;
use crate::{PublishConflict, UserError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/editor", get(editor))
        .route("/lineup", get(published_lineup))
        .route("/refresh", post(refresh))
        .route("/catalog", get(catalog))
        .route("/guide-entries", get(guide_entries))
        .route("/images/channels/{id}", get(channel_logo))
        .route("/channel-test", post(test_channel))
        .route("/unpublished", put(save_unpublished))
        .route("/pool-titles", post(pool_titles))
        .route("/publish-preview", post(preview_publish))
        .route("/publish", post(publish))
}

type ApiResult = Result<Response, ApiError>;

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn api_error(error: Box<dyn std::error::Error + Send + Sync>) -> ApiError {
    if error.is::<PublishConflict>() {
        ApiError(StatusCode::CONFLICT, error.to_string())
    } else if error.is::<UserError>() {
        ApiError(StatusCode::UNPROCESSABLE_ENTITY, error.to_string())
    } else {
        eprintln!("Editor API error: {error}");
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not complete the request".into(),
        )
    }
}

async fn database<T, F>(app: &AppState, operation: F) -> ApiResult
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Path) -> crate::Result<T> + Send + 'static,
{
    let path = app.store.data_dir().to_owned();
    let result = tokio::task::spawn_blocking(move || operation(&path))
        .await
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    result
        .map(|value| Json(value).into_response())
        .map_err(api_error)
}

async fn editor(State(app): State<AppState>) -> ApiResult {
    let refresh_available = app.refresh.is_some();
    let tuner_url = app.base_url.clone();
    let has_publication = app.store.read().await.is_some();
    database(&app, move |path| {
        let mut connection = catalog::open_read_only(path)?;
        let transaction = connection.transaction()?;
        let catalog_ready = catalog::catalog_ready(&transaction)?;
        let unpublished = unpublished::load(&transaction)?;
        let draft = unpublished::current_selection(&transaction)?;
        transaction.commit()?;
        Ok(json!({
            "refresh_available": refresh_available,
            "tuner_url": tuner_url,
            "catalog_ready": catalog_ready,
            "unpublished": unpublished,
            "draft": draft,
            "has_publication": has_publication,
        }))
    })
    .await
}

async fn refresh(State(app): State<AppState>) -> ApiResult {
    let refresher = app.refresh.ok_or_else(|| {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Source refresh is not configured.".into(),
        )
    })?;
    let report = refresher.refresh().await.map_err(|error| match error {
        RefreshError::InProgress => ApiError(
            StatusCode::CONFLICT,
            "A refresh is already in progress.".into(),
        ),
        RefreshError::Unavailable => ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "The refresh worker is unavailable.".into(),
        ),
    })?;
    Ok(Json(report).into_response())
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|entry| {
            let mut parts = entry.split(';').map(str::trim);
            let Some(encoding) = parts.next() else {
                return false;
            };
            if !encoding.eq_ignore_ascii_case("gzip") && !encoding.eq_ignore_ascii_case("x-gzip") {
                return false;
            }
            !parts.any(|param| {
                param
                    .strip_prefix("q=")
                    .or_else(|| param.strip_prefix("Q="))
                    .and_then(|q| q.trim().parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            })
        })
}

async fn catalog(State(app): State<AppState>, headers: HeaderMap) -> ApiResult {
    let compress = accepts_gzip(&headers);
    let path = app.store.data_dir().to_owned();
    let body = tokio::task::spawn_blocking(move || -> crate::Result<Vec<u8>> {
        let channels = catalog::list(&path)?;
        let json = serde_json::to_vec(&channels)?;
        if !compress {
            return Ok(json);
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&json)?;
        Ok(encoder.finish()?)
    })
    .await
    .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
    .map_err(api_error)?;

    let mut response = (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::VARY, "Accept-Encoding"),
        ],
        body,
    )
        .into_response();
    if compress {
        response.headers_mut().insert(
            header::CONTENT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );
    }
    Ok(response)
}

#[derive(Deserialize)]
struct GuideQuery {
    #[serde(default)]
    q: String,
}

async fn guide_entries(State(app): State<AppState>, Query(query): Query<GuideQuery>) -> ApiResult {
    database(&app, move |path| catalog::search_guide(path, &query.q)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelTestRequest {
    id: String,
}

async fn test_channel(
    State(app): State<AppState>,
    Json(request): Json<ChannelTestRequest>,
) -> ApiResult {
    let url = app
        .store
        .stream_url(request.id)
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Could not look up the channel".into(),
            )
        })?
        .ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "No stream is available for this channel".into(),
            )
        })?;
    let test = app
        .tuner
        .test_channel(url)
        .await
        .map_err(|(status, detail)| ApiError(status, detail))?;
    Ok(Json(test).into_response())
}

async fn save_unpublished(
    State(app): State<AppState>,
    Json(selection): Json<Selection>,
) -> ApiResult {
    database(&app, move |path| unpublished::save(path, selection)).await
}

async fn pool_titles(
    State(app): State<AppState>,
    Json(query): Json<publishing::TitleQuery>,
) -> ApiResult {
    database(&app, move |path| publishing::pool_titles(path, query)).await
}

async fn preview_publish(
    State(app): State<AppState>,
    Json(selection): Json<Selection>,
) -> ApiResult {
    let previous = app.store.read().await;
    database(&app, move |path| {
        publishing::preview(path, selection, previous)
    })
    .await
}

async fn publish(State(app): State<AppState>, Json(request): Json<PublishRequest>) -> ApiResult {
    let report = app.store.publish(request).await.map_err(api_error)?;
    Ok(Json(report).into_response())
}

async fn channel_logo(State(app): State<AppState>, RoutePath(id): RoutePath<String>) -> Response {
    match app.store.logo_source(id).await {
        Ok(Some(url)) => app.images.fetch(url).await,
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => api_error(error).into_response(),
    }
}

async fn published_lineup(State(app): State<AppState>) -> Response {
    let Some(lineup) = app.store.read().await else {
        return no_published_lineup();
    };
    Json(&*lineup).into_response()
}
