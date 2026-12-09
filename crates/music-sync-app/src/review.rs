//! The review list: missing tracks, suggested replacements and the owner's choices.

use music_sync_core::{Kind, Metadata, import::video_id_from_text, likely_same_song, video_id};
use uuid::Uuid;

use crate::model::{Candidate, CandidateStatus, Review, State};
use crate::ports::{Error, Result};
use crate::{App, import, model, sync};

impl App {
    /// The suggested replacements grouped by the track they replace: tracks still waiting
    /// for a decision first, then the most recently suggested.
    pub fn review(&self) -> Result<Vec<Review>> {
        let state = self.store.load()?;
        let mut groups: Vec<Review> = Vec::new();
        for candidate in state.candidates.iter().rev() {
            let original = &candidate.source_track_id;
            let index =
                if let Some(index) = groups.iter().position(|group| &group.track_id == original) {
                    index
                } else {
                    groups.push(review_group(&state, original));
                    groups.len() - 1
                };
            let group = &mut groups[index];
            group.duration_secs = group.duration_secs.or(candidate.original_duration_secs);
            group.candidates.push(candidate.clone());
        }
        // Searches before the title rule kept videos that only shared a word with the
        // track. Once dismissed they only bury the real options, so they are left out.
        for group in &mut groups {
            let Some(title) = group.title.clone().filter(|title| !title.starts_with('[')) else {
                continue;
            };
            // The same reference the search used: a channel counts as the artist only when
            // it is YouTube Music's own "- Topic" upload.
            let listed = sync::listed_details(&state, &group.track_id);
            let reference = Metadata {
                title,
                artist: if state.assets.contains_key(&group.track_id) {
                    group.artist.clone()
                } else {
                    listed
                        .filter(|details| details.artist_is_known())
                        .and_then(|details| details.artist())
                        .map(str::to_owned)
                },
                duration_secs: group.duration_secs,
                ..Metadata::default()
            };
            let before = group.candidates.len();
            group.candidates.retain(|candidate| {
                candidate.status != CandidateStatus::Dismissed
                    || likely_same_song(
                        &reference,
                        &Metadata {
                            title: candidate.title.clone(),
                            artist: candidate.artist.clone(),
                            duration_secs: candidate.duration_secs,
                            ..Metadata::default()
                        },
                    )
            });
            group.hidden = before - group.candidates.len();
        }
        // A missing track the search found nothing for, such as a deleted video whose title
        // is gone, still needs a replacement chosen by hand.
        for original in state.unavailable_tracks.keys() {
            let missing = !state.assets.contains_key(
                state
                    .aliases
                    .get(original)
                    .map_or(original.as_str(), String::as_str),
            );
            if missing && !groups.iter().any(|group| &group.track_id == original) {
                let group = review_group(&state, original);
                if !group.sources.is_empty() {
                    groups.push(group);
                }
            }
        }
        // A track whose audio is back in the library, for example by an import of the same
        // song under another video, is no longer missing unless a replacement was chosen.
        groups.retain(|group| {
            group
                .candidates
                .iter()
                .any(|candidate| candidate.status == CandidateStatus::Approved)
                || !state
                    .assets
                    .get(
                        state
                            .aliases
                            .get(&group.track_id)
                            .map_or(group.track_id.as_str(), String::as_str),
                    )
                    .is_some_and(|asset| self.media.present(&asset.path))
        });
        // A stable sort keeps the newest first within each half.
        groups.sort_by_key(|group| !group.open());
        Ok(groups)
    }

