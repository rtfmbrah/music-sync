use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    task::Poll,
};

use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use music_sync_app::{
    App, albums,
    model::{Artwork, Asset, EditEntry, Source},
    ports::{Error, Result},
};
use music_sync_core::{Kind, MetadataEdit, playlist::Overlay};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{config::Config, cookies};

mod folders;
mod sync_log;

#[derive(Clone)]
struct Web {
    app: App,
    cookie_file: PathBuf,
    navidrome_configured: bool,
    sync_interval_seconds: u64,
    log_file: PathBuf,
    frontend: PathBuf,
    /// Host names the interface answers to besides IP addresses and localhost.
    allowed_hosts: Arc<Vec<String>>,
    /// Private folder for uploaded files until they are copied into the library.
    uploads: PathBuf,
}

/// Where the interface listens and which host names reach it.
pub struct Listen {
    pub address: SocketAddr,
    pub allowed_hosts: Vec<String>,
}

pub fn run(app: App, config: &Config, listen: Listen, frontend: PathBuf) -> Result<()> {
    if !frontend.join("index.html").is_file() {
        eprintln!("Web assets missing. Build them with npm ci and npm run build in frontend/.");
        return Err(Error::Tool);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Tool)?;
    let state = Web {
        app,
        frontend,
        cookie_file: config.cookie_file.clone(),
        navidrome_configured: config.publishing_enabled(),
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
    let scheduler = state.app.clone();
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
                let app = scheduler.clone();
                match tokio::task::spawn_blocking(move || app.run_scheduled_if_due()).await {
                    Ok(Ok(_)) | Ok(Err(Error::Busy)) => {}
                    _ => eprintln!("Scheduled synchronization could not start; retrying later."),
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
    .await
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
        .route("/api/sources/:id/cover", get(cover))
        .route("/api/sources/:id/accept-snapshot", post(accept_snapshot))
        .route("/api/sources/:id/accept-remote", post(accept_remote))
        .route("/api/sync", post(sync))
        .route("/api/jobs", get(jobs).delete(clear_jobs))
        .route("/api/settings/schedule", get(schedule).put(set_schedule))
        .route("/api/settings/library", get(library_dir).put(move_library))
        .route("/api/settings/cookies", put(save_cookies))
        .route("/api/folders", get(list_folders))
        .route("/api/import", get(import_report).post(import))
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
        .route("/api/library/:id/cover", get(track_cover))
        .route("/api/library/:id/audio", get(track_audio))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), local_request))
        .with_state(state)
}

/// Accepts same-origin requests from this machine or the local network only. The interface has
/// no login, so a request from a public address is refused even when the port is reachable.
async fn local_request(
    State(web): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let reject = || {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"message":"This interface accepts same-origin requests from the local network only."})),
        )
            .into_response()
    };
    if !on_local_network(peer.ip()) {
        return reject();
    }
    let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
    else {
        return reject();
    };
    if !known_host(host, &web.allowed_hosts) {
        return reject();
    }
    if request.headers().get_all(header::HOST).iter().count() != 1 {
        return reject();
    }
    if let Some(origin) = request.headers().get(header::ORIGIN)
        && origin.to_str().ok() != Some(format!("http://{host}").as_str())
    {
        return reject();
    }
    if request
        .headers()
        .get("sec-fetch-site")
        .is_some_and(|value| value == "cross-site")
    {
        return reject();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; img-src 'self' data:; connect-src 'self'"));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Loopback, private and link-local addresses, including IPv4 addresses mapped into IPv6.
fn on_local_network(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(mapped) => on_local_network(IpAddr::V4(mapped)),
            None => {
                address.is_loopback()
                    || address.is_unique_local()
                    || address.is_unicast_link_local()
            }
        },
    }
}

/// An IP address, localhost or a configured name. A page on another domain that resolves to
/// this machine (DNS rebinding) still sends its own name, so it is refused.
fn known_host(host: &str, allowed: &[String]) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((name, _)) => name,
            None => return false,
        },
        None => host.split_once(':').map_or(host, |(name, _)| name),
    };
    let name = name.to_ascii_lowercase();
    name == "localhost" || name.parse::<IpAddr>().is_ok() || allowed.contains(&name)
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
        Some("jpg") | Some("jpeg") => "image/jpeg",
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

