//! Playlist files in the library's `_playlists` folder, which media servers such as Navidrome
//! import. Each playlist becomes one file listing its downloaded tracks in playlist order; a single
//! track added as a source gets none, since a one-song playlist only clutters the server. A file
//! is written again only when its content changed, and files of removed sources are deleted.

use std::collections::BTreeMap;

use music_sync_core::{Kind, m3u};

use crate::{App, model::State, ports::Result, sync::asset_for};

impl App {
    /// Brings the playlist files in line with the sources. A file that cannot be written stays
    /// marked as outdated, so the next change or sync tries it again.
    /// Writes the playlist files after a saved change. One that cannot be written is tried
    /// again with the next change, and the sync log says why it is missing until then.
    pub(crate) fn refresh_playlist_files(&self, state: &mut State) {
        if let Err(error) = self.write_playlist_files(state) {
            self.events
                .note(&format!("Playlist files could not be written: {error}"));
        }
    }

    pub(crate) fn write_playlist_files(&self, state: &mut State) -> Result<()> {
        if !self.files.writes_playlists() {
            return Ok(());
        }
        let wanted = self.playlist_contents(state);
        let mut failed = None;
        for file in state
            .playlist_files
            .keys()
            .filter(|file| !wanted.contains_key(*file))
            .cloned()
            .collect::<Vec<_>>()
        {
            match self.files.remove_playlist(&file) {
                Ok(()) => {
                    state.playlist_files.remove(&file);
                }
                Err(error) => failed = Some(error),
            }
        }
        for (file, content) in wanted {
            if state.playlist_files.get(&file) == Some(&content) {
                continue;
            }
            match self.files.write_playlist(&file, &content) {
                Ok(()) => {
                    state.playlist_files.insert(file, content);
                }
                Err(error) => failed = Some(error),
            }
        }
        self.store.save(state)?;
        failed.map_or(Ok(()), Err)
    }

    /// The file name and content for every playlist. Names that clash get the source number.
    fn playlist_contents(&self, state: &State) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        for source in state
            .sources
            .values()
            .filter(|source| source.kind != Kind::Track)
        {
            let name = source.display_name();
            let mut file = m3u::file_name(name);
            if files.contains_key(&file) {
                file = m3u::file_name(&format!("{name} ({})", source.id));
            }
            let paths: Vec<&str> = source
                .effective
                .iter()
                .filter_map(|entry| asset_for(state, &entry.track_id))
                .filter(|asset| self.media.present(&asset.path))
                .map(|asset| asset.path.as_str())
                .collect();
            files.insert(file, m3u::render(name, &paths));
        }
        files
    }
}
