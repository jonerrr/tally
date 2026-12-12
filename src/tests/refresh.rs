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

use super::{
    Account, CatalogSource, ImportSettings, RefreshError, RefreshReport, Runner, Schedule, Timers,
};
use crate::catalog;
use crate::lineup::published::LineupStore;

#[test]
fn xtream_guide_uses_the_base_path_and_encoded_credentials_unless_overridden() {
    let source = || CatalogSource::Xtream {
        account: Account::new(
            "https://provider.test:8443/iptv/",
            "user+1".into(),
            "p&ss=word".into(),
        )
        .unwrap(),
        output: None,
    };
    let settings = ImportSettings::new(source(), None).unwrap();
    assert_eq!(
        settings.guide_url.unwrap().as_str(),
        "https://provider.test:8443/iptv/xmltv.php?username=user%2B1&password=p%26ss%3Dword"
    );
    let custom = "https://guide.test/listings.xml?token=abc";
    let settings = ImportSettings::new(source(), Some(custom)).unwrap();
    assert_eq!(settings.guide_url.unwrap().as_str(), custom);
    assert!(ImportSettings::new(source(), Some("invalid")).is_err());
}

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
        .route(
            "/channels.m3u",
            get(|| async { "#EXTM3U\n#EXTINF:-1,Sports\n/live.ts\n" }),
        )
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
    let schedule = Schedule::for_test(
        &base_url,
        None,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    )
    .unwrap();
    let shutdown = CancellationToken::new();
    let (refresher, worker) = schedule.start(store, shutdown.clone());
    let (first_report, ()) = tokio::join!(biased; refresher.refresh(), async {
        upstream.started.notified().await;
        assert_eq!(refresher.refresh().await, Err(RefreshError::InProgress));
        upstream.release.notify_one();
    });

    assert_eq!(
        first_report,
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
    worker.await.unwrap();
    server_task.abort();
}