async fn status(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app.snapshot()?;
        let assets = state.assets.values().map(|asset| {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits { edit.apply(&mut metadata); }
            json!({"id":asset.id,"title":metadata.title,"artist":metadata.artist,"album":metadata.album,"genre":metadata.genre,"lyrics":metadata.lyrics,"duration_secs":metadata.duration_secs,"path":asset.path,"overridden":asset.edits.is_some(),"cover_url":track_cover_url(asset)})
        }).collect::<Vec<_>>();
        Ok(json!({"tracks":state.assets.len(),"albums":albums(&state),"assets":assets,"settings":{"cookies_configured":cookies::configured(&web.cookie_file),"cookies_rejected_at":cookies::rejected_at(&web.cookie_file),"navidrome_configured":web.navidrome_configured,"sync_interval_seconds":web.sync_interval_seconds,"log_file":web.log_file}}))
    }).await
}

async fn sync_log(State(web): State<Web>) -> Response {
    work(move || {
        let lines = sync_log::tail(&web.log_file).map_err(|_| Error::Temporary)?;
        Ok(json!({"lines": lines}))
    })
    .await
}

/// Present once a sync embedded or found a cover. The version changes with the cover, so the
/// browser may keep the image for as long as the URL stays the same.
fn track_cover_url(asset: &Asset) -> Option<String> {
    match asset.artwork? {
        Artwork::Missing => None,
        _ => Some(format!(
            "/api/library/{}/cover?v={}",
            asset.id,
            asset.artwork_checked.unwrap_or(0)
        )),
    }
}

fn source_view(source: &Source) -> Value {
    json!({"id":source.id, "kind":source.kind, "url":source.url, "name":source.name.as_deref().or(source.upstream_title.as_deref()), "cover_url":source.cover_ready.then(|| format!("/api/sources/{}/cover", source.id))})
}

async fn sources(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app.snapshot()?;
        Ok(json!(
            state
                .sources
                .values()
                .map(|source| {
                    // How many entries the shared playlist has and how many are not in the library.
                    let missing = source
                        .effective
                        .iter()
                        .filter(|entry| {
                            let id = state
                                .aliases
                                .get(&entry.track_id)
                                .unwrap_or(&entry.track_id);
                            !state.assets.contains_key(id)
                        })
                        .count();
                    let mut view = source_view(source);
                    view["tracks"] = json!(source.effective.len());
                    view["missing"] = json!(missing);
                    view
                })
                .collect::<Vec<_>>()
        ))
    })
    .await
}

#[derive(Deserialize)]
struct SourceInput {
    kind: Kind,
    url: String,
    name: Option<String>,
}

async fn add_source(State(web): State<Web>, Json(input): Json<SourceInput>) -> Response {
    work(move || {
        Ok(source_view(
            &web.app.add_source(input.kind, &input.url, input.name)?,
        ))
    })
    .await
}

async fn update_source(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(input): Json<SourceInput>,
) -> Response {
    work(move || {
        Ok(source_view(
            &web.app
                .update_source(id, input.kind, &input.url, input.name)?,
        ))
    })
    .await
}

async fn remove_source(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app.remove_source(id)).await
}

async fn playlist(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    work(move || {
        let state = web.app.snapshot()?;
        let source = state.sources.get(&id).filter(|source| source.kind != Kind::Track).ok_or(Error::NotFound)?;
        let entries = |items: &[music_sync_core::playlist::Entry]| items.iter().map(|entry| {
            let asset = state.assets.get(state.aliases.get(&entry.track_id).unwrap_or(&entry.track_id));
            let title = asset.and_then(|asset| asset.edits.as_ref().and_then(|edit| edit.title.as_ref()).or(Some(&asset.metadata.title))).or_else(|| source.listed_titles.get(&entry.track_id));
            json!({"id":entry.id,"track_id":entry.track_id,"title":title,"cover_url":asset.and_then(track_cover_url)})
        }).collect::<Vec<_>>();
        Ok(json!({"upstream":entries(&source.upstream),"effective":entries(&source.effective),"has_overlay":source.overlay != Overlay::default(),"cover_url":source.cover_ready.then(|| format!("/api/sources/{id}/cover")),"revision":source.revision.to_string(),"suspect_count":source.suspect_snapshot.as_ref().map(Vec::len),"remote_conflict":source.remote_conflict}))
    }).await
}

