//! Audio files the owner adds by hand, such as a replacement uploaded in the review.
//!
//! A file whose audio the library already holds is not copied again: it is compared with the
//! library by audio fingerprint, duration and version hints. A new file is copied into the
//! library's own layout and tagged.

use music_sync_core::{Metadata, close_fingerprint, import::title_from_name, variant_tokens};

use crate::{
    App,
    model::{Asset, ImportFile, State},
    ports::Result,
};

impl App {
    /// The library track with the same audio, length and version as a new file. Library tracks
    /// downloaded before fingerprints were kept get one from their file when their length and
    /// version agree.
    pub(crate) fn same_audio(
        &self,
        state: &mut State,
        fingerprint: &[u32],
        metadata: &Metadata,
    ) -> Option<String> {
        if fingerprint.is_empty() {
            return None;
        }
        let root = self.files.root();
        let alike: Vec<String> = state
            .assets
            .values()
            .filter(|asset| {
                same_length_and_version(asset, metadata) && self.media.present(&asset.path)
            })
            .map(|asset| asset.id.clone())
            .collect();
        for id in alike {
            let Some(asset) = state.assets.get_mut(&id) else {
                continue;
            };
            let stored = if asset.fingerprint.is_empty() {
                match self.files.fingerprint(&root.join(&asset.path)) {
                    Ok(found) => {
                        asset.fingerprint = found;
                        asset.fingerprint.clone()
                    }
                    Err(_) => continue,
                }
            } else {
                asset.fingerprint.clone()
            };
            if close_fingerprint(&stored, fingerprint) {
                return Some(id);
            }
        }
        None
    }

    /// Copies `file` into the library as track `id`, with the owner's earlier edits applied.
    pub(crate) fn add_file(
        &self,
        state: &mut State,
        file: &ImportFile,
        metadata: Metadata,
        id: &str,
        fingerprint: Vec<u32>,
    ) -> Result<()> {
        let edits = state.assets.get(id).and_then(|asset| asset.edits.clone());
        let mut tagged = metadata.clone();
        if let Some(edit) = &edits {
            edit.apply_for_file(&mut tagged);
        }
        let path = self.files.import(file, id, &tagged)?;
        state.assets.insert(
            id.to_owned(),
            Asset {
                id: id.to_owned(),
                path,
                metadata,
                edits,
                retag_pending: false,
                fingerprint,
                refresh_pending: false,
                artwork: None,
                artwork_checked: None,
                release_rule: 0,
                lyrics_checked: None,
                loudness: None,
                loudness_checked: false,
            },
        );
        Ok(())
    }
}

/// Tags read from the file, completed from its name when they have no title.
pub(crate) fn file_metadata(file: &ImportFile) -> Metadata {
    let mut metadata = file.metadata.clone();
    if metadata.title.trim().is_empty() {
        let stem = file
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (artist, title) = title_from_name(&stem);
        metadata.title = title;
        if metadata.artist.is_none() {
            metadata.artist = artist;
        }
    }
    if metadata.duration_secs.is_none() {
        metadata.duration_secs = file.duration_secs;
    }
    metadata
}

fn same_length_and_version(asset: &Asset, metadata: &Metadata) -> bool {
    let durations_agree = match (asset.metadata.duration_secs, metadata.duration_secs) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 3,
        _ => false,
    };
    durations_agree && variant_tokens(&asset.metadata) == variant_tokens(metadata)
}