#[tokio::test]
async fn manual_refresh_handles_no_guide_partial_failure_backoff_and_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    catalog::init(directory.path()).unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();

    let upstream = MockUpstream::new(true, false);
    let (base_url, server_task) = start_mock_upstream(upstream.clone()).await;

    let playlist = url::Url::parse(&format!("{base_url}/channels.m3u")).unwrap();
    let no_guide_schedule = Schedule {
        settings: ImportSettings::new(CatalogSource::M3u(playlist), None).unwrap(),
        catalog_interval: Duration::from_secs(3600),
        guide_interval: Duration::from_secs(3600),
        client: super::import::client().unwrap(),
    };
    let no_guide_shutdown = CancellationToken::new();
    let (no_guide_refresher, no_guide_worker) =
        no_guide_schedule.start(store.clone(), no_guide_shutdown.clone());
    assert_eq!(
        no_guide_refresher.refresh().await,
        Ok(RefreshReport {
            catalog_updated: true,
            guide_updated: None,
        })
    );
    no_guide_shutdown.cancel();
    no_guide_worker.await.unwrap();
    assert_eq!(
        no_guide_refresher.refresh().await,
        Err(RefreshError::Unavailable)
    );

    let guide_interval = Duration::from_secs(600);
    let schedule =
        Schedule::for_test(&base_url, None, Duration::from_secs(3600), guide_interval).unwrap();
    let future_due = Instant::now() + Duration::from_secs(500);
    let mut timers = Timers {
        next_catalog: Instant::now(),
        next_guide: Some(future_due),
        guide_backoff: guide_interval,
    };
    let runner = Runner {
        schedule,
        store,
        db_write: tokio::sync::Mutex::new(()),
    };

    assert_eq!(
        runner.execute(&mut timers, true).await,
        RefreshReport {
            catalog_updated: true,
            guide_updated: Some(false),
        }
    );

    assert_eq!(timers.guide_backoff, guide_interval);
    assert_eq!(timers.next_guide, Some(future_due));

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
    let (refresher, loop_task) = schedule.start(store, shutdown.clone());

    let report = tokio::time::timeout(Duration::from_secs(5), async {
        let connection = catalog::open_read_only(directory.path()).unwrap();
        while !catalog::catalog_ready(&connection).unwrap() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        loop {
            match refresher.refresh().await {
                Err(RefreshError::InProgress) => {
                    tokio::time::sleep(Duration::from_millis(10)).await
                }
                result => break result,
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(
        report,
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

#[tokio::test]
async fn m3u_refresh_imports_relative_streams_matches_xmltv_and_preserves_the_last_good_catalog() {
    use axum::response::Redirect;
    use std::io::Write;

    let upstream = MockUpstream::new(false, false);
    let app = Router::new()
        .route("/catalog/channels.m3u", get(|State(state): State<Arc<MockUpstream>>| async move {
            let fetch = state.catalog_fetches.fetch_add(1, Ordering::SeqCst);
            if fetch > 1 {
                return b"#EXTM3U\n#EXTINF:-1,Truncated\n#EXTINF:-1,Other\n/other.ts".to_vec();
            }
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            write!(gzip, "#EXTM3U\n#EXTINF:-1 tvg-id=\"sports1\" group-title=\"Sports\" tvg-logo=\"logo.png\",Match feed\nlive.m3u8?token=secret{fetch}\n#EXTINF:-1,Duplicate URL\nlive.m3u8?token=secret{fetch}").unwrap();
            gzip.finish().unwrap()
        }))
        .route("/xmltv.php", get(xmltv))
        .with_state(upstream);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let playlist = format!("http://{}/get.php", redirect_listener.local_addr().unwrap());
    let target = base.join("catalog/channels.m3u").unwrap();
    let redirect = Router::new().route(
        "/get.php",
        get(move || {
            let target = target.clone();
            async move { Redirect::temporary(target.as_str()) }
        }),
    );
    let redirect_task =
        tokio::spawn(async move { axum::serve(redirect_listener, redirect).await.unwrap() });
    let schedule = Schedule {
        settings: ImportSettings::new(
            CatalogSource::M3u(url::Url::parse(&playlist).unwrap()),
            Some(base.join("xmltv.php").unwrap().as_str()),
        )
        .unwrap(),
        catalog_interval: Duration::from_secs(3600),
        guide_interval: Duration::from_secs(3600),
        client: super::import::client().unwrap(),
    };
    let data = tempfile::tempdir().unwrap();
    catalog::init(data.path()).unwrap();
    let store = LineupStore::open(data.path().to_owned()).unwrap();
    let shutdown = CancellationToken::new();
    let (refresher, worker) = schedule.start(store.clone(), shutdown.clone());
    let report = refresher.refresh().await.unwrap();
    assert!(report.catalog_updated);
    assert_eq!(report.guide_updated, Some(true));
    let page =
        || serde_json::to_value(catalog::search(data.path(), "", None, 0, 10).unwrap()).unwrap();
    let first = page();
    assert_eq!(first["total"], 1);
    let channel = &first["channels"][0];
    assert_eq!(channel["guide_name"], "Sports 1");
    assert_eq!(channel["category"], "Sports");
    assert_eq!(channel["name"], "Match feed");
    assert!(!first.to_string().contains("secret"));
    let id = channel["id"].as_str().unwrap().to_owned();
    assert_eq!(
        store.stream_url(id.clone()).await.unwrap().unwrap(),
        base.join("catalog/live.m3u8?token=secret0").unwrap()
    );
    assert_eq!(
        store.logo_source(id.clone()).await.unwrap().unwrap(),
        base.join("catalog/logo.png").unwrap()
    );
    assert!(refresher.refresh().await.unwrap().catalog_updated);
    assert_eq!(page(), first);
    assert_eq!(
        store.stream_url(id).await.unwrap().unwrap(),
        base.join("catalog/live.m3u8?token=secret1").unwrap()
    );
    assert!(!refresher.refresh().await.unwrap().catalog_updated);
    assert_eq!(page(), first);
    shutdown.cancel();
    worker.await.unwrap();
    redirect_task.abort();
    task.abort();
}
