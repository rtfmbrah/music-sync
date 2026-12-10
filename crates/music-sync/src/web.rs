use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, RwLock},
    task::Poll,
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use music_sync_app::{
    App, MAX_OWN_COVER,
    ports::{Error, Result},
};
use serde_json::{Value, json};

use crate::config::Config;

mod folders;
mod guard;
mod media;
mod options;
mod review;
mod settings;
mod sources;
mod sync_log;

use guard::local_request;
use media::{
    cover, reset_cover, set_cover, set_track_cover, track_audio, track_cover, track_lyrics,
    use_youtube_cover,
};
use options::{check_navidrome, forget_navidrome, options, save_options};
use review::{
    MAX_UPLOAD, candidate_action, candidates, edit_metadata, replace_from_library, replace_track,
    review, search_replacements, upload_replacement,
};
use settings::{
    clear_jobs, control_job, jobs, library_dir, list_folders, move_library, save_cookies, schedule,
    set_schedule, status, sync, sync_log,
};
use sources::{
    accept_remote, accept_snapshot, add_source, edit_playlist, playlist, remove_source,
    reset_playlist, sources, update_source,
};

#[derive(Clone)]
struct Web {
    /// The application and the settings it was built from. Saving settings replaces both, so
    /// the next request and the next job use them; a job already running keeps its own.
    running: Arc<RwLock<Running>>,
    /// Held while settings are read, changed and stored, so two saves do not undo each other.
    settings: Arc<Mutex<()>>,
    cookie_file: PathBuf,
    sync_interval_seconds: u64,
    log_file: PathBuf,
    frontend: PathBuf,
    /// Host names the interface answers to besides IP addresses and localhost.
    allowed_hosts: Arc<Vec<String>>,
    /// Private folder for uploaded files until they are copied into the library.
    uploads: PathBuf,
}

#[derive(Clone)]
struct Running {
    app: App,
    config: Config,
}

impl Web {
    fn running(&self) -> Running {
        // Only whole values are ever stored, so one a panicking writer left behind is intact.
        self.running
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn app(&self) -> App {
        self.running().app
    }

    /// Rebuilds the application from the settings as they are now stored.
    fn reload(&self) -> Result<()> {
        let config = Config::load()?;
        let app = config.reconfigure(&self.app())?;
        *self.running.write().unwrap_or_else(PoisonError::into_inner) = Running { app, config };
        Ok(())
    }
}

/// Where the interface listens and which host names reach it.
pub struct Listen {
    pub address: SocketAddr,
    pub allowed_hosts: Vec<String>,
}

pub fn run(app: App, config: &Config, listen: &Listen, frontend: PathBuf) -> Result<()> {
    if !frontend.join("index.html").is_file() {
        eprintln!("Web assets missing. Build them with npm ci and npm run build in frontend/.");
        return Err(Error::Tool);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Tool)?;
    let state = Web {
        running: Arc::new(RwLock::new(Running {
            app,
            config: config.clone(),
        })),
        settings: Arc::default(),
        frontend,
        cookie_file: config.cookie_file.clone(),
        sync_interval_seconds: config.interval.as_secs(),
        log_file: config.state.join("sync.log"),
        uploads: config.state.join("uploads"),
        allowed_hosts: Arc::new(
            listen
                .allowed_hosts
                .iter()
                .map(|host| host.trim().to_ascii_lowercase())
                .filter(|host| !host.is_empty())
                .collect(),
        ),
    };
    let scheduler = state.clone();
    let router = router(state);
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen.address)
            .await
            .map_err(|_| Error::Temporary)?;
        let address = listener.local_addr().map_err(|_| Error::Temporary)?;
        println!("Music Sync Web UI at http://{address}");
        if !address.ip().is_loopback() {
            println!("Open it from the local network at the server's address and this port.");
        }
        tokio::spawn(async move {
            loop {
                let app = scheduler.app();
                match tokio::task::spawn_blocking(move || app.run_scheduled_if_due()).await {
                    Ok(Ok(_) | Err(Error::Busy)) => {}
                    _ => eprintln!("Scheduled synchronization could not start. Retrying later."),
                }
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
        });
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(stopped())
        .await
        .map_err(|_| Error::Temporary)
    })?;
    // A sync still running stops with the process; the store recovers it on the next start.
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    Ok(())
}

