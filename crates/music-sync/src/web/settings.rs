//! Status, jobs, schedule, library folder and cookies.

use std::path::PathBuf;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use music_sync_app::{albums, model::JobAction, ports::Error};
use serde::Deserialize;
use serde_json::json;

use super::media::track_cover_url;
use super::{Web, blocked, done, failure, folders, work};
use crate::cookies;

pub(super) async fn status(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app().snapshot()?;
        let assets = state.assets.values().map(|asset| {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits { edit.apply(&mut metadata); }
            json!({"id":asset.id,"title":metadata.title,"artist":metadata.artist,"album":metadata.album,"genre":metadata.genre,"has_lyrics":metadata.lyrics.is_some(),"duration_secs":metadata.duration_secs,"path":asset.path,"overridden":asset.edits.is_some(),"cover_url":track_cover_url(asset)})
        }).collect::<Vec<_>>();
        Ok(json!({"tracks":state.assets.len(),"albums":albums(&state),"assets":assets,"settings":{"cookies_configured":cookies::configured(&web.cookie_file),"cookies_rejected_at":cookies::rejected_at(&web.cookie_file),"navidrome_configured":web.running().config.publishing_enabled(),"sync_interval_seconds":web.sync_interval_seconds,"log_file":web.log_file}}))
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
    work(move || Ok(json!({"id":web.app().queue_sync(input.source_id)?}))).await
}

pub(super) async fn jobs(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app().snapshot()?;
        Ok(json!(
            state
                .jobs
                .iter()
                .rev()
                .map(|job| {
                    let mut view = json!(job);
                    // A request the job has not reached yet, so the page can say so.
                    if let Some(control) =
                        state.job_control.filter(|control| control.job_id == job.id)
                    {
                        view["requested"] = json!(control.action);
                    }
                    view
                })
                .collect::<Vec<_>>()
        ))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct JobInput {
    action: JobAction,
}

pub(super) async fn control_job(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(input): Json<JobInput>,
) -> Response {
    done(move || web.app().control_job(id, input.action)).await
}

pub(super) async fn clear_jobs(State(web): State<Web>) -> Response {
    done(move || web.app().clear_jobs()).await
}

#[derive(Deserialize)]
pub(super) struct ScheduleInput {
    enabled: bool,
    interval_seconds: u64,
    /// A cron expression; missing or empty means the interval.
    #[serde(default)]
    cron: Option<String>,
}

pub(super) async fn schedule(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app().schedule(web.sync_interval_seconds)?))).await
}

pub(super) async fn set_schedule(
    State(web): State<Web>,
    Json(input): Json<ScheduleInput>,
) -> Response {
    work(move || {
        Ok(json!(web.app().set_schedule(
            input.enabled,
            input.interval_seconds,
            input.cron.as_deref()
        )?))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct LibraryInput {
    path: PathBuf,
}

pub(super) async fn library_dir(State(web): State<Web>) -> Response {
    work(move || Ok(json!({"path": web.app().library_dir()}))).await
}

pub(super) async fn move_library(
    State(web): State<Web>,
    Json(input): Json<LibraryInput>,
) -> Response {
    work(move || Ok(json!({"id": web.app().queue_library_move(input.path)?}))).await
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
