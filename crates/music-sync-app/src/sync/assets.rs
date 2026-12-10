//! Files for listed videos: downloading, tagging and recording what was saved.

use music_sync_core::{Metadata, plausible_replacement, variant_tokens, verified_album};

use crate::{
    App,
    model::{Artwork, Asset, CandidateStatus, Recording, State},
    ports::{Error, Result},
};

impl App {
    pub(super) fn ensure_asset(
        &self,
        state: &mut State,
        original: &str,
        title: Option<&str>,
    ) -> Result<()> {
        let (approved, selected) = selected_track(state, original);
        if self.keep_existing(state, original, selected.clone())? {
            return Ok(());
        }
        let recording = match self.read_track(state, &selected) {
            Ok(recording) => recording,
            Err(Error::Unavailable) => {
                if let Some(chosen) = &approved {
                    // A video chosen by ID that YouTube does not know, such as a mistyped one,
                    // goes back to the owner.
                    state.candidates.retain(|candidate| {
                        candidate.source_track_id != *original
                            || candidate.track_id != *chosen
                            || candidate.title != candidate.track_id
                    });
                    self.store.save(state)?;
                    return Err(Error::Unavailable);
                }
                let reference = state
                    .assets
                    .get(&selected)
                    .or_else(|| state.assets.get(original))
                    .cloned();
                return self.find_replacement(state, original, title, reference.as_ref(), None);
            }
            Err(error) => return Err(error),
        };
        if let Some(chosen) = &approved {
            describe_chosen(state, original, chosen, &recording.metadata);
        }
        let original_metadata = recording.metadata.clone();
        let recording = self.album_version(state, original, recording)?;
        match self.save_recording(state, original, recording) {
            Err(Error::Unavailable) if approved.is_none() => {
                let reference = state.assets.get(original).cloned();
                self.find_replacement(
                    state,
                    original,
                    title,
                    reference.as_ref(),
                    Some(original_metadata),
                )
            }
            result => result,
        }
    }

    /// Finishes the work a file in the library still waits for: new metadata, new tags and
    /// the alias of a replacement. False when the file is missing.
    fn keep_existing(&self, state: &mut State, original: &str, selected: String) -> Result<bool> {
        if state
            .assets
            .get(&selected)
            .is_some_and(|asset| asset.refresh_pending && self.media.present(&asset.path))
        {
            self.refresh_metadata(state, &selected)?;
        }
        let Some(asset) = state
            .assets
            .get_mut(&selected)
            .filter(|asset| self.media.present(&asset.path))
        else {
            return Ok(false);
        };
        let mut changed = false;
        if asset.retag_pending {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits {
                edit.apply_for_file(&mut metadata);
            }
            self.media.retag(&asset.path, &selected, &metadata)?;
            asset.retag_pending = false;
            changed = true;
        }
        if selected != original && state.aliases.get(original) != Some(&selected) {
            state.aliases.insert(original.to_owned(), selected);
            changed = true;
        }
        if changed {
            self.store.save(state)?;
        }
        Ok(true)
    }

    /// The album version of a music video, when a search finds one with the same tracks;
    /// otherwise `recording` itself.
    fn album_version(
        &self,
        state: &mut State,
        original: &str,
        recording: Recording,
    ) -> Result<Recording> {
        let Some(artist) = recording.metadata.artist.as_deref().filter(|_| {
            recording.id == original
                && !recording.album_audio
                && recording.metadata.album.is_none()
                && variant_tokens(&recording.metadata).is_empty()
        }) else {
            return Ok(recording);
        };
        let query = format!("{artist} {} album audio", recording.metadata.title);
        let candidates = match self.paced(state, || self.media.search(&query)) {
            Ok(candidates) => candidates,
            Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
            Err(_) => return Ok(recording),
        };
        for item in candidates
            .into_iter()
            .filter(|item| item.id != original)
            .take(3)
        {
            if !plausible_replacement(&recording.metadata, &item.metadata) {
                continue;
            }
            match self.read_track(state, &item.id) {
                Ok(candidate)
                    if candidate.album_audio
                        && verified_album(&recording.metadata, &candidate.metadata) =>
                {
                    return Ok(candidate);
                }
                Err(error) if error.pauses_sync() || error == Error::Storage => {
                    return Err(error);
                }
                _ => {}
            }
        }
        Ok(recording)
    }

