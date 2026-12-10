//! Audio and covers for the player.

use std::io::{Read, Seek, SeekFrom};

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use music_sync_app::{
    model::{Artwork, Asset},
    ports::Error,
};

use serde_json::json;

use super::{Web, blocked, done, failure, work};

/// Present once a sync embedded or found a cover. The version changes with the cover, so the
/// browser may keep the image for as long as the URL stays the same.
pub(super) fn track_cover_url(asset: &Asset) -> Option<String> {
    match asset.artwork? {
        Artwork::Missing => None,
        _ => Some(format!(
            "/api/library/{}/cover?v={}",
            asset.id,
            asset.artwork_checked.unwrap_or(0)
        )),
    }
}

/// Largest part of a file one response carries; players ask for the rest with later ranges.
const AUDIO_CHUNK: u64 = 4 * 1024 * 1024;

/// Streams a library track to the browser's player, with byte ranges for seeking.
pub(super) async fn track_audio(
    State(web): State<Web>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let part = blocked(move || {
        let path = web.app().track_file(&id)?;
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
        if size == 0 {
            return Ok((kind, 0, 0, 0, Vec::new(), false));
        }
        let (start, end) = match range.as_deref() {
            None => (0, size.saturating_sub(1)),
            Some(range) => byte_range(range, size).ok_or(Error::Invalid)?,
        };
        let end = end.min(start + AUDIO_CHUNK - 1);
        let mut bytes = vec![0; usize::try_from(end + 1 - start).map_err(|_| Error::Storage)?];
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
pub(super) fn byte_range(header: &str, size: u64) -> Option<(u64, u64)> {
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

/// Lyrics of one library track. The status leaves them out, because they are large.
pub(super) async fn track_lyrics(State(web): State<Web>, Path(id): Path<String>) -> Response {
    work(move || {
        let state = web.app().snapshot()?;
        let asset = state.assets.get(&id).ok_or(Error::NotFound)?;
        let mut metadata = asset.metadata.clone();
        if let Some(edit) = &asset.edits {
            edit.apply(&mut metadata);
        }
        Ok(json!({ "lyrics": metadata.lyrics }))
    })
    .await
}

pub(super) async fn track_cover(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match blocked(move || web.app().track_cover(&id)).await {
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

pub(super) async fn cover(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    match blocked(move || web.app().cover(id)).await {
        // The URL carries the cover's version, so the browser keeps the image until it changes.
        Ok(bytes) => match music_sync_adapters::local::image_type(&bytes) {
            Some(kind) => (
                [
                    (header::CONTENT_TYPE, kind),
                    (
                        header::CACHE_CONTROL,
                        "private, max-age=31536000, immutable",
                    ),
                ],
                bytes,
            )
                .into_response(),
            None => failure(Error::NotFound),
        },
        Err(error) => failure(error),
    }
}

/// An image the owner chose as a cover, in a format a cover may have.
fn chosen_image(body: &Bytes) -> Result<Vec<u8>, Error> {
    music_sync_adapters::local::image_type(body)
        .map(|_| body.to_vec())
        .ok_or(Error::Invalid)
}

/// Uses the uploaded image as the cover of a playlist.
pub(super) async fn set_cover(
    State(web): State<Web>,
    Path(id): Path<u64>,
    body: Bytes,
) -> Response {
    done(move || web.app().set_source_cover(id, &chosen_image(&body)?)).await
}

/// Goes back to the playlist's own cover or the collage of its tracks.
pub(super) async fn reset_cover(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app().reset_source_cover(id)).await
}

/// Shows the playlist's cover from YouTube.
pub(super) async fn use_youtube_cover(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app().use_youtube_cover(id)).await
}

/// Embeds the uploaded image as the cover of a library track.
pub(super) async fn set_track_cover(
    State(web): State<Web>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    done(move || web.app().set_track_cover(&id, &chosen_image(&body)?)).await
}

#[cfg(test)]
mod tests {
    use super::byte_range;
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
}
