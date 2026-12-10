//! The review list, replacements and metadata edits.

use axum::{
    Json,
    extract::{Path, Query, State},
    response::Response,
};
use music_sync_app::ports::Error;
use music_sync_core::MetadataEdit;
use serde::Deserialize;
use serde_json::json;

use super::{Web, done, failure, work};

pub(super) async fn review(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app().review()?))).await
}

pub(super) async fn candidates(State(web): State<Web>) -> Response {
    work(move || Ok(json!(web.app().snapshot()?.candidates))).await
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ReviewAction {
    Approve,
    Dismiss,
}

#[derive(Deserialize)]
pub(super) struct Review {
    action: ReviewAction,
}

pub(super) async fn candidate_action(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(review): Json<Review>,
) -> Response {
    done(move || {
        web.app()
            .candidate_action(id, matches!(review.action, ReviewAction::Approve))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Replacement {
    video: String,
}

pub(super) async fn replace_track(
    State(web): State<Web>,
    Path(track): Path<String>,
    Json(replacement): Json<Replacement>,
) -> Response {
    work(move || Ok(json!(web.app().replace_track(&track, &replacement.video)?))).await
}

#[derive(Deserialize)]
pub(super) struct LibraryChoice {
    track: String,
}

pub(super) async fn replace_from_library(
    State(web): State<Web>,
    Path(track): Path<String>,
    Json(choice): Json<LibraryChoice>,
) -> Response {
    work(move || {
        Ok(json!(
            web.app()
                .replace_with_library_track(&track, &choice.track)?
        ))
    })
    .await
}

/// Long mixes run to a few hundred megabytes.
pub(super) const MAX_UPLOAD: usize = 2 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
pub(super) struct UploadQuery {
    /// The file's name on the owner's computer; only its extension is kept.
    name: String,
}

/// Streams an uploaded audio file into a private folder, then hands it to the application,
/// which copies it into the library. The folder is removed afterwards.
pub(super) async fn upload_replacement(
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
        let chosen = web.app().replace_with_file(&track, folder.path());
        drop(folder);
        Ok(json!(chosen?))
    })
    .await
}

pub(super) async fn search_replacements(
    State(web): State<Web>,
    Path(track): Path<String>,
) -> Response {
    work(move || Ok(json!({"found": web.app().search_replacements(&track)?}))).await
}

pub(super) async fn edit_metadata(
    State(web): State<Web>,
    Path(id): Path<String>,
    Json(edits): Json<MetadataEdit>,
) -> Response {
    done(move || web.app().edit_metadata(&id, &edits)).await
}
