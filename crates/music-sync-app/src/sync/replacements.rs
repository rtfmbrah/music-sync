//! Replacements for videos that became unavailable.

use std::collections::BTreeSet;

use music_sync_core::{Metadata, close_fingerprint, likely_same_song, replacement_rank};

use super::listed_details;
use crate::{
    App,
    model::{Asset, Candidate, CandidateStatus, ListedDetails, Recording, State},
    ports::{Error, Result},
};

impl App {
    pub(crate) fn find_replacement(
        &self,
        state: &mut State,
        original: &str,
        title: Option<&str>,
        reference: Option<&Asset>,
        inspected: Option<Metadata>,
    ) -> Result<()> {
        let Some((metadata, query_artist)) =
            search_basis(listed_details(state, original), reference, inspected, title)
        else {
            return Err(Error::Unavailable);
        };
        // Earlier searches kept any result that was not another version. Undecided ones that
        // cannot be the same song are dropped, so the review list only holds real options.
        let before = state.candidates.len();
        state.candidates.retain(|candidate| {
            candidate.source_track_id != original
                || candidate.status != CandidateStatus::Pending
                || likely_same_song(
                    &metadata,
                    &Metadata {
                        title: candidate.title.clone(),
                        artist: candidate.artist.clone(),
                        ..Metadata::default()
                    },
                )
        });
        if state.candidates.len() != before {
            self.store.save(state)?;
        }
        // Search again only when nothing is left to decide, and never offer a result twice.
        if state.candidates.iter().any(|candidate| {
            candidate.source_track_id == original && candidate.status != CandidateStatus::Dismissed
        }) {
            return Err(Error::Unavailable);
        }
        let dismissed: BTreeSet<_> = state
            .candidates
            .iter()
            .filter(|candidate| candidate.source_track_id == original)
            .map(|candidate| candidate.track_id.clone())
            .collect();
        let query = format!(
            "{} {}",
            metadata
                .artist
                .as_deref()
                .or(query_artist.as_deref())
                .unwrap_or(""),
            metadata.title
        );
        let mut choices = self.song_choices(state, original, &metadata, &dismissed, &query)?;
        // Plain video search finds live versions and uploads the song catalogue lacks, but
        // also videos about the title's words, so it only fills up what the songs left open.
        if choices.len() < 2 {
            let videos = match self.paced(state, || self.media.search(&query)) {
                Ok(videos) => videos,
                Err(error) if error.pauses_sync() || error == Error::Storage => {
                    return Err(error);
                }
                Err(_) if !choices.is_empty() => Vec::new(),
                Err(_) => return Err(Error::Unavailable),
            };
            let known: BTreeSet<_> = choices.iter().map(|choice| choice.id.clone()).collect();
            choices.extend(videos.into_iter().filter(|candidate| {
                candidate.id != original
                    && !dismissed.contains(&candidate.id)
                    && !known.contains(&candidate.id)
                    && likely_same_song(&metadata, &candidate.metadata)
            }));
        }
        choices.sort_by_key(|candidate| {
            let (extra, duration, not_topic) = replacement_rank(&metadata, &candidate.metadata);
            (extra, !candidate.album_audio, duration, not_topic)
        });
        let mut candidates = Vec::new();
        for (index, choice) in choices.into_iter().take(4).enumerate() {
            let reason = if self.sounds_alike(state, reference, &choice, index)? {
                "Matching audio fingerprint. Review the recording and release."
            } else {
                "Candidate based on surviving metadata. Review the recording and version."
            };
            candidates.push((choice, reason));
        }
        // The owner may have chosen a replacement during the searches.
        if state.aliases.contains_key(original)
            || state.candidates.iter().any(|candidate| {
                candidate.source_track_id == original
                    && candidate.status != CandidateStatus::Dismissed
            })
        {
            return Err(Error::Unavailable);
        }
        for (choice, reason) in candidates {
            let id = state.allocate();
            state.candidates.push(Candidate {
                id,
                source_track_id: original.into(),
                track_id: choice.id,
                title: choice.metadata.title,
                artist: choice.metadata.artist,
                reason: reason.into(),
                status: CandidateStatus::Pending,
                duration_secs: choice.metadata.duration_secs,
                original_duration_secs: metadata.duration_secs,
            });
        }
        self.store.save(state)?;
        Err(Error::Unavailable)
    }

    /// Whether a choice sounds like the file it replaces. Only the first two choices are
    /// fingerprinted, since each costs a download.
    fn sounds_alike(
        &self,
        state: &mut State,
        reference: Option<&Asset>,
        choice: &Recording,
        index: usize,
    ) -> Result<bool> {
        let Some(asset) = reference.filter(|asset| !asset.fingerprint.is_empty()) else {
            return Ok(false);
        };
        let local = state
            .assets
            .get(&choice.id)
            .map(|existing| existing.fingerprint.clone());
        let fingerprint = match local {
            Some(fingerprint) => fingerprint,
            None if index < 2 => match self.paced(state, || self.media.probe_fingerprint(choice)) {
                Ok(fingerprint) => fingerprint,
                Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        Ok(close_fingerprint(&asset.fingerprint, &fingerprint))
    }

    /// Songs from the music catalogue's search. Its results name only the title, so the two
    /// closest titles are looked up to learn artist and length before the full rule applies.
    fn song_choices(
        &self,
        state: &mut State,
        original: &str,
        metadata: &Metadata,
        dismissed: &BTreeSet<String>,
        query: &str,
    ) -> Result<Vec<Recording>> {
        if !self.media.searches_songs() {
            return Ok(Vec::new());
        }
        let songs = match self.paced(state, || self.media.search_songs(query)) {
            Ok(songs) => songs,
            Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
            Err(_) => return Ok(Vec::new()),
        };
        let title_only = Metadata {
            title: metadata.title.clone(),
            ..Metadata::default()
        };
        let mut songs: Vec<_> = songs
            .into_iter()
            .filter(|song| {
                song.id != original
                    && !dismissed.contains(&song.id)
                    && likely_same_song(&title_only, &song.metadata)
            })
            .collect();
        songs.sort_by_key(|song| replacement_rank(&title_only, &song.metadata).0);
        let mut found = Vec::new();
        for song in songs.into_iter().take(2) {
            match self.paced(state, || self.media.inspect(&song.id)) {
                Ok(recording) if likely_same_song(metadata, &recording.metadata) => {
                    found.push(recording);
                }
                Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
                Ok(_) | Err(_) => {}
            }
        }
        Ok(found)
    }
}

/// What a search for a replacement knows about the song: the file's tags, the video's tags or
/// the title the playlist listed, and an artist for the query only. `None` when nothing is
/// known.
fn search_basis(
    listed: Option<&ListedDetails>,
    reference: Option<&Asset>,
    inspected: Option<Metadata>,
    title: Option<&str>,
) -> Option<(Metadata, Option<String>)> {
    match (reference, inspected, title) {
        (Some(asset), _, _) => Some((asset.metadata.clone(), None)),
        (_, Some(metadata), _) => Some((metadata, None)),
        (None, None, Some(title)) if !title.starts_with('[') => Some((
            Metadata {
                title: title.into(),
                // A re-upload channel names itself, not the artist, so only the search
                // query uses it; the length still rules out other songs.
                artist: listed
                    .filter(|details| details.artist_is_known())
                    .and_then(ListedDetails::artist)
                    .map(str::to_owned),
                duration_secs: listed.and_then(|details| details.duration_secs),
                ..Metadata::default()
            },
            listed.and_then(ListedDetails::artist).map(str::to_owned),
        )),
        _ => None,
    }
}
