use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::{Router, response::Response};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::lineup::published::LineupStore;
use crate::server::{self, AppState};
use crate::stream::Tuner;

#[tokio::test]
async fn tuner_and_editor_serve_separate_routes() {
    let directory = tempfile::tempdir().unwrap();
    crate::catalog::init(directory.path()).unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();
    let frontend = directory.path().join("frontend");
    std::fs::create_dir_all(frontend.join("_app")).unwrap();
    std::fs::write(frontend.join("index.html"), "editor").unwrap();
    std::fs::write(frontend.join("_app/entry.js"), "// entry").unwrap();
    let state = AppState {
        device_id: store.device_id().unwrap(),
        store,
        tuner: Tuner::new("ffmpeg".into(), 1).unwrap(),
        base_url: "http://tuner.example:5004".into(),
        images: crate::images::Images::new("http://tuner.example:5004".into()).unwrap(),
        tuner_count: 1,
        refresh: None,
    };
    let tuner = server::tuner_router(state.clone());
    let web = server::editor_router(state, &frontend);

    let tuner_root = request(&tuner, "GET", "/").await;
    assert_eq!(
        tuner_root.headers()[header::CONTENT_TYPE],
        "application/xml; charset=utf-8"
    );
    assert!(
        read_text(tuner_root)
            .await
            .contains("<URLBase>http://tuner.example:5004</URLBase>")
    );
    assert_eq!(read_text(request(&web, "GET", "/").await).await, "editor");
    for path in ["/_app/entry.js", "/api/lineup"] {
        assert_eq!(
            request(&tuner, "GET", path).await.status(),
            StatusCode::NOT_FOUND
        );
        let response = request(&web, "GET", path).await;
        let expected = if path == "/api/lineup" {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::OK
        };
        assert_eq!(response.status(), expected);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    assert_eq!(
        request(&tuner, "POST", "/api/unpublished").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&web, "POST", "/api/refresh").await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        request(&tuner, "POST", "/api/refresh").await.status(),
        StatusCode::NOT_FOUND
    );
    let empty = request_json(&web, "/api/editor").await;
    assert_eq!(
        empty,
        json!({
            "tuner_url": "http://tuner.example:5004",
            "refresh_available": false,
            "catalog_ready": false,
            "unpublished": [],
            "has_publication": false,
            "draft": {"groups": []}
        })
    );
    for path in ["/discover.json", "/device.xml", "/healthz"] {
        assert!(request(&tuner, "GET", path).await.status().is_success());
    }
    for path in [
        "/discover.json",
        "/device.xml",
        "/healthz",
        "/lineup.json",
        "/guide.xml",
        "/readyz",
        "/images/channels/test",
        "/stream/test",
        "/auto/v1",
    ] {
        assert_eq!(
            request(&web, "GET", path).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    for path in ["/lineup.json", "/guide.xml", "/readyz"] {
        assert_eq!(
            request(&tuner, "GET", path).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}

#[tokio::test]
async fn saves_one_unpublished_lineup_and_updates_the_tuner_only_after_publishing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let db = crate::catalog::init(path).unwrap();
    let revision = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO state (id, catalog_imported, guide_revision) VALUES (1, 1, ?1)",
        [&revision],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO source_channels VALUES
           ('one',1,'Exact News','News','exact news','', NULL, 'https://provider.test/private'),
           ('two',2,'Regional News','News','regional news','', 'https://provider.test/logo.png', 'https://provider.test/private'),
           ('three',3,'Sports','Sports','sports','', NULL, 'https://provider.test/private');
         INSERT INTO guide_channels VALUES
           ('news','Exact News','exact news','news'), ('east','Regional News','regional news','east'),
           ('west','Regional News','regional news','west');"
    ).unwrap();
    std::fs::create_dir(path.join("guides")).unwrap();
    std::fs::write(
        path.join("guides").join(format!("{revision}.xmltv")),
        r#"<tv><channel id="news"><display-name>Exact News</display-name></channel>
        <programme channel="news" start="20261130000000 +0000"><title>Evening News</title></programme></tv>"#,
    ).unwrap();
    let store = LineupStore::open(path.to_owned()).unwrap();
    let state = AppState {
        device_id: store.device_id().unwrap(),
        store: store.clone(),
        tuner: Tuner::new("ffmpeg".into(), 1).unwrap(),
        base_url: "http://tuner.example:5004".into(),
        images: crate::images::Images::new("http://tuner.example".into()).unwrap(),
        tuner_count: 1,
        refresh: None,
    };
    let app = server::editor_router(state.clone(), &path.join("frontend"));
    let tuner = server::tuner_router(state);

    let catalog = request_json(&app, "/api/catalog").await;
    let catalog_rows = catalog.as_array().unwrap();
    assert_eq!(catalog_rows.len(), 3);
    assert_eq!(catalog_rows[1]["id"], "two");
    assert_eq!(catalog_rows[1]["guide_ambiguous"], true);
    assert_eq!(catalog_rows[1]["has_logo"], true);
    assert!(!catalog.to_string().contains("private"));

    let gzip_response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/catalog")
                .header(header::HOST, "different.example")
                .header(header::ACCEPT_ENCODING, "gzip, deflate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gzip_response.status(), StatusCode::OK);
    assert_eq!(gzip_response.headers()[header::CONTENT_ENCODING], "gzip");
    assert_eq!(gzip_response.headers()[header::VARY], "Accept-Encoding");
    let compressed = to_bytes(gzip_response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
    let mut decompressed = String::new();
    std::io::Read::read_to_string(&mut decoder, &mut decompressed).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&decompressed).unwrap(),
        catalog
    );
    let guide_options = request_json(&app, "/api/guide-entries?q=regional").await;
    assert_eq!(guide_options.as_array().unwrap().len(), 2);

    assert_eq!(
        request(&app, "GET", "/api/images/channels/one")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "GET", "/api/images/channels/missing")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );

    let unpublished = "/api/unpublished";
    let publish = "/api/publish";
    let save = |second_start: u32| {
        json!({
            "groups": [
                {
                    "id": "g-one",
                    "name": "News One",
                    "start_number": 101,
                    "entries": [
                        {"id":"one"}
                    ]
                },
                {
                    "id": "g-two",
                    "name": "News Two",
                    "start_number": second_start,
                    "entries": [
                        {"id":"two","guide_id":"west","category":"News"}
                    ]
                }
            ]
        })
    };
    let first = mutation(&app, "PUT", unpublished, save(102)).await;
    let first: Value = serde_json::from_str(&read_text(first).await).unwrap();
    assert_eq!(first[0]["entries"][0]["guide_id"], "news");
    assert_eq!(first[0]["entries"][0]["guide_override"], Value::Null);
    assert_eq!(first[1]["entries"][0]["guide_override"], "west");
    assert_eq!(first[1]["entries"][0]["has_logo"], true);

    let invalid = mutation(
        &app,
        "PUT",
        unpublished,
        json!({ "groups": [{"id": "g1", "name": "Bad", "start_number": 0, "entries": [{"id": "one"}]}] }),
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let bad_category = mutation(
        &app,
        "PUT",
        unpublished,
        json!({ "groups": [{"id": "g1", "name": "Bad", "start_number": 101, "entries": [{"id": "one", "category": "Custom"}]}] }),
    )
    .await;
    assert_eq!(bad_category.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let second = mutation(&app, "PUT", unpublished, save(114)).await;
    assert_eq!(second.status(), StatusCode::OK);
    let accepted = mutation(&app, "POST", publish, review(&app, save(114)).await).await;
    assert_eq!(accepted.status(), StatusCode::OK);
    let report: Value = serde_json::from_str(&read_text(accepted).await).unwrap();
    assert_eq!(report["programs"], 1);
    assert_eq!(report["channels_with_programs"], 1);
    let editor_lineup = request_json(&app, "/api/lineup").await;
    assert_eq!(editor_lineup["channels"][1]["category"], "News");
    assert_eq!(editor_lineup["channels"][1]["has_logo"], true);
    let advertised = request_json(&tuner, "/lineup.json").await;
    assert_eq!(advertised[1]["GuideNumber"], "114");
    assert_eq!(advertised[1]["URL"], "http://tuner.example:5004/stream/two");
    assert_eq!(
        request(&tuner, "GET", "/images/channels/two")
            .await
            .status(),
        StatusCode::BAD_GATEWAY
    );
    let guide_response = request(&tuner, "GET", "/guide.xml").await;
    let content_length: usize = guide_response.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let xml = read_text(guide_response).await;
    assert_eq!(xml.len(), content_length);
    assert!(xml.contains("Evening News"));
    assert!(xml.contains(r#"<channel id="114">"#));
    assert!(xml.trim_end().ends_with("</tv>"));
    let discover = request_json(&tuner, "/discover.json").await;
    assert_eq!(
        discover["LineupURL"],
        "http://tuner.example:5004/lineup.json"
    );
    assert_eq!(
        request(&tuner, "GET", "/readyz").await.status(),
        StatusCode::NO_CONTENT
    );

    let editor = request_json(&app, "/api/editor").await;
    assert_eq!(editor["catalog_ready"], true);
    assert_eq!(editor["has_publication"], true);
    let third = mutation(&app, "PUT", unpublished, save(120)).await;
    assert_eq!(third.status(), StatusCode::OK);
    assert_eq!(request_json(&tuner, "/lineup.json").await, advertised);
    let republished = mutation(&app, "POST", publish, review(&app, save(120)).await).await;
    assert_eq!(republished.status(), StatusCode::OK);
    assert_eq!(
        request(&tuner, "POST", "/lineup.post?scan=start&source=Cable")
            .await
            .status(),
        StatusCode::OK
    );
    let after = request_json(&tuner, "/lineup.json?show=found").await;
    assert_eq!(advertised[0], after[0]);
    assert_eq!(advertised[1]["URL"], after[1]["URL"]);
    assert_eq!(after[1]["GuideNumber"], "120");
    let response = request(&tuner, "HEAD", "/auto/v120").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "video/mp2t");
    assert_eq!(
        request(&tuner, "HEAD", "/auto/v114").await.status(),
        StatusCode::NOT_FOUND
    );
    let xml = read_text(request(&tuner, "GET", "/guide.xml").await).await;
    assert!(xml.contains(r#"<channel id="120">"#));
    assert!(!xml.contains(r#"<channel id="114">"#));
    assert_eq!(request_json(&tuner, "/discover.json").await, discover);
    assert_eq!(store.device_id().unwrap(), discover["DeviceID"]);

    let approved = review(&app, save(125)).await;
    assert_eq!(
        request_json(&app, "/api/editor").await["draft"],
        save_with_nulls(120)
    );
    assert_eq!(
        mutation(&app, "PUT", unpublished, save(130)).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        mutation(&app, "POST", publish, approved).await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(request_json(&tuner, "/lineup.json").await, after);

    let approved = review(&app, save(135)).await;
    db.execute("UPDATE source_channels SET logo=NULL WHERE id='two'", [])
        .unwrap();
    assert_eq!(
        mutation(&app, "POST", publish, approved).await.status(),
        StatusCode::CONFLICT
    );
    db.execute(
        "UPDATE source_channels SET logo='https://provider.test/logo.png' WHERE id='two'",
        [],
    )
    .unwrap();

    let approved = review(&app, save(135)).await;
    let manifest = path.join("published/lineup.json");
    let backup = path.join("published/lineup.backup");
    std::fs::rename(&manifest, &backup).unwrap();
    std::fs::create_dir(&manifest).unwrap();
    assert_eq!(
        mutation(&app, "POST", publish, approved.clone())
            .await
            .status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        read_text(request(&tuner, "GET", "/guide.xml").await).await,
        xml
    );
    std::fs::remove_dir(&manifest).unwrap();
    std::fs::rename(&backup, &manifest).unwrap();
    let open_guide = request(&tuner, "GET", "/guide.xml").await;
    assert_eq!(
        mutation(&app, "POST", publish, approved).await.status(),
        StatusCode::OK
    );
    assert_eq!(read_text(open_guide).await, xml);
    assert_eq!(
        std::fs::read_dir(path.join("published")).unwrap().count(),
        2
    );

    let empty = review(&app, json!({"groups": []})).await;
    assert_eq!(
        mutation(&app, "POST", publish, empty).await.status(),
        StatusCode::OK
    );
    assert_eq!(request_json(&tuner, "/lineup.json").await, json!([]));
    let empty_guide = read_text(request(&tuner, "GET", "/guide.xml").await).await;
    assert!(!empty_guide.contains("<channel"));
    assert!(!empty_guide.contains("<programme"));
    assert_eq!(
        request(&tuner, "HEAD", "/stream/one").await.status(),
        StatusCode::NOT_FOUND
    );
    let reopened = LineupStore::open(path.to_owned()).unwrap();
    assert!(reopened.read().await.unwrap().channels.is_empty());
    assert!(reopened.open_guide().await.unwrap().is_some());
}

fn save_with_nulls(second_start: u32) -> Value {
    json!({"groups": [
        {
            "id": "g-one",
            "name": "News One",
            "start_number": 101,
            "pool":null, "entries": [{"id":"one", "name":null, "guide_id":null, "category":null}]
        },
        {
            "id": "g-two",
            "name": "News Two",
            "start_number": second_start,
            "pool":null, "entries": [{"id":"two", "name":null, "guide_id":"west", "category":"News"}]
        }
    ]})
}

async fn review(app: &Router, selection: Value) -> Value {
    let editor = request_json(app, "/api/editor").await;
    let previous = if editor["has_publication"] == true {
        request_json(app, "/api/lineup").await
    } else {
        Value::Null
    };
    let preview = mutation(app, "POST", "/api/publish-preview", selection.clone()).await;
    let preview: Value = serde_json::from_str(&read_text(preview).await).unwrap();
    json!({
        "draft": editor["draft"], "selection": selection,
        "previous": previous, "expected":preview["lineup"],"guide_revision":preview["guide_revision"]
    })
}

#[tokio::test]
async fn maps_unexpected_database_errors_to_internal_server_error() {
    let directory = tempfile::tempdir().unwrap();
    let store = LineupStore::open(directory.path().to_owned()).unwrap();
    let state = AppState {
        device_id: "TEST1234".into(),
        store,
        tuner: Tuner::new("ffmpeg".into(), 1).unwrap(),
        base_url: "http://tuner.example:5004".into(),
        images: crate::images::Images::new("http://tuner.example:5004".into()).unwrap(),
        tuner_count: 1,
        refresh: None,
    };
    let app = server::editor_router(state, &directory.path().join("frontend"));
    let response = request(&app, "GET", "/api/catalog").await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn refresh_endpoint_reports_availability_runs_refresh_and_rejects_overlap() {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::extract::{Query, State};
    use axum::routing::get;
    use axum::{Json, Router};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;

    struct MockState {
        started: Notify,
        release: Notify,
    }

    async fn player_api(
        State(state): State<Arc<MockState>>,
        Query(params): Query<HashMap<String, String>>,
    ) -> axum::response::Response {
        match params.get("action").map(String::as_str) {
            None => Json(json!({
                "user_info": {"auth": 1, "allowed_output_formats": ["ts"]}
            }))
            .into_response(),
            Some("get_live_categories") => {
                Json(json!([{"category_id": "1", "category_name": "News"}])).into_response()
            }
            Some("get_live_streams") => {
                state.started.notify_one();
                state.release.notified().await;
                Json(json!([
                    {"stream_id": 11, "category_id": "1", "name": "Channel One", "epg_channel_id": "ch1"}
                ]))
                .into_response()
            }
            _ => StatusCode::BAD_REQUEST.into_response(),
        }
    }

    async fn xmltv() -> &'static str {
        r#"<tv><channel id="ch1"><display-name>Channel One</display-name></channel><programme channel="ch1" start="20261130000000 +0000"><title>Evening News</title></programme></tv>"#
    }

    use axum::response::IntoResponse;

    let mock_state = Arc::new(MockState {
        started: Notify::new(),
        release: Notify::new(),
    });
    let mock_app = Router::new()
        .route("/player_api.php", get(player_api))
        .route("/xmltv.php", get(xmltv))
        .with_state(mock_state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });
    let base_url = format!("http://{addr}");
    let guide_url = format!("{base_url}/xmltv.php");

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    crate::catalog::init(path).unwrap();
    let store = LineupStore::open(path.to_owned()).unwrap();
    let schedule = crate::sources::refresh::Schedule::for_test(
        &base_url,
        Some(&guide_url),
        Duration::from_secs(3600),
        Duration::from_secs(600),
    )
    .unwrap();
    let shutdown = CancellationToken::new();
    let (refresher, worker) = schedule.start(store.clone(), shutdown.clone());
    let state = AppState {
        device_id: "TEST1234".into(),
        store,
        tuner: Tuner::new("ffmpeg".into(), 1).unwrap(),
        base_url: "http://tuner.example:5004".into(),
        images: crate::images::Images::new("http://tuner.example:5004".into()).unwrap(),
        tuner_count: 1,
        refresh: Some(refresher),
    };
    let app = server::editor_router(state, &path.join("frontend"));

    let before = request_json(&app, "/api/editor").await;
    assert_eq!(before["refresh_available"], true);
    assert_eq!(before["catalog_ready"], false);

    mock_state.started.notified().await;
    assert_eq!(
        request(&app, "POST", "/api/refresh").await.status(),
        StatusCode::CONFLICT
    );
    mock_state.release.notify_one();

    let first_app = app.clone();
    let first_request = tokio::spawn(async move {
        loop {
            let response = request(&first_app, "POST", "/api/refresh").await;
            if response.status() != StatusCode::CONFLICT {
                break response;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });

    mock_state.started.notified().await;
    assert_eq!(
        request(&app, "POST", "/api/refresh").await.status(),
        StatusCode::CONFLICT
    );

    mock_state.release.notify_one();
    let report: Value =
        serde_json::from_str(&read_text(first_request.await.unwrap()).await).unwrap();
    assert_eq!(
        report,
        json!({"catalog_updated": true, "guide_updated": true})
    );

    let after = request_json(&app, "/api/editor").await;
    assert_eq!(after["catalog_ready"], true);

    shutdown.cancel();
    worker.await.unwrap();
    assert_eq!(
        request(&app, "POST", "/api/refresh").await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );

    server_task.abort();
}

async fn request(app: &Router, method: &str, uri: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "different.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn request_json(app: &Router, uri: &str) -> Value {
    serde_json::from_str(&read_text(request(app, "GET", uri).await).await).unwrap()
}

async fn mutation(app: &Router, method: &str, uri: &str, data: Value) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(data.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn read_text(response: Response) -> String {
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(
        to_bytes(response.into_body(), 256 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn virtual_tuner_routes_survive_restart_and_become_idle_after_refresh() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let images = crate::images::Images::new("http://tuner.example".into())
        .unwrap()
        .with_test_origin(listener.local_addr().unwrap());
    let logos = Router::new().route(
        "/{team}",
        axum::routing::get(
            |axum::extract::Path(team): axum::extract::Path<String>| async move {
                ([(header::CONTENT_TYPE, "image/png")], team)
            },
        ),
    );
    let logo_server = tokio::spawn(async move { axum::serve(listener, logos).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let db = crate::catalog::init(path).unwrap();
    let revision = uuid::Uuid::new_v4();
    db.execute(
        "INSERT INTO state(id,catalog_imported,guide_revision) VALUES(1,1,?1)",
        [revision.to_string()],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO source_channels VALUES
        ('a',1,'A','Sports','a','one','http://logos.test/a','https://provider.test/feed'),
        ('b',2,'B','Sports','b','two','http://logos.test/b','https://provider.test/other');
        INSERT INTO guide_channels VALUES ('one','A','a','one'),('two','B','b','two');",
    )
    .unwrap();
    std::fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join(format!("guides/{revision}.xmltv"));
    let listings = |title: &str| {
        format!(
            "<tv><programme channel='one' start='20200101000000 +0000' stop='20990101000000 +0000'><title>{title}</title></programme></tv>"
        )
    };
    std::fs::write(&archive, listings("Match")).unwrap();
    let store = LineupStore::open(path.to_owned()).unwrap();
    let settings = json!({"slots":1,"deduplicate":false,"filter_mode":"exclude","rules":"^idle$"});
    let selection = json!({"groups":[{"id":"sports","name":"Sports","start_number":900,"pool":settings,"entries":[{"id":"a"},{"id":"b"}]}]});
    let preview = crate::lineup::publishing::preview(
        path,
        serde_json::from_value(selection.clone()).unwrap(),
        None,
    )
    .unwrap();
    let stream = format!("/stream/{}", preview.lineup.channels[0].id);
    let logo = format!("/images/channels/{}", preview.lineup.channels[0].id);
    let icon = crate::images::logo_url(&images.origin, &preview.lineup.channels[0].id);
    store.publish(serde_json::from_value(json!({
        "draft":{"groups":[]},"previous":null,"selection":selection,"expected":preview.lineup,"guide_revision":preview.guide_revision
    })).unwrap()).await.unwrap();
    let store = LineupStore::open(path.to_owned()).unwrap();
    let tuner = server::tuner_router(AppState {
        device_id: store.device_id().unwrap(),
        store: store.clone(),
        tuner: Tuner::new("ffmpeg".into(), 1).unwrap(),
        base_url: "http://tuner.example:5004".into(),
        images,
        tuner_count: 1,
        refresh: None,
    });
    let lineup = request_json(&tuner, "/lineup.json").await;
    let guide = read_text(request(&tuner, "GET", "/guide.xml").await).await;
    assert!(guide.contains(&format!("<icon src=\"{icon}\"/>")));
    let response = request(&tuner, "GET", &logo).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(read_text(response).await, "a");
    assert_eq!(
        request(&tuner, "GET", "/images/channels/a").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        lineup[0]["URL"],
        format!("http://tuner.example:5004{stream}")
    );
    assert_eq!(
        request(&tuner, "HEAD", &stream).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&tuner, "HEAD", "/auto/v900").await.status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&tuner, "HEAD", "/stream/a").await.status(),
        StatusCode::NOT_FOUND
    );
    std::fs::write(&archive, "<tv>").unwrap();
    assert!(store.refresh_guide().await.is_err());
    assert_eq!(
        request(&tuner, "HEAD", "/auto/v900").await.status(),
        StatusCode::OK
    );
    std::fs::write(&archive, "<tv><programme channel='two' start='20980101000000' stop='20990101000000'><title>Next</title></programme></tv>").unwrap();
    assert_eq!(store.refresh_guide().await.unwrap(), Some(1));
    assert_eq!(read_text(request(&tuner, "GET", &logo).await).await, "b");
    assert_eq!(
        request(&tuner, "HEAD", &stream).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    std::fs::write(&archive, listings("Idle")).unwrap();
    assert_eq!(store.refresh_guide().await.unwrap(), Some(0));
    assert_eq!(
        request(&tuner, "GET", &logo).await.status(),
        StatusCode::NOT_FOUND
    );
    logo_server.abort();
    assert_eq!(request_json(&tuner, "/lineup.json").await, lineup);
    assert_eq!(
        request(&tuner, "GET", "/auto/v900").await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    let guide = read_text(request(&tuner, "GET", "/guide.xml").await).await;
    assert!(guide.contains("Sports 1"));
    assert!(!guide.contains("<programme"));
}
