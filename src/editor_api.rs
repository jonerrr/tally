use std::{collections::HashMap, path::Path};

use axum::extract::{Path as RoutePath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use jiff::Timestamp;
use rusqlite::OptionalExtension;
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
        .route("/categories", get(categories))
        .route("/guide-entries", get(guide_entries))
        .route("/event-schedules", post(event_schedules))
        .route("/images/channels/{id}", get(channel_logo))
        .route("/channel-test", post(test_channel))
        .route("/unpublished", put(save_unpublished))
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

#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default)]
    q: String,
    category: Option<String>,
    #[serde(default)]
    offset: u32,
    limit: Option<u32>,
}

async fn catalog(State(app): State<AppState>, Query(query): Query<CatalogQuery>) -> ApiResult {
    database(&app, move |path| {
        catalog::search(
            path,
            &query.q,
            query.category.as_deref(),
            query.offset,
            query.limit.unwrap_or(30).clamp(1, 100),
        )
    })
    .await
}

#[derive(Deserialize)]
struct GuideQuery {
    #[serde(default)]
    q: String,
}

async fn categories(State(app): State<AppState>) -> ApiResult {
    database(&app, catalog::categories).await
}

async fn guide_entries(State(app): State<AppState>, Query(query): Query<GuideQuery>) -> ApiResult {
    database(&app, move |path| catalog::search_guide(path, &query.q)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventScheduleRequest {
    guide_ids: Vec<String>,
}

#[derive(Serialize)]
struct ScheduledEvent {
    start: i64,
    stop: i64,
    title: String,
}

async fn event_schedules(
    State(app): State<AppState>,
    Json(request): Json<EventScheduleRequest>,
) -> ApiResult {
    if request.guide_ids.len() > 512 {
        return Err(api_error(
            UserError("Too many guide IDs requested".into()).into(),
        ));
    }
    let published_at = app.store.guide_updated_at();
    let guide_interval = app.guide_interval;
    database(&app, move |path| {
        let mut connection = catalog::open_read_only(path)?;
        let transaction = connection.transaction()?;
        let (updated_at, failed): (Option<i64>, bool) = transaction
            .query_row(
                "SELECT guide_updated_at, guide_refresh_failed FROM state WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        let now = Timestamp::now().as_second();
        let stale = failed
            || guide_interval.is_some_and(|interval| {
                updated_at.is_some_and(|time| now - time > interval.as_secs() as i64 * 2)
            });
        let mut schedules = HashMap::new();
        {
            let mut lookup = transaction.prepare(
                "SELECT channel.guide_id, program.start, program.stop, program.title
                 FROM guide_channels AS channel
                 LEFT JOIN guide_programmes AS program
                   ON program.guide_id = channel.guide_id AND program.stop > ?2
                 WHERE channel.guide_id = ?1
                 ORDER BY program.start LIMIT 1",
            )?;
            for id in request.guide_ids {
                if schedules.contains_key(&id) {
                    continue;
                }
                let row = lookup
                    .query_row(rusqlite::params![&id, now], |row| {
                        let start: Option<i64> = row.get(1)?;
                        let stop: Option<i64> = row.get(2)?;
                        let title: Option<String> = row.get(3)?;
                        Ok(match (start, stop, title) {
                            (Some(start), Some(stop), Some(title)) => {
                                Some(ScheduledEvent { start, stop, title })
                            }
                            _ => None,
                        })
                    })
                    .optional()?;
                if let Some(program) = row {
                    schedules.insert(id, program);
                }
            }
        }
        transaction.commit()?;
        Ok(json!({
            "guide_updated_at": updated_at,
            "published_updated_at": published_at,
            "stale": stale,
            "schedules": schedules,
        }))
    })
    .await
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

async fn preview_publish(
    State(app): State<AppState>,
    Json(selection): Json<Selection>,
) -> ApiResult {
    database(&app, move |path| publishing::preview(path, selection)).await
}

async fn publish(State(app): State<AppState>, Json(request): Json<PublishRequest>) -> ApiResult {
    let report = app.store.publish(request).await.map_err(api_error)?;
    Ok(Json(report).into_response())
}

async fn channel_logo(State(app): State<AppState>, RoutePath(id): RoutePath<String>) -> Response {
    match app.store.logo_source(id).await {
        Ok(Some((url, provider))) => app.images.fetch(url, provider).await,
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