#[derive(Deserialize)]
struct PlaylistEdit {
    revision: String,
    entries: Vec<EditEntry>,
}
#[derive(Deserialize)]
struct Revision {
    revision: u64,
}

async fn edit_playlist(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(input): Json<PlaylistEdit>,
) -> Response {
    done(move || {
        web.app.edit_playlist_exact(
            id,
            input.revision.parse().map_err(|_| Error::Invalid)?,
            input.entries,
        )
    })
    .await
}
async fn reset_playlist(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Query(input): Query<Revision>,
) -> Response {
    done(move || web.app.reset_playlist(id, Some(input.revision))).await
}
async fn accept_snapshot(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Query(input): Query<Revision>,
) -> Response {
    done(move || web.app.accept_snapshot(id, Some(input.revision))).await
}
async fn accept_remote(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app.accept_remote_state(id)).await
}

/// Largest part of a file one response carries; players ask for the rest with later ranges.
const AUDIO_CHUNK: u64 = 4 * 1024 * 1024;

/// Streams a library track to the browser's player, with byte ranges for seeking.
async fn track_audio(
    State(web): State<Web>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let part = blocked(move || {
        let path = web.app.track_file(&id)?;
        let kind = match path.extension().and_then(|ext| ext.to_str()) {
            Some("opus" | "ogg") => "audio/ogg",
            Some("m4a" | "aac") => "audio/mp4",
            Some("mp3") => "audio/mpeg",
            Some("flac") => "audio/flac",
            Some("wav") => "audio/wav",
            _ => return Err(Error::NotFound),
        };
        let mut file = std::fs::File::open(&path).map_err(|_| Error::NotFound)?;
        let size = file.metadata().map_err(|_| Error::Storage)?.len();
        let (start, end) = match range.as_deref() {
            None => (0, size.saturating_sub(1)),
            Some(range) => byte_range(range, size).ok_or(Error::Invalid)?,
        };
        let end = end.min(start + AUDIO_CHUNK - 1);
        let mut bytes = vec![0; (end + 1 - start) as usize];
        use std::io::{Read, Seek, SeekFrom};
        file.seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|_| Error::Storage)?;
        Ok((kind, start, end, size, bytes, range.is_some()))
    })
    .await;
    match part {
        Ok((kind, start, end, size, bytes, ranged)) => {
            let status = if ranged || end + 1 < size {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            };
            let mut response = (
                status,
                [
                    (header::CONTENT_TYPE, kind),
                    (header::ACCEPT_RANGES, "bytes"),
                ],
                bytes,
            )
                .into_response();
            if status == StatusCode::PARTIAL_CONTENT
                && let Ok(value) = format!("bytes {start}-{end}/{size}").parse()
            {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            response
        }
        Err(Error::Invalid) => StatusCode::RANGE_NOT_SATISFIABLE.into_response(),
        Err(error) => failure(error),
    }
}

/// The first range of a `bytes=` header, as inclusive offsets within `size`.
fn byte_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start, end) = spec.split_once('-')?;
    let last = size.checked_sub(1)?;
    let (start, end) = match (start.parse::<u64>().ok(), end.parse::<u64>().ok()) {
        (Some(start), Some(end)) => (start, end.min(last)),
        (Some(start), None) if end.is_empty() => (start, last),
        // A suffix range: the last `n` bytes.
        (None, Some(count)) if start.is_empty() && count > 0 => (size.saturating_sub(count), last),
        _ => return None,
    };
    (start <= end).then_some((start, end))
}

