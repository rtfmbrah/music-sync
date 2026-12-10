//! Sources and their playlists: adding, linking, editing and accepting changes.

use std::collections::{BTreeMap, BTreeSet};

use music_sync_core::{
    Kind, Link,
    playlist::{self, Overlay},
    video_id,
};

use crate::model::{EditEntry, Source, State};
use crate::ports::{Error, Result};
use crate::{App, occurrence};

impl App {
    pub fn add_source(&self, kind: Kind, url: &str, name: Option<String>) -> Result<Source> {
        let link = Link::parse(kind, url).ok_or(Error::Invalid)?;
        self.change(|state| {
            check_duplicate(state, &link, None)?;
            let id = state.allocate();
            let source = Source {
                id,
                kind,
                url: link.url(),
                provider_id: link.id,
                name: checked_name(name)?,
                upstream_title: None,
                cover_ready: false,
                cover_origin: None,
                own_cover: false,
                youtube_cover: false,
                cover_version: 0,
                upstream: Vec::new(),
                effective: Vec::new(),
                overlay: Overlay::default(),
                listed_titles: BTreeMap::new(),
                listed_details: BTreeMap::new(),
                navidrome_id: None,
                published: Vec::new(),
                pending: None,
                pending_creation: false,
                published_cover: None,
                has_snapshot: false,
                suspect_snapshot: None,
                accept_suspect: false,
                revision: 0,
                remote_conflict: false,
                manual_only: false,
            };
            state.sources.insert(id, source.clone());
            Ok(source)
        })
    }

    pub fn update_source(
        &self,
        id: u64,
        kind: Kind,
        url: &str,
        name: Option<String>,
    ) -> Result<Source> {
        let link = Link::parse(kind, url).ok_or(Error::Invalid)?;
        self.change(|state| {
            check_duplicate(state, &link, Some(id))?;
            let source = state.sources.get_mut(&id).ok_or(Error::NotFound)?;
            if source.kind != kind {
                return Err(Error::Conflict);
            }
            if source.provider_id != link.id {
                state.resume_occurrences.remove(&id);
                state.unavailable_during_resume.remove(&id);
                source.provider_id.clone_from(&link.id);
                source.cover_ready = false;
                source.cover_origin = None;
                source.has_snapshot = false;
                source.suspect_snapshot = None;
                source.accept_suspect = false;
                source.revision += 1;
            }
            source.url = link.url();
            source.name = checked_name(name)?;
            Ok(source.clone())
        })
    }

    /// Leaves source `id` out of scheduled syncs, or takes it back in. The owner can still
    /// sync it by hand, alone or with all sources.
    pub fn set_manual_only(&self, id: u64, manual_only: bool) -> Result<Source> {
        self.change(|state| {
            let source = state.sources.get_mut(&id).ok_or(Error::NotFound)?;
            source.manual_only = manual_only;
            Ok(source.clone())
        })
    }

    pub fn remove_source(&self, id: u64) -> Result<()> {
        self.change(|state| {
            state.sources.remove(&id).ok_or(Error::NotFound)?;
            state.resume_occurrences.remove(&id);
            state.unavailable_during_resume.remove(&id);
            state
                .continuations
                .retain(|pending| pending.source_id != Some(id));
            Ok(())
        })?;
        // The source is gone; a cover file left behind is never shown.
        let _ = self.media.remove_own_cover(id);
        Ok(())
    }

    pub fn edit_playlist(&self, source_id: u64, tracks: &[String]) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&source_id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if tracks.len() > 50_000
                || tracks.iter().any(|id| {
                    !video_id(id)
                        && !state.assets.contains_key(id)
                        && !source.effective.iter().any(|e| &e.track_id == id)
                })
            {
                return Err(Error::Invalid);
            }
            let edited = playlist::align(&source.effective, tracks, || occurrence("local"));
            source.overlay = playlist::observe(&source.overlay, &source.effective, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            Ok(())
        })
    }

    pub fn edit_playlist_exact(
        &self,
        source_id: u64,
        revision: u64,
        entries: Vec<EditEntry>,
    ) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&source_id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if source.revision != revision {
                return Err(Error::Conflict);
            }
            if entries.len() > 50_000 {
                return Err(Error::Invalid);
            }
            let before = source
                .effective
                .iter()
                .map(|entry| (&entry.id, &entry.track_id))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut ids = BTreeSet::new();
            let edited = entries
                .into_iter()
                .map(|entry| {
                    let id = match entry.id {
                        Some(id)
                            if before.get(&id) == Some(&&entry.track_id)
                                && ids.insert(id.clone()) =>
                        {
                            id
                        }
                        None if video_id(&entry.track_id)
                            || state.assets.contains_key(&entry.track_id) =>
                        {
                            occurrence("local")
                        }
                        _ => return Err(Error::Invalid),
                    };
                    Ok(playlist::Entry {
                        id,
                        track_id: entry.track_id,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            source.overlay = playlist::observe(&source.overlay, &source.effective, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            Ok(())
        })
    }

    pub fn reset_playlist(&self, id: u64, revision: Option<u64>) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if revision.is_some_and(|revision| revision != source.revision) {
                return Err(Error::Conflict);
            }
            source.overlay = Overlay::default();
            source.effective = source.upstream.clone();
            source.revision += 1;
            Ok(())
        })
    }

    pub fn accept_snapshot(&self, id: u64, revision: Option<u64>) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if source.suspect_snapshot.is_none()
                || revision.is_some_and(|revision| revision != source.revision)
            {
                return Err(Error::Conflict);
            }
            source.accept_suspect = true;
            Ok(())
        })
    }

    pub fn accept_remote_state(&self, id: u64) -> Result<()> {
        let target = self.target.as_deref().ok_or(Error::Invalid)?;
        // A sync publishes the same playlists, so this waits until none runs.
        let _job = self.store.job_lock()?;
        self.change(|state| {
            let mut source = state.sources.get(&id).cloned().ok_or(Error::NotFound)?;
            if source.pending.is_none() || source.navidrome_id.is_none() {
                return Err(Error::Conflict);
            }
            source.pending = None;
            source.remote_conflict = false;
            self.read_remote(state, &mut source, target)
        })
    }
}

fn checked_name(name: Option<String>) -> Result<Option<String>> {
    let name = name
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if name
        .as_ref()
        .is_some_and(|value| value.len() > 200 || value.chars().any(char::is_control))
    {
        return Err(Error::Invalid);
    }
    Ok(name)
}

fn check_duplicate(state: &State, link: &Link, id: Option<u64>) -> Result<()> {
    if state.sources.values().any(|source| {
        Some(source.id) != id && source.kind == link.kind && source.provider_id == link.id
    }) {
        return Err(Error::Conflict);
    }
    Ok(())
}