    /// Searches for replacements of a missing track now instead of at its next check, and
    /// returns how many new suggestions wait for a decision. Like a sync, it searches only
    /// when no suggestion is pending or approved and never offers a dismissed video again.
    pub fn search_replacements(&self, original: &str) -> Result<usize> {
        if !video_id(original) {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            let pending = |state: &State| {
                state
                    .candidates
                    .iter()
                    .filter(|candidate| {
                        candidate.source_track_id == original
                            && candidate.status == CandidateStatus::Pending
                    })
                    .count()
            };
            let known = state.unavailable_tracks.contains_key(original)
                || state
                    .candidates
                    .iter()
                    .any(|candidate| candidate.source_track_id == original);
            if !known {
                return Err(Error::NotFound);
            }
            let before = pending(state);
            let title = state
                .sources
                .values()
                .find_map(|source| source.listed_titles.get(original).cloned());
            let reference = state.assets.get(original).cloned();
            match self.find_replacement(state, original, title.as_deref(), reference.as_ref(), None)
            {
                Ok(()) | Err(Error::Unavailable) => Ok(pending(state).saturating_sub(before)),
                Err(error) => Err(error),
            }
        })
    }

    /// Makes a video the owner chose the replacement for a missing track, in place of any
    /// suggestion. `video` is a YouTube link or video ID; the file follows at the next sync.
    pub fn replace_track(&self, original: &str, video: &str) -> Result<Candidate> {
        let video = video.trim();
        let id = if video_id(video) {
            video.to_owned()
        } else {
            video_id_from_text(video).ok_or(Error::Invalid)?
        };
        if !video_id(original) || id == original {
            return Err(Error::Invalid);
        }
        // Nothing asks YouTube now: the next sync reads the video, within the budget, and
        // fills in its title.
        self.change(|state| {
            known_missing(state, original)?;
            Ok(approve_replacement(
                state,
                original,
                &id,
                (String::new(), None, None),
                "Chosen by hand.",
            ))
        })
    }

    /// Uses a track already in the library, such as one imported from an old collection, as the
    /// replacement for a missing track. Nothing is downloaded.
    pub fn replace_with_library_track(&self, original: &str, track: &str) -> Result<Candidate> {
        if !video_id(original) || track == original {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            known_missing(state, original)?;
            let asset = state
                .assets
                .get(track)
                .filter(|asset| self.media.present(&asset.path))
                .ok_or(Error::NotFound)?;
            let details = shown_details(asset);
            let chosen =
                approve_replacement(state, original, track, details, "Chosen from the library.");
            // The file is already there, so the playlist plays it from now on.
            state.aliases.insert(original.to_owned(), track.to_owned());
            Ok(chosen)
        })
    }

    /// Copies the one audio file in `folder`, uploaded by the owner, into the library and uses it
    /// as the replacement for a missing track. A file whose audio the library already holds is
    /// not copied again; that track is used instead. The caller removes `folder` afterwards.
    pub fn replace_with_file(&self, original: &str, folder: &std::path::Path) -> Result<Candidate> {
        if !video_id(original) {
            return Err(Error::Invalid);
        }
        let scan = self.files.scan(folder)?;
        let [file] = scan.files.as_slice() else {
            return Err(Error::Invalid);
        };
        let fingerprint = self.files.fingerprint(&file.path).unwrap_or_default();
        self.change(|state| {
            known_missing(state, original)?;
            let metadata = import::file_metadata(file);
            let id = if let Some(existing) =
                self.same_audio(state, &[], &fingerprint, &metadata, true)
            {
                existing
            } else {
                let id = format!("local-{}", Uuid::new_v4().simple());
                self.import_file(state, file, metadata, &id, fingerprint, false)?;
                id
            };
            let asset = state.assets.get(&id).ok_or(Error::Storage)?;
            let details = shown_details(asset);
            let chosen = approve_replacement(state, original, &id, details, "Uploaded by hand.");
            state.aliases.insert(original.to_owned(), id);
            Ok(chosen)
        })
    }

    pub fn candidate_action(&self, id: u64, approve: bool) -> Result<()> {
        self.change(|state| {
            let candidate = state
                .candidates
                .iter()
                .find(|candidate| candidate.id == id)
                .ok_or(Error::NotFound)?;
            let source_id = candidate.source_track_id.clone();
            let selected_id = candidate.track_id.clone();
            if !approve
                && candidate.status == CandidateStatus::Approved
                && state.aliases.get(&source_id) == Some(&selected_id)
            {
                state.aliases.remove(&source_id);
            }
            if approve {
                for candidate in &mut state.candidates {
                    if candidate.id != id && candidate.source_track_id == source_id {
                        candidate.status = CandidateStatus::Dismissed;
                    }
                }
            }
            let candidate = state
                .candidates
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .ok_or(Error::NotFound)?;
            candidate.status = if approve {
                CandidateStatus::Approved
            } else {
                CandidateStatus::Dismissed
            };
            Ok(())
        })
    }
}

