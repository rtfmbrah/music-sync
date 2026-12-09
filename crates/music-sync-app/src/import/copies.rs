//! Choosing among copies of one recording and the metadata they share.

use music_sync_core::{
    Metadata, close_fingerprint,
    import::{codec_rank, container_for, title_from_name},
    variant_tokens,
};

use crate::model::{Asset, ImportFile};

/// Which copies of one recording to import, keep as duplicates, or reject as truncated.
#[derive(Debug, PartialEq)]
pub(super) struct Choice<'a> {
    pub best: Option<&'a ImportFile>,
    pub duplicates: Vec<&'a ImportFile>,
    pub truncated: Vec<&'a ImportFile>,
    pub unsupported: Vec<&'a ImportFile>,
}

/// Chooses the copy to import among files of the same recording. A copy much shorter than the
/// longest one is an interrupted download. Among the rest the preferred codec wins, then the
/// higher bitrate; the path breaks ties so repeated runs choose the same file.
pub(super) fn choose<'a>(files: &[&'a ImportFile]) -> Choice<'a> {
    let longest = files.iter().filter_map(|file| file.duration_secs).max();
    let (truncated, complete): (Vec<&ImportFile>, Vec<&ImportFile>) = files
        .iter()
        .copied()
        .partition(|file| match (file.duration_secs, longest) {
            (Some(length), Some(longest)) => longest - length > 5.max(longest / 33),
            _ => false,
        });
    let (supported, unsupported): (Vec<&ImportFile>, Vec<&ImportFile>) = complete
        .into_iter()
        .partition(|file| container_for(&file.codec).is_some());
    let best = supported.iter().copied().max_by(|a, b| {
        (codec_rank(&a.codec), a.bitrate_kbps)
            .cmp(&(codec_rank(&b.codec), b.bitrate_kbps))
            .then_with(|| b.path.cmp(&a.path))
    });
    let duplicates = supported
        .into_iter()
        .filter(|file| !best.is_some_and(|best| std::ptr::eq(best, *file)))
        .collect();
    Choice {
        best,
        duplicates,
        truncated,
        unsupported,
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

/// The chosen copy's tags with gaps filled from the other copies: lyrics often sit beside only
/// one of them, and older downloads may carry tags the newer one lacks.
pub(super) fn group_metadata(best: &ImportFile, files: &[&ImportFile]) -> Metadata {
    let mut merged = best.clone();
    let metadata = &mut merged.metadata;
    for other in files.iter().filter(|file| !std::ptr::eq(**file, best)) {
        let other = &other.metadata;
        if metadata.title.trim().is_empty() {
            metadata.title.clone_from(&other.title);
        }
        for (field, value) in [
            (&mut metadata.artist, &other.artist),
            (&mut metadata.album, &other.album),
            (&mut metadata.album_artist, &other.album_artist),
            (&mut metadata.genre, &other.genre),
            (&mut metadata.lyrics, &other.lyrics),
        ] {
            if field.is_none() {
                field.clone_from(value);
            }
        }
        metadata.year = metadata.year.or(other.year);
        metadata.track_number = metadata.track_number.or(other.track_number);
        metadata.disc_number = metadata.disc_number.or(other.disc_number);
    }
    file_metadata(&merged)
}

/// Fingerprints alone do not establish identity: the duration and version hints must agree too.
pub(super) fn same_recording(asset: &Asset, fingerprint: &[u32], metadata: &Metadata) -> bool {
    same_length_and_version(asset, metadata) && close_fingerprint(&asset.fingerprint, fingerprint)
}

pub(super) fn same_length_and_version(asset: &Asset, metadata: &Metadata) -> bool {
    let durations_agree = match (asset.metadata.duration_secs, metadata.duration_secs) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 3,
        _ => false,
    };
    durations_agree && variant_tokens(&asset.metadata) == variant_tokens(metadata)
}

/// A track a dry run would import, kept only to compare later files with.
pub(super) fn planned_asset(id: String, metadata: Metadata, fingerprint: Vec<u32>) -> Asset {
    Asset {
        id,
        path: String::new(),
        metadata,
        edits: None,
        retag_pending: false,
        fingerprint,
        refresh_pending: false,
        artwork: None,
        artwork_checked: None,
        release_rule: 0,
        lyrics_checked: None,
    }
}
