//! Imported M3U playlists become local playlists, or update the source with their name.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use music_sync_core::{
    Kind,
    import::playlist_key,
    playlist::{self, Overlay},
};

use super::display;
use crate::{
    App,
    model::{ImportPlaylist, ImportReport, PlaylistImport, PlaylistItem, Source, State},
    occurrence,
};

impl App {
    pub(super) fn import_playlist(
        state: &mut State,
        list: &ImportPlaylist,
        key: &str,
        mapped: &HashMap<&Path, String>,
    ) -> PlaylistImport {
        let mut tracks = Vec::new();
        let mut unresolved = 0;
        for item in &list.items {
            match item {
                PlaylistItem::File(path) => match mapped.get(path.as_path()) {
                    Some(id) => tracks.push(id.clone()),
                    None => unresolved += 1,
                },
                PlaylistItem::Video(id) => tracks.push(id.clone()),
                PlaylistItem::Missing(_) => unresolved += 1,
            }
        }
        let mut result = PlaylistImport {
            name: list.name.clone(),
            entries: list.items.len(),
            matched: tracks.len(),
            missing: unresolved,
            action: String::new(),
        };
        let existing = state.sources.values_mut().find(|source| {
            playlist_key(source.display_name()) == key && source.kind != Kind::Track
        });
        match existing {
            Some(source) if source.kind == Kind::Playlist => {
                result.action = format!("Matches YouTube source #{}; left unchanged", source.id);
            }
            _ if tracks.is_empty() => {
                result.action = "No tracks could be matched; skipped".into();
            }
            Some(source) => {
                result.action = format!("Updates local playlist #{}", source.id);
                let entries = playlist::align(&source.upstream, &tracks, || occurrence("import"));
                source.upstream = entries;
                source.effective = playlist::merge(&source.upstream, &source.overlay);
                source.revision += 1;
            }
            None => {
                let id = state.allocate();
                let upstream = playlist::align(&[], &tracks, || occurrence("import"));
                state
                    .sources
                    .insert(id, local_source(id, list, key, upstream));
                result.action = format!("Created local playlist #{id}");
            }
        }
        result
    }
}

fn local_source(
    id: u64,
    list: &ImportPlaylist,
    key: &str,
    upstream: Vec<playlist::Entry>,
) -> Source {
    Source {
        id,
        kind: Kind::Local,
        url: display(&list.path),
        provider_id: key.to_owned(),
        name: Some(list.name.clone()),
        upstream_title: None,
        cover_ready: false,
        cover_origin: None,
        own_cover: false,
        cover_version: 0,
        effective: upstream.clone(),
        upstream,
        overlay: Overlay::default(),
        listed_titles: BTreeMap::default(),
        listed_details: BTreeMap::default(),
        navidrome_id: None,
        published: Vec::new(),
        pending: None,
        pending_creation: false,
        published_cover: None,
        has_snapshot: true,
        suspect_snapshot: None,
        accept_suspect: false,
        revision: 0,
        remote_conflict: false,
    }
}

/// What a pass over the Incoming folder did, in a few words.
pub(super) fn incoming_summary(report: &ImportReport) -> String {
    let mut parts = vec![format!("{} added", report.imported)];
    if report.already_in_library > 0 {
        parts.push(format!(
            "{} already in the library",
            report.already_in_library
        ));
    }
    if !report.playlists.is_empty() {
        parts.push(crate::count(
            report.playlists.len(),
            "playlist",
            "playlists",
        ));
    }
    if !report.problems.is_empty() {
        parts.push(crate::count(report.problems.len(), "problem", "problems"));
    }
    parts.join(", ")
}

pub(super) fn summary(report: &ImportReport) -> String {
    let lead = "Incoming folder";
    format!(
        "{lead}: {} audio files, {} recordings, {} {}, {} already in the library, {} duplicates, {} playlists, {} problems.",
        report.audio_files,
        report.recordings,
        report.imported,
        "added",
        report.already_in_library,
        report.duplicates,
        report.playlists.len(),
        report.problems.len(),
    )
}