    /// Replaces the tags of a file with provider metadata, keeping its own lyrics when the
    /// provider has none. Owner edits still apply when the file is retagged. A new album
    /// brings a new cover if this service chose the old one, and a new single check.
    fn refresh_metadata(&self, state: &mut State, id: &str) -> Result<()> {
        let recording = match self.read_track(state, id) {
            Ok(recording) => Some(recording),
            Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
            Err(Error::Unavailable | Error::Invalid) => None,
            // Keep the request for the next sync after a transient failure.
            Err(_) => return Ok(()),
        };
        let asset = state.assets.get_mut(id).ok_or(Error::Storage)?;
        if let Some(recording) = recording {
            let mut metadata = recording.metadata;
            if metadata.lyrics.is_none() {
                metadata.lyrics.clone_from(&asset.metadata.lyrics);
            }
            if metadata.duration_secs.is_none() {
                metadata.duration_secs = asset.metadata.duration_secs;
            }
            let new_album = metadata.album != asset.metadata.album;
            asset.metadata = metadata;
            asset.retag_pending = true;
            asset.release_rule = 0;
            if new_album
                && matches!(
                    asset.artwork,
                    Some(Artwork::Youtube | Artwork::Deezer | Artwork::Thumbnail)
                )
            {
                let mut tags = asset.metadata.clone();
                if let Some(edit) = &asset.edits {
                    edit.apply_for_file(&mut tags);
                }
                let recording = Recording {
                    id: id.to_owned(),
                    album_audio: recording.album_audio,
                    metadata: tags,
                };
                // The file keeps its tags until the retag below; the new cover survives it.
                if let Ok(origin) = self.media.embed_artwork(&asset.path, &recording, true)
                    && origin != Artwork::Thumbnail
                {
                    asset.artwork = Some(origin);
                    asset.artwork_checked = Some(crate::epoch());
                }
            }
        }
        asset.refresh_pending = false;
        self.store.save(state)
    }

    fn save_recording(
        &self,
        state: &mut State,
        original: &str,
        recording: Recording,
    ) -> Result<()> {
        let id = recording.id.clone();
        if !state
            .assets
            .get(&id)
            .is_some_and(|asset| self.media.present(&asset.path))
        {
            let to_write_edits = state.assets.get(&id).and_then(|asset| asset.edits.clone());
            let mut to_write = recording.clone();
            if let Some(edit) = &to_write_edits {
                edit.apply_for_file(&mut to_write.metadata);
            }
            let acquire = || self.media.acquire(&to_write);
            let (path, fingerprint) = if self.media.reuses_inspection(&id) {
                self.paced_follow_up(state, acquire)?
            } else {
                self.paced(state, acquire)?
            };
            // The owner may have edited the tags during the download.
            let edits = state.assets.get(&id).and_then(|asset| asset.edits.clone());
            let retag_pending = edits.is_some() && edits != to_write_edits;
            // A playlist may add another upload of a song the library already holds. Its ID
            // proves nothing, so the new file is compared by audio, length and version, and a
            // match keeps the library's file: both IDs become aliases of it.
            if let Some(existing) = self
                .same_audio(state, &fingerprint, &recording.metadata)
                .filter(|existing| existing != &id)
            {
                // A file left behind only costs space; the sync goes on either way.
                let _ = self.files.remove_from(&self.files.root(), &path);
                if id != original {
                    state.aliases.insert(id, existing.clone());
                }
                if existing != original {
                    state.aliases.insert(original.to_owned(), existing);
                }
                return self.store.save(state);
            }
            // Only a fresh download knows whether it is YouTube Music album audio, whose
            // artwork comes first. A failed lookup is retried by `add_artwork`.
            let artwork = self.media.embed_artwork(&path, &to_write, false).ok();
            state.assets.insert(
                id.clone(),
                Asset {
                    id: id.clone(),
                    path,
                    metadata: recording.metadata,
                    edits,
                    retag_pending,
                    fingerprint,
                    refresh_pending: false,
                    artwork,
                    artwork_checked: artwork.map(|_| crate::epoch()),
                    release_rule: 0,
                    lyrics_checked: None,
                    loudness: None,
                    loudness_checked: false,
                },
            );
        }
        if id == original {
            state.aliases.remove(original);
        } else {
            state.aliases.insert(original.to_owned(), id);
        }
        self.store.save(state)
    }
}

/// Gives a replacement the owner chose by ID alone the title, artist and length YouTube lists.
fn describe_chosen(state: &mut State, original: &str, chosen: &str, metadata: &Metadata) {
    for candidate in &mut state.candidates {
        if candidate.source_track_id == original
            && candidate.track_id == chosen
            && candidate.title == candidate.track_id
            && !metadata.title.is_empty()
        {
            candidate.title.clone_from(&metadata.title);
            candidate.artist.clone_from(&metadata.artist);
            candidate.duration_secs = metadata.duration_secs;
        }
    }
}

/// The approved replacement of `original`, if any, and the video whose file stands for it.
fn selected_track(state: &State, original: &str) -> (Option<String>, String) {
    let approved = state
        .candidates
        .iter()
        .find(|candidate| {
            candidate.source_track_id == original && candidate.status == CandidateStatus::Approved
        })
        .map(|candidate| candidate.track_id.clone());
    let selected = approved
        .as_deref()
        .or_else(|| state.aliases.get(original).map(String::as_str))
        .unwrap_or(original)
        .to_owned();
    // An approved replacement whose audio the library already held is an alias itself.
    let selected = match &approved {
        Some(chosen) => state.aliases.get(chosen).cloned().unwrap_or(selected),
        None => selected,
    };
    (approved, selected)
}