async fn track_cover(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match blocked(move || web.app.track_cover(&id)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (
                    header::CACHE_CONTROL,
                    "private, max-age=31536000, immutable",
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(error) => failure(error),
    }
}

async fn cover(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    match blocked(move || web.app.cover(id)).await {
        Ok(bytes) => match music_sync_adapters::local::image_type(&bytes) {
            Some(kind) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
            None => failure(Error::NotFound),
        },
        Err(error) => failure(error),
    }
}

#[derive(Deserialize)]
struct SyncRequest {
    source_id: Option<u64>,
}
async fn sync(State(web): State<Web>, Json(input): Json<SyncRequest>) -> Response {
    work(move || Ok(json!({"id":web.app.queue_sync(input.source_id)?}))).await
}
async fn jobs(State(web): State<Web>) -> Response {
    work(move || {
        Ok(json!(
            web.app
                .snapshot()?
                .jobs
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
        ))
    })
    .await
}
async fn clear_jobs(State(web): State<Web>) -> Response {
    done(move || web.app.clear_jobs()).await
}

#[derive(Deserialize)]
struct ScheduleInput {
    enabled: bool,
    interval_seconds: u64,
}

async fn schedule(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.schedule(web.sync_interval_seconds)?))).await
}

async fn set_schedule(State(web): State<Web>, Json(input): Json<ScheduleInput>) -> Response {
    work(move || {
        Ok(json!(
            web.app
                .set_schedule(input.enabled, input.interval_seconds)?
        ))
    })
    .await
}

#[derive(Deserialize)]
struct LibraryInput {
    path: PathBuf,
}

async fn library_dir(State(web): State<Web>) -> Response {
    work(move || Ok(json!({"path": web.app.library_dir()}))).await
}

async fn move_library(State(web): State<Web>, Json(input): Json<LibraryInput>) -> Response {
    work(move || Ok(json!({"id": web.app.queue_library_move(input.path)?}))).await
}

#[derive(Deserialize)]
struct FolderQuery {
    path: PathBuf,
}

async fn list_folders(Query(query): Query<FolderQuery>) -> Response {
    match tokio::task::spawn_blocking(move || folders::list(&query.path)).await {
        Ok(Ok(listing)) => Json(json!(listing)).into_response(),
        Ok(Err(error)) => {
            let (status, message) = match error.kind() {
                std::io::ErrorKind::InvalidInput => (
                    StatusCode::BAD_REQUEST,
                    "Enter an absolute path without . or .. parts.",
                ),
                std::io::ErrorKind::PermissionDenied => (
                    StatusCode::FORBIDDEN,
                    "Music Sync is not allowed to open this folder.",
                ),
                _ => (StatusCode::NOT_FOUND, "Music Sync cannot open this folder."),
            };
            (status, Json(json!({"message": message}))).into_response()
        }
        Err(_) => failure(Error::Temporary),
    }
}

#[derive(Deserialize)]
struct CookieInput {
    content: String,
}

/// The export is stored like `music-sync cookies import` stores it and is never echoed or logged.
async fn save_cookies(State(web): State<Web>, Json(input): Json<CookieInput>) -> Response {
    match blocked(move || cookies::save(&web.cookie_file, input.content.into_bytes())).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(Error::Invalid) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"message": "This is not a Netscape cookie export."})),
        )
            .into_response(),
        Err(error) => failure(error),
    }
}

#[derive(Deserialize)]
struct ImportInput {
    folder: PathBuf,
    #[serde(default)]
    dry_run: bool,
}

async fn import(State(web): State<Web>, Json(input): Json<ImportInput>) -> Response {
    work(move || Ok(json!({"id": web.app.queue_import(input.folder, input.dry_run)?}))).await
}

async fn import_report(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.snapshot()?.import_report))).await
}

async fn review(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.review()?))).await
}
async fn candidates(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.snapshot()?.candidates))).await
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ReviewAction {
    Approve,
    Dismiss,
}
#[derive(Deserialize)]
struct Review {
    action: ReviewAction,
}
async fn candidate_action(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(review): Json<Review>,
) -> Response {
    done(move || {
        web.app
            .candidate_action(id, matches!(review.action, ReviewAction::Approve))
    })
    .await
}
#[derive(Deserialize)]
struct Replacement {
    video: String,
}
async fn replace_track(
    State(web): State<Web>,
    Path(track): Path<String>,
    Json(replacement): Json<Replacement>,
) -> Response {
    work(move || Ok(json!(web.app.replace_track(&track, &replacement.video)?))).await
}
#[derive(Deserialize)]
struct LibraryChoice {
    track: String,
}
async fn replace_from_library(
    State(web): State<Web>,
    Path(track): Path<String>,
    Json(choice): Json<LibraryChoice>,
) -> Response {
    work(move || {
        Ok(json!(
            web.app.replace_with_library_track(&track, &choice.track)?
        ))
    })
    .await
}