/// Ctrl-C, or the stop signal that systemd and Docker send.
async fn stopped() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut interrupt), Ok(mut terminate)) = (
        signal(SignalKind::interrupt()),
        signal(SignalKind::terminate()),
    ) else {
        let _ = tokio::signal::ctrl_c().await;
        return;
    };
    std::future::poll_fn(|context| {
        if interrupt.poll_recv(context).is_ready() || terminate.poll_recv(context).is_ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

fn router(state: Web) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/assets/:filename", get(asset))
        .route("/api/status", get(status))
        .route("/api/logs/sync", get(sync_log))
        .route("/api/sources", get(sources).post(add_source))
        .route("/api/sources/:id", put(update_source).delete(remove_source))
        .route(
            "/api/sources/:id/playlist",
            get(playlist).put(edit_playlist).delete(reset_playlist),
        )
        .route(
            "/api/sources/:id/cover",
            get(cover)
                .put(set_cover)
                .delete(reset_cover)
                .layer(DefaultBodyLimit::max(MAX_OWN_COVER)),
        )
        .route("/api/sources/:id/cover/youtube", put(use_youtube_cover))
        .route("/api/sources/:id/accept-snapshot", post(accept_snapshot))
        .route("/api/sources/:id/accept-remote", post(accept_remote))
        .route("/api/sync", post(sync))
        .route("/api/jobs", get(jobs).delete(clear_jobs))
        .route("/api/jobs/:id", post(control_job))
        .route("/api/settings/schedule", get(schedule).put(set_schedule))
        .route("/api/settings/library", get(library_dir).put(move_library))
        .route("/api/settings/cookies", put(save_cookies))
        .route("/api/settings/options", get(options).put(save_options))
        .route("/api/settings/navidrome", delete(forget_navidrome))
        .route("/api/settings/navidrome/check", post(check_navidrome))
        .route("/api/folders", get(list_folders))
        .route("/api/candidates", get(candidates))
        .route("/api/review", get(review))
        .route("/api/review/:track/replacement", post(replace_track))
        .route("/api/review/:track/search", post(search_replacements))
        .route("/api/review/:track/library", post(replace_from_library))
        .route(
            "/api/review/:track/upload",
            post(upload_replacement).layer(DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route("/api/candidates/:id", post(candidate_action))
        .route("/api/library/:id/metadata", put(edit_metadata))
        .route(
            "/api/library/:id/cover",
            get(track_cover)
                .put(set_track_cover)
                .layer(DefaultBodyLimit::max(MAX_OWN_COVER)),
        )
        .route("/api/library/:id/audio", get(track_audio))
        .route("/api/library/:id/lyrics", get(track_lyrics))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), local_request))
        .with_state(state)
}

async fn index(State(web): State<Web>) -> Response {
    static_file(web.frontend.join("index.html"), "text/html; charset=utf-8").await
}

async fn asset(State(web): State<Web>, Path(filename): Path<String>) -> Response {
    if !filename
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || filename.starts_with('.')
    {
        return failure(Error::NotFound);
    }
    let kind = match filename.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg" | "jpeg") => "image/jpeg",
        _ => return failure(Error::NotFound),
    };
    static_file(web.frontend.join("assets").join(filename), kind).await
}

async fn static_file(path: PathBuf, kind: &'static str) -> Response {
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
    match bytes {
        Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        _ => failure(Error::NotFound),
    }
}

async fn blocked<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|_| Error::Temporary)?
}
async fn done(job: impl FnOnce() -> Result<()> + Send + 'static) -> Response {
    match blocked(job).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failure(error),
    }
}
async fn work(job: impl FnOnce() -> Result<Value> + Send + 'static) -> Response {
    match blocked(job).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => failure(error),
    }
}

fn failure(error: Error) -> Response {
    let status = match error {
        Error::Invalid => StatusCode::BAD_REQUEST,
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Error::Conflict | Error::Busy | Error::NavidromeConflict | Error::NavidromeChanged => {
            StatusCode::CONFLICT
        }
        Error::Throttled
        | Error::Verification
        | Error::BudgetExhausted(_)
        | Error::ProviderBackoff(_)
        | Error::ProviderThrottled(_)
        | Error::ProviderVerification(_) => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, Json(json!({"message":error.to_string()}))).into_response()
}
