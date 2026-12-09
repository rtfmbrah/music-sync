//! Single library tracks: their file, cover and metadata.

use music_sync_core::{MetadataEdit, video_id};

use crate::App;
use crate::ports::{Error, Result};

impl App {
    /// The audio file of a library track.
    pub fn track_file(&self, id: &str) -> Result<std::path::PathBuf> {
        self.media.track_file(id)
    }

    /// The preview of a library track's embedded cover.
    pub fn track_cover(&self, id: &str) -> Result<Vec<u8>> {
        self.media.track_cover(id)
    }

    pub fn cover(&self, id: u64) -> Result<Vec<u8>> {
        let state = self.snapshot()?;
        if !state
            .sources
            .get(&id)
            .is_some_and(|source| source.cover_ready)
        {
            return Err(Error::NotFound);
        }
        self.media.cover(id)
    }

    pub fn edit_metadata(&self, id: &str, edits: &MetadataEdit) -> Result<()> {
        let _lock = self.store.lock()?;
        let mut state = self.store.load()?;
        let asset = state.assets.get_mut(id).ok_or(Error::NotFound)?;
        if edits
            .title
            .as_ref()
            .is_some_and(|title| title.trim().is_empty())
        {
            return Err(Error::Invalid);
        }
        let mut current = asset.edits.clone().unwrap_or_default();
        for (next, stored) in [
            (&edits.title, &mut current.title),
            (&edits.artist, &mut current.artist),
            (&edits.album, &mut current.album),
            (&edits.genre, &mut current.genre),
            (&edits.lyrics, &mut current.lyrics),
        ] {
            if let Some(value) = next {
                *stored = Some(value.clone());
            }
        }
        let mut metadata = asset.metadata.clone();
        current.apply_for_file(&mut metadata);
        asset.edits = Some(current);
        asset.retag_pending = true;
        let path = asset.path.clone();
        // The saved override is the desired state. Sync reapplies it if tagging is interrupted.
        self.store.save(&state)?;
        self.media.retag(&path, id, &metadata)?;
        state
            .assets
            .get_mut(id)
            .ok_or(Error::Storage)?
            .retag_pending = false;
        self.store.save(&state)
    }

    /// Asks the next sync to read a track's tags from YouTube again, as when it was
    /// downloaded. Owner edits stay; a file without a video ID cannot be refreshed.
    pub fn refresh_tags(&self, id: &str) -> Result<()> {
        if !video_id(id) {
            return Err(Error::Invalid);
        }
        let _lock = self.store.lock()?;
        let mut state = self.store.load()?;
        state
            .assets
            .get_mut(id)
            .ok_or(Error::NotFound)?
            .refresh_pending = true;
        self.store.save(&state)
    }
}
