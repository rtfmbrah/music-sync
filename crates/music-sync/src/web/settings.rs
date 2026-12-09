//! Status, jobs, schedule, library folder, cookies and import.

use std::path::PathBuf;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use music_sync_app::{albums, ports::Error};
use serde::Deserialize;
use serde_json::json;

use super::media::track_cover_url;
use super::{Web, blocked, done, failure, folders, work};
use crate::cookies;

pub(super) async fn status(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app.snapshot()?;
        let assets = state.assets.values().map(|asset| {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits { edit.apply(&mut metadata); }
            json!({"id":asset.id,"title":metadata.title,"artist":metadata.artist,"album":metadata.album,"genre":metadata.genre,"has_lyrics":metadata.lyrics.is_some(),"duration_secs":metadata.duration_secs,"path":asset.path,"overridden":asset.edits.is_some(),"cover_url":track_cover_url(asset)})
        }).collect::<Vec<_>>();
        Ok(json!({"tracks":state.assets.len(),"albums":albums(&state),"assets":assets,"settings":{"cookies_configured":cookies::configured(&web.cookie_file),"cookies_rejected_at":cookies::rejected_at(&web.cookie_file),"navidrome_configured":web.navidrome_configured,"sync_interval_seconds":web.sync_interval_seconds,"log_file":web.log_file}}))
    }).await
}

pub(super) async fn sync_log(State(web): State<Web>) -> Response {
    work(move || {
        let lines = super::sync_log::tail(&web.log_file).map_err(|_| Error::Temporary)?;
        Ok(json!({"lines": lines}))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct SyncRequest {
    source_id: Option<u64>,
}

pub(super) async fn sync(State(web): State<Web>, Json(input): Json<SyncRequest>) -> Response {
    work(move || Ok(json!({"id":web.app.queue_sync(input.source_id)?}))).await
}

pub(super) async fn jobs(State(web): State<Web>) -> Response {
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

pub(super) async fn clear_jobs(State(web): State<Web>) -> Response {
    done(move || web.app.clear_jobs()).await
}

#[derive(Deserialize)]
pub(super) struct ScheduleInput {
    enabled: bool,
    interval_seconds: u64,
}

pub(super) async fn schedule(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.schedule(web.sync_interval_seconds)?))).await
}

pub(super) async fn set_schedule(
    State(web): State<Web>,
    Json(input): Json<ScheduleInput>,
) -> Response {
    work(move || {
        Ok(json!(
            web.app
                .set_schedule(input.enabled, input.interval_seconds)?
        ))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct LibraryInput {
    path: PathBuf,
}

pub(super) async fn library_dir(State(web): State<Web>) -> Response {
    work(move || Ok(json!({"path": web.app.library_dir()}))).await
}

pub(super) async fn move_library(
    State(web): State<Web>,
    Json(input): Json<LibraryInput>,
) -> Response {
    work(move || Ok(json!({"id": web.app.queue_library_move(input.path)?}))).await
}

#[derive(Deserialize)]
pub(super) struct FolderQuery {
    path: PathBuf,
}

pub(super) async fn list_folders(Query(query): Query<FolderQuery>) -> Response {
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
pub(super) struct CookieInput {
    content: String,
}

/// The export is stored like `music-sync cookies import` stores it and is never echoed or logged.
pub(super) async fn save_cookies(
    State(web): State<Web>,
    Json(input): Json<CookieInput>,
) -> Response {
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
pub(super) struct ImportInput {
    folder: PathBuf,
    #[serde(default)]
    dry_run: bool,
}

pub(super) async fn import(State(web): State<Web>, Json(input): Json<ImportInput>) -> Response {
    work(move || Ok(json!({"id": web.app.queue_import(input.folder, input.dry_run)?}))).await
}

pub(super) async fn import_report(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app.snapshot()?.import_report))).await
}
