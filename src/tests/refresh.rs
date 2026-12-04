use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{RefreshError, RefreshReport, Schedule};
use crate::catalog;
use crate::lineup::published::LineupStore;

struct MockUpstream {
    catalog_fetches: AtomicUsize,
    guide_fetches: AtomicUsize,
    fail_guide: AtomicBool,
    gate_streams: AtomicBool,
    started: Notify,
    release: Notify,
}

impl MockUpstream {
    fn new(fail_guide: bool, gate_streams: bool) -> Arc<Self> {
        Arc::new(Self {
            catalog_fetches: AtomicUsize::new(0),
            guide_fetches: AtomicUsize::new(0),
            fail_guide: AtomicBool::new(fail_guide),
            gate_streams: AtomicBool::new(gate_streams),
            started: Notify::new(),
            release: Notify::new(),
        })
    }
}

async fn start_mock_upstream(state: Arc<MockUpstream>) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route("/player_api.php", get(player_api))
        .route("/xmltv.php", get(xmltv))
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), handle)
}

async fn player_api(
    State(state): State<Arc<MockUpstream>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    match params.get("action").map(String::as_str) {
        None => Json(json!({
            "user_info": {
                "auth": 1,
                "allowed_output_formats": ["ts"]
            }
        }))
        .into_response(),
        Some("get_live_categories") => Json(json!([
            {"category_id": "1", "category_name": "Sports"}
        ]))
        .into_response(),
        Some("get_live_streams") => {
            state.catalog_fetches.fetch_add(1, Ordering::SeqCst);
            if state.gate_streams.load(Ordering::SeqCst) {
                state.started.notify_one();
                state.release.notified().await;
            }
            Json(json!([
                {
                    "stream_id": 101,
                    "category_id": "1",
                    "name": "Sports 1",
                    "epg_channel_id": "sports1"
                }
            ]))
            .into_response()
        }
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}

async fn xmltv(State(state): State<Arc<MockUpstream>>) -> impl IntoResponse {
    state.guide_fetches.fetch_add(1, Ordering::SeqCst);
    if state.fail_guide.load(Ordering::SeqCst) {
        return (StatusCode::INTERNAL_SERVER_ERROR, "upstream error").into_response();
    }
    (
        StatusCode::OK,
        r#"<tv><channel id="sports1"><display-name>Sports 1</display-name></channel><programme channel="sports1" start="20261130000000 +0000"><title>Big Game</title></programme></tv>"#,
    )
        .into_response()
}

#[tokio::test]
async fn manual_refresh_updates_catalog_and_guide_and_rejects_overlap_without_queuing() {
    let directory = tempfile::tempdir().unwrap();
    catalog::init(directory.path()).unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();

    let upstream = MockUpstream::new(false, true);
    let (base_url, server_task) = start_mock_upstream(upstream.clone()).await;
    let guide_url = format!("{base_url}/xmltv.php");
    let schedule = Schedule::for_test(
        &base_url,
        Some(&guide_url),
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    )
    .unwrap();
    let shutdown = CancellationToken::new();
    let refresher = schedule.into_refresher(store, shutdown.clone());

    let first = refresher.clone();
    let first_task = tokio::spawn(async move { first.refresh().await });

    upstream.started.notified().await;
    assert_eq!(refresher.refresh().await, Err(RefreshError::InProgress));
    upstream.release.notify_one();

    assert_eq!(
        first_task.await.unwrap(),
        Ok(RefreshReport {
            catalog_updated: true,
            guide_updated: Some(true),
        })
    );
    assert_eq!(upstream.catalog_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(upstream.guide_fetches.load(Ordering::SeqCst), 1);

    let connection = catalog::open_read_only(directory.path()).unwrap();
    assert!(catalog::catalog_ready(&connection).unwrap());
    let channel_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM source_channels", [], |row| row.get(0))
        .unwrap();
    assert_eq!(channel_count, 1);
    let guide_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM guide_channels", [], |row| row.get(0))
        .unwrap();
    assert_eq!(guide_count, 1);

    shutdown.cancel();
    server_task.abort();
}

#[tokio::test]
async fn manual_refresh_handles_no_guide_partial_failure_backoff_and_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    catalog::init(directory.path()).unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();

    let upstream = MockUpstream::new(true, false);
    let (base_url, server_task) = start_mock_upstream(upstream.clone()).await;

    let no_guide_schedule = Schedule::for_test(
        &base_url,
        None,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    )
    .unwrap();
    let no_guide_shutdown = CancellationToken::new();
    let no_guide_refresher = no_guide_schedule.into_refresher(store.clone(), no_guide_shutdown);
    assert_eq!(
        no_guide_refresher.refresh().await,
        Ok(RefreshReport {
            catalog_updated: true,
            guide_updated: None,
        })
    );

    let guide_url = format!("{base_url}/xmltv.php");
    let guide_interval = Duration::from_secs(600);
    let schedule = Schedule::for_test(
        &base_url,
        Some(&guide_url),
        Duration::from_secs(3600),
        guide_interval,
    )
    .unwrap();
    let shutdown = CancellationToken::new();
    let refresher = schedule.into_refresher(store, shutdown.clone());

    let future_due = Instant::now() + Duration::from_secs(500);
    {
        let mut timers = refresher.0.timers.lock().await;
        timers.next_guide = Some(future_due);
    }

    assert_eq!(
        refresher.refresh().await,
        Ok(RefreshReport {
            catalog_updated: true,
            guide_updated: Some(false),
        })
    );

    {
        let timers = refresher.0.timers.lock().await;
        assert_eq!(timers.guide_backoff, guide_interval);
        assert_eq!(timers.next_guide, Some(future_due));
    }

    let connection = catalog::open_read_only(directory.path()).unwrap();
    let failed: bool = connection
        .query_row(
            "SELECT guide_refresh_failed FROM state WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(failed);

    shutdown.cancel();
    assert_eq!(refresher.refresh().await, Err(RefreshError::Unavailable));
    server_task.abort();
}

#[tokio::test]
async fn scheduled_loop_and_manual_refresh_cooperate_and_stop_on_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    catalog::init(directory.path()).unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();

    let upstream = MockUpstream::new(false, false);
    let (base_url, server_task) = start_mock_upstream(upstream.clone()).await;
    let guide_url = format!("{base_url}/xmltv.php");
    let schedule = Schedule::for_test(
        &base_url,
        Some(&guide_url),
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    )
    .unwrap();
    let shutdown = CancellationToken::new();
    let refresher = schedule.into_refresher(store, shutdown.clone());
    let start = Instant::now();
    let loop_task = refresher.spawn();

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let done = {
                let timers = refresher.0.timers.lock().await;
                timers.next_catalog > start && timers.next_guide.is_some_and(|due| due > start)
            };
            if done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    assert_eq!(upstream.catalog_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(upstream.guide_fetches.load(Ordering::SeqCst), 1);

    assert_eq!(
        refresher.refresh().await,
        Ok(RefreshReport {
            catalog_updated: true,
            guide_updated: Some(true),
        })
    );
    assert_eq!(upstream.catalog_fetches.load(Ordering::SeqCst), 2);
    assert_eq!(upstream.guide_fetches.load(Ordering::SeqCst), 2);

    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(2), loop_task)
        .await
        .unwrap()
        .unwrap();
    server_task.abort();
}
