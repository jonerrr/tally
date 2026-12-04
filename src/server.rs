use std::env;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tower_http::services::{ServeDir, ServeFile};
use url::Url;

use crate::images::{self, Images};
use crate::lineup::published::LineupStore;
use crate::stream::Tuner;
use crate::{Result, editor_api, optional_env, sources, tuner_http};

#[derive(Clone)]
pub struct AppState {
    pub store: LineupStore,
    pub tuner: Tuner,
    pub base_url: String,
    pub images: Images,
    pub device_id: String,
    pub tuner_count: usize,
    pub refresh: Option<sources::refresh::Refresher>,
    pub guide_interval: Option<Duration>,
}

pub fn tuner_router(app: AppState) -> Router {
    finish_router(tuner_http::router(), app)
}

pub fn editor_router(app: AppState, dir: &Path) -> Router {
    let routes = Router::new()
        .route_service("/", ServeFile::new(dir.join("index.html")))
        .nest_service("/_app", ServeDir::new(dir.join("_app")))
        .nest("/api", editor_api::router());
    finish_router(routes, app)
}

fn finish_router(routes: Router<AppState>, app: AppState) -> Router {
    routes
        .layer(middleware::map_response(prevent_cache))
        .with_state(app)
}

pub async fn serve(data_dir: PathBuf) -> Result<()> {
    let bind: SocketAddr = env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:5004".into())
        .parse()?;
    let tuner_count: usize = env::var("TUNER_COUNT")
        .unwrap_or_else(|_| "2".into())
        .parse()?;
    if !(1..=Semaphore::MAX_PERMITS).contains(&tuner_count) {
        return Err("TUNER_COUNT is outside the supported range".into());
    }
    let ffmpeg = env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let listener = TcpListener::bind(bind).await?;
    let base_url = env::var("TUNER_URL").unwrap_or(format!(
        "http://127.0.0.1:{}",
        listener.local_addr()?.port()
    ));
    let base_url = parse_origin("TUNER_URL", &base_url)?;
    let image_url = optional_env("IMAGE_URL")?.unwrap_or_else(|| base_url.clone());
    let logo_origins = optional_env("LOGO_ORIGINS")?
        .map(|value| {
            value
                .split(',')
                .map(|origin| parse_origin("LOGO_ORIGINS", origin.trim()))
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    let images = images::Images::new(parse_origin("IMAGE_URL", &image_url)?, logo_origins)?;
    std::fs::create_dir_all(&data_dir)?;
    crate::catalog::init(&data_dir)?;
    let store = LineupStore::open(data_dir)?;
    let refresh = sources::refresh::Schedule::from_env()?;
    let device_id = store.device_id()?;

    let tuner = Tuner::new(ffmpeg, tuner_count)?;
    let guide_interval = refresh
        .as_ref()
        .and_then(sources::refresh::Schedule::guide_interval);
    let web = if let Some(bind) = optional_env("WEB_BIND_ADDR")? {
        let bind: SocketAddr = bind.parse()?;
        let dir =
            env::var_os("ADMIN_DIR").map_or_else(|| PathBuf::from("frontend/build"), PathBuf::from);
        if !dir.join("index.html").is_file() {
            return Err("Build the frontend and set ADMIN_DIR to its output directory".into());
        }
        let web_listener = TcpListener::bind(bind).await?;
        println!("Web backend listening on {}", web_listener.local_addr()?);
        Some((web_listener, dir))
    } else {
        None
    };
    println!(
        "Tuner listening on {}, advertising {base_url}",
        listener.local_addr()?
    );
    let shutdown = CancellationToken::new();
    let (refresh, refresh_task) = match refresh {
        Some(schedule) => {
            let (refresher, task) = schedule.start(store.clone(), shutdown.clone());
            (Some(refresher), Some(task))
        }
        None => (None, None),
    };
    let app = AppState {
        store,
        tuner: tuner.clone(),
        base_url,
        images,
        device_id,
        tuner_count,
        refresh,
        guide_interval,
    };
    let web = web.map(|(listener, dir)| (listener, editor_router(app.clone(), &dir)));
    let serve = |listener, router| {
        axum::serve(listener, router).with_graceful_shutdown(shutdown.clone().cancelled_owned())
    };
    let servers = async {
        tokio::try_join!(async { serve(listener, tuner_router(app)).await }, async {
            match web {
                Some((listener, router)) => serve(listener, router).await,
                None => Ok(()),
            }
        })
    };
    tokio::pin!(servers);
    let result = tokio::select! {
        result = &mut servers => result,
        () = shutdown_signal() => {
            tuner.shutdown();
            shutdown.cancel();
            servers.await
        }
    };
    shutdown.cancel();
    if let Some(task) = refresh_task {
        let _ = task.await;
    }
    tuner.shutdown();
    tuner.wait().await;
    result?;
    Ok(())
}

fn parse_origin(setting: &str, value: &str) -> Result<String> {
    let url = Url::parse(value)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(format!("{setting} must be an HTTP(S) origin").into());
    }
    Ok(url.origin().ascii_serialization())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn prevent_cache(mut response: Response) -> Response {
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(header::HeaderValue::from_static("no-store"));
    response
}

pub(crate) fn no_published_lineup() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "No published lineup is available",
    )
        .into_response()
}

pub(crate) fn store_error(error: Box<dyn std::error::Error + Send + Sync>) -> Response {
    eprintln!("Could not load published lineup: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not load published lineup",
    )
        .into_response()
}
