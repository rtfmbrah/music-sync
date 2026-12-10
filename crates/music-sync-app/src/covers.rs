//! Covers the owner chooses for playlists and tracks.

use music_sync_core::Kind;

use crate::App;
use crate::model::Artwork;
use crate::ports::{Error, Result};

/// Largest image the owner may choose as a cover.
pub const MAX_OWN_COVER: usize = 16 * 1024 * 1024;

impl App {
    /// The cover a source shows: the owner's, or the one from YouTube when the owner chose it.
    /// Without either, the Web UI shows a collage of the playlist's tracks.
    pub fn cover(&self, id: u64) -> Result<Vec<u8>> {
        let state = self.snapshot()?;
        let source = state.sources.get(&id).ok_or(Error::NotFound)?;
        self.cover_of(source)
    }

    pub(crate) fn cover_of(&self, source: &crate::model::Source) -> Result<Vec<u8>> {
        if source.own_cover {
            self.media.own_cover(source.id)
        } else if source.shows_youtube_cover() {
            self.media.cover(source.id)
        } else {
            Err(Error::NotFound)
        }
    }

    /// Shows the playlist's cover from YouTube, in place of a chosen image or the collage.
    pub fn use_youtube_cover(&self, id: u64) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|source| source.kind != Kind::Track && source.cover_ready)
                .ok_or(Error::NotFound)?;
            if !source.shows_youtube_cover() {
                source.own_cover = false;
                source.youtube_cover = true;
                source.cover_version += 1;
            }
            Ok(())
        })?;
        self.media.remove_own_cover(id)
    }

    /// Uses `image` as the cover of a playlist. The next sync publishes it to Navidrome, also
    /// in place of a cover an earlier sync published there.
    pub fn set_source_cover(&self, id: u64, image: &[u8]) -> Result<()> {
        if image.is_empty() || image.len() > MAX_OWN_COVER {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|source| source.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            self.media.store_own_cover(id, image)?;
            source.own_cover = true;
            source.cover_version += 1;
            Ok(())
        })
    }

    /// Goes back to the collage of the playlist's first tracks.
    pub fn reset_source_cover(&self, id: u64) -> Result<()> {
        self.change(|state| {
            let source = state.sources.get_mut(&id).ok_or(Error::NotFound)?;
            if source.has_cover() {
                source.own_cover = false;
                source.youtube_cover = false;
                source.cover_version += 1;
            }
            Ok(())
        })?;
        // The flag is saved first: a file left behind is never shown.
        self.media.remove_own_cover(id)
    }

    /// Embeds `image` as the cover of a library track. A sync keeps it.
    pub fn set_track_cover(&self, id: &str, image: &[u8]) -> Result<()> {
        if image.is_empty() || image.len() > MAX_OWN_COVER {
            return Err(Error::Invalid);
        }
        let _lock = self.store.lock()?;
        let mut state = self.store.load()?;
        let asset = state.assets.get_mut(id).ok_or(Error::NotFound)?;
        self.media.embed_own_cover(&asset.path, image)?;
        asset.artwork = Some(Artwork::Own);
        // The time doubles as the version in the cover's URL, so it always moves forward.
        let checked = asset.artwork_checked.map_or(0, |checked| checked + 1);
        asset.artwork_checked = Some(crate::epoch().max(checked));
        self.store.save(&state)
    }
}