/// Long mixes run to a few hundred megabytes.
const MAX_UPLOAD: usize = 2 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct UploadQuery {
    /// The file's name on the owner's computer; only its extension is kept.
    name: String,
}

/// Streams an uploaded audio file into a private folder, then hands it to the application,
/// which copies it into the library. The folder is removed afterwards.
async fn upload_replacement(
    State(web): State<Web>,
    Path(track): Path<String>,
    Query(query): Query<UploadQuery>,
    body: axum::body::Body,
) -> Response {
    use http_body_util::BodyExt;
    use tokio::io::AsyncWriteExt;
    let Some(extension) = std::path::Path::new(&query.name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| {
            (1..=5).contains(&extension.len())
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
    else {
        return failure(Error::Invalid);
    };
    if crate::config::private_dir(&web.uploads).is_err() {
        return failure(Error::Storage);
    }
    let Ok(folder) = tempfile::tempdir_in(&web.uploads) else {
        return failure(Error::Storage);
    };
    let path = folder.path().join(format!("upload.{extension}"));
    let Ok(mut file) = tokio::fs::File::create(&path).await else {
        return failure(Error::Storage);
    };
    let mut body = body;
    while let Some(frame) = body.frame().await {
        let Ok(frame) = frame else {
            return failure(Error::Invalid);
        };
        if let Ok(data) = frame.into_data()
            && file.write_all(&data).await.is_err()
        {
            return failure(Error::Storage);
        }
    }
    if file.flush().await.is_err() {
        return failure(Error::Storage);
    }
    drop(file);
    work(move || {
        let chosen = web.app.replace_with_file(&track, folder.path());
        drop(folder);
        Ok(json!(chosen?))
    })
    .await
}

async fn search_replacements(State(web): State<Web>, Path(track): Path<String>) -> Response {
    work(move || Ok(json!({"found": web.app.search_replacements(&track)?}))).await
}
async fn edit_metadata(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(edits): Json<MetadataEdit>,
) -> Response {
    done(move || web.app.edit_metadata(&id, edits)).await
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

#[cfg(test)]
mod tests {
    use super::{byte_range, known_host, on_local_network};

    #[test]
    fn byte_ranges_cover_open_closed_and_suffix_forms() {
        assert_eq!(byte_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(byte_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(byte_range("bytes=90-500", 100), Some((90, 99)));
        assert_eq!(byte_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(byte_range("bytes=0-1, 5-6", 100), Some((0, 1)));
        for invalid in [
            "bytes=100-",
            "bytes=20-10",
            "bytes=-0",
            "items=0-1",
            "bytes=x-1",
        ] {
            assert_eq!(byte_range(invalid, 100), None, "{invalid}");
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    #[test]
    fn the_local_network_reaches_the_interface_and_public_addresses_do_not() {
        for local in [
            "127.0.0.1",
            "10.0.0.5",
            "172.20.1.2",
            "192.168.1.20",
            "169.254.3.4",
            "::1",
            "fd12:3456::1",
            "fe80::1",
            "::ffff:192.168.1.20",
        ] {
            assert!(on_local_network(local.parse().unwrap()), "{local}");
        }
        for public in [
            "8.8.8.8",
            "100.64.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!on_local_network(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn addresses_and_configured_names_are_hosts_other_names_are_not() {
        let allowed = vec!["services.lan".to_owned()];
        for host in [
            "localhost:17835",
            "127.0.0.1:17835",
            "192.168.1.20:17835",
            "192.168.1.20",
            "[fd12::1]:17835",
            "Services.LAN:17835",
        ] {
            assert!(known_host(host, &allowed), "{host}");
        }
        for host in [
            "evil.example:17835",
            "services.lan.evil.example",
            "[fd12::1",
            "",
        ] {
            assert!(!known_host(host, &allowed), "{host}");
        }
    }
}