/// A track that a playlist lists but that is missing: it has suggestions or YouTube reported it
/// unavailable.
fn known_missing(state: &State, original: &str) -> Result<()> {
    let known = state
        .candidates
        .iter()
        .any(|candidate| candidate.source_track_id == original)
        || state.unavailable_tracks.contains_key(original);
    if known { Ok(()) } else { Err(Error::NotFound) }
}

/// The title, artist and length a library track shows, with the owner's edits.
fn shown_details(asset: &model::Asset) -> (String, Option<String>, Option<u32>) {
    let mut metadata = asset.metadata.clone();
    if let Some(edit) = &asset.edits {
        edit.apply_for_file(&mut metadata);
    }
    (metadata.title, metadata.artist, metadata.duration_secs)
}

/// Approves `track` as the replacement for `original` and dismisses the other suggestions. A
/// suggestion for the same track is approved; otherwise a new one with `details` (title, artist,
/// length) is recorded. An alias to another track no longer applies.
fn approve_replacement(
    state: &mut State,
    original: &str,
    track: &str,
    details: (String, Option<String>, Option<u32>),
    reason: &str,
) -> Candidate {
    let mut chosen = None;
    for candidate in &mut state.candidates {
        if candidate.source_track_id != original {
            continue;
        }
        if candidate.track_id == track {
            candidate.status = CandidateStatus::Approved;
            chosen = Some(candidate.clone());
        } else {
            candidate.status = CandidateStatus::Dismissed;
        }
    }
    if state
        .aliases
        .get(original)
        .is_some_and(|alias| alias != track)
    {
        state.aliases.remove(original);
    }
    if let Some(candidate) = chosen {
        return candidate;
    }
    let (title, artist, duration_secs) = details;
    let candidate = Candidate {
        id: state.allocate(),
        source_track_id: original.to_owned(),
        track_id: track.to_owned(),
        title: if title.is_empty() {
            track.to_owned()
        } else {
            title
        },
        artist,
        reason: reason.into(),
        status: CandidateStatus::Approved,
        duration_secs,
        original_duration_secs: None,
    };
    state.candidates.push(candidate.clone());
    candidate
}

/// An empty review group for a missing track: its title, artist and length from the library
/// with owner edits, else the title a playlist listed, and the sources that hold it.
fn review_group(state: &State, original: &str) -> Review {
    let asset = state.assets.get(original);
    let mut metadata = asset.map(|asset| asset.metadata.clone());
    if let (Some(metadata), Some(edit)) = (
        metadata.as_mut(),
        asset.and_then(|asset| asset.edits.as_ref()),
    ) {
        edit.apply(metadata);
    }
    let listed = state
        .sources
        .values()
        .find_map(|source| source.listed_titles.get(original).cloned());
    let details = sync::listed_details(state, original);
    Review {
        track_id: original.to_owned(),
        title: metadata.as_ref().map(|tags| tags.title.clone()).or(listed),
        artist: match &metadata {
            Some(tags) => tags.artist.clone(),
            None => details
                .and_then(|details| details.artist())
                .map(str::to_owned),
        },
        duration_secs: match &metadata {
            Some(tags) => tags.duration_secs,
            None => details.and_then(|details| details.duration_secs),
        },
        sources: state
            .sources
            .values()
            .filter(|source| {
                (source.kind == Kind::Track && source.provider_id == original)
                    || source
                        .effective
                        .iter()
                        .any(|entry| entry.track_id == original)
            })
            .map(|source| source.id)
            .collect(),
        candidates: Vec::new(),
        hidden: 0,
        after: state.sources.values().find_map(|source| {
            let index = source
                .effective
                .iter()
                .position(|entry| entry.track_id == original)?;
            let previous = &source.effective[index.checked_sub(1)?].track_id;
            let id = state
                .aliases
                .get(previous)
                .map_or(previous.as_str(), String::as_str);
            state
                .assets
                .get(id)
                .map(|asset| {
                    let mut metadata = asset.metadata.clone();
                    if let Some(edit) = &asset.edits {
                        edit.apply(&mut metadata);
                    }
                    metadata.title
                })
                .or_else(|| source.listed_titles.get(previous).cloned())
        }),
    }
}
