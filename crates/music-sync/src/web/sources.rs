//! Sources and playlists.

use axum::{
    Json,
    extract::{Path, Query, State},
    response::Response,
};
use music_sync_app::{
    model::{self, EditEntry, Source},
    ports::Error,
};
use music_sync_core::{Kind, Link, playlist::Overlay};
use serde::Deserialize;
use serde_json::{Value, json};

use super::media::track_cover_url;
use super::{Web, done, work};

fn source_view(source: &Source) -> Value {
    json!({"id":source.id, "kind":source.kind, "url":source.url, "name":source.name.as_deref().or(source.upstream_title.as_deref()), "cover_url":cover_url(source), "own_cover":source.own_cover, "youtube_cover":youtube_cover(source), "manual_only":source.manual_only})
}

/// Which cover a playlist offers from YouTube: `null` when YouTube has none, else whether it
/// is the one shown.
fn youtube_cover(source: &Source) -> Option<bool> {
    (source.kind != Kind::Track && source.cover_ready).then(|| source.shows_youtube_cover())
}

/// The playlist's cover, versioned so the browser fetches a changed one.
fn cover_url(source: &Source) -> Option<String> {
    source.has_cover().then(|| {
        format!(
            "/api/sources/{}/cover?v={}",
            source.id, source.cover_version
        )
    })
}

/// For a playlist without a cover, the covers of its first four tracks that have one.
fn collage(state: &model::State, source: &Source) -> Vec<String> {
    if source.has_cover() || source.kind == Kind::Track {
        return Vec::new();
    }
    let mut covers = Vec::new();
    for entry in &source.effective {
        let id = state
            .aliases
            .get(&entry.track_id)
            .unwrap_or(&entry.track_id);
        if let Some(url) = state.assets.get(id).and_then(track_cover_url)
            && !covers.contains(&url)
        {
            covers.push(url);
            if covers.len() == 4 {
                break;
            }
        }
    }
    covers
}

pub(super) async fn sources(State(web): State<Web>) -> Response {
    work(move || {
        let state = web.app().snapshot()?;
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
                    view["collage"] = json!(collage(&state, source));
                    // A single track shows its own cover, chosen like that of any library track.
                    if source.kind == Kind::Track && !source.has_cover() {
                        let id = state
                            .aliases
                            .get(&source.provider_id)
                            .unwrap_or(&source.provider_id);
                        view["cover_url"] = json!(state.assets.get(id).and_then(track_cover_url));
                    }
                    view
                })
                .collect::<Vec<_>>()
        ))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct SourceInput {
    /// Read from the link when left out.
    #[serde(default)]
    kind: Option<Kind>,
    url: String,
    name: Option<String>,
    /// Whether scheduled syncs leave the source out; unchanged when left out.
    #[serde(default)]
    manual_only: Option<bool>,
}

impl SourceInput {
    fn kind(&self) -> Result<Kind, Error> {
        self.kind
            .or_else(|| Link::detect(&self.url).map(|link| link.kind))
            .ok_or(Error::Invalid)
    }
}

pub(super) async fn add_source(State(web): State<Web>, Json(input): Json<SourceInput>) -> Response {
    work(move || {
        let source = web
            .app()
            .add_source(input.kind()?, &input.url, input.name.clone())?;
        Ok(source_view(&match input.manual_only {
            Some(manual_only) => web.app().set_manual_only(source.id, manual_only)?,
            None => source,
        }))
    })
    .await
}

pub(super) async fn update_source(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(input): Json<SourceInput>,
) -> Response {
    work(move || {
        let source = web
            .app()
            .update_source(id, input.kind()?, &input.url, input.name.clone())?;
        Ok(source_view(&match input.manual_only {
            Some(manual_only) => web.app().set_manual_only(id, manual_only)?,
            None => source,
        }))
    })
    .await
}

pub(super) async fn remove_source(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app().remove_source(id)).await
}

pub(super) async fn playlist(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    work(move || {
        let state = web.app().snapshot()?;
        let source = state.sources.get(&id).filter(|source| source.kind != Kind::Track).ok_or(Error::NotFound)?;
        let entries = |items: &[music_sync_core::playlist::Entry]| items.iter().map(|entry| {
            let asset = state.assets.get(state.aliases.get(&entry.track_id).unwrap_or(&entry.track_id));
            let title = asset.and_then(|asset| asset.edits.as_ref().and_then(|edit| edit.title.as_ref()).or(Some(&asset.metadata.title))).or_else(|| source.listed_titles.get(&entry.track_id));
            json!({"id":entry.id,"track_id":entry.track_id,"asset":asset.map(|asset| &asset.id),"title":title,"cover_url":asset.and_then(track_cover_url),"missing":missing(&state, &entry.track_id, asset.is_some())})
        }).collect::<Vec<_>>();
        Ok(json!({"upstream":entries(&source.upstream),"effective":entries(&source.effective),"has_overlay":source.overlay != Overlay::default(),"cover_url":cover_url(source),"own_cover":source.own_cover,"youtube_cover":youtube_cover(source),"collage":collage(&state, source),"revision":source.revision.to_string(),"suspect_count":source.suspect_snapshot.as_ref().map(Vec::len),"remote_conflict":source.remote_conflict}))
    }).await
}

/// Why an entry is not in the library: YouTube reported the video unavailable, or no sync has
/// downloaded it yet. Entries from the music server are there by definition.
fn missing(state: &model::State, track_id: &str, in_library: bool) -> Option<&'static str> {
    if in_library || !music_sync_core::video_id(track_id) {
        None
    } else if state.unavailable_tracks.contains_key(track_id) {
        Some("unavailable")
    } else {
        Some("pending")
    }
}

#[derive(Deserialize)]
pub(super) struct PlaylistEdit {
    revision: String,
    entries: Vec<EditEntry>,
}

#[derive(Deserialize)]
pub(super) struct Revision {
    revision: u64,
}

pub(super) async fn edit_playlist(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Json(input): Json<PlaylistEdit>,
) -> Response {
    done(move || {
        web.app().edit_playlist_exact(
            id,
            input.revision.parse().map_err(|_| Error::Invalid)?,
            input.entries,
        )
    })
    .await
}

pub(super) async fn reset_playlist(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Query(input): Query<Revision>,
) -> Response {
    done(move || web.app().reset_playlist(id, Some(input.revision))).await
}

pub(super) async fn accept_snapshot(
    State(web): State<Web>,
    Path(id): Path<u64>,
    Query(input): Query<Revision>,
) -> Response {
    done(move || web.app().accept_snapshot(id, Some(input.revision))).await
}

pub(super) async fn accept_remote(State(web): State<Web>, Path(id): Path<u64>) -> Response {
    done(move || web.app().accept_remote_state(id)).await
}

#[cfg(test)]
mod tests {
    use music_sync_app::model::{State, UnavailableTrack};

    use super::missing;

    #[test]
    fn an_entry_outside_the_library_says_why() {
        let mut state = State::default();
        state
            .unavailable_tracks
            .insert("bbbbbbbbbbb".to_owned(), UnavailableTrack::default());
        assert_eq!(missing(&state, "aaaaaaaaaaa", true), None);
        assert_eq!(missing(&state, "aaaaaaaaaaa", false), Some("pending"));
        assert_eq!(missing(&state, "bbbbbbbbbbb", false), Some("unavailable"));
        assert_eq!(missing(&state, "nav:song-1", false), None);
    }
}
