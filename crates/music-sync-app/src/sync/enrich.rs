//! Release details, lyrics and covers added after the files are in place.

use std::{collections::BTreeMap, time::Instant};

use music_sync_core::{Metadata, is_single, video_id};

use super::track_note;
use crate::{
    App,
    model::{Artwork, Asset, Job, Recording, ReleaseInfo, State},
    ports::{Error, Result},
};

/// Tracks given a cover per sync run; the rest follow in later runs.
const ARTWORK_PER_RUN: usize = 100;

impl App {
    /// Completes tracks from a music catalogue. A song first released as a single often sits
    /// on a later EP or album too, and a plain video carries no album at all: such a track
    /// moves to its release, so the library groups it with the release's other songs. Every
    /// track also gets the release's genre. An album or genre the owner set stays.
    pub(super) fn complete_releases(&self, state: &mut State, job: &mut Job) -> Result<()> {
        if !self.media.knows_releases() {
            return Ok(());
        }
        for asset in state
            .assets
            .values_mut()
            .filter(|asset| asset.release_rule < Asset::RELEASE_RULE)
        {
            if !needs_album(asset) && !needs_genre(asset) {
                asset.release_rule = Asset::RELEASE_RULE;
            }
        }
        let due: Vec<_> = state
            .assets
            .values()
            .filter(|asset| {
                asset.release_rule < Asset::RELEASE_RULE && self.media.present(&asset.path)
            })
            .take(ARTWORK_PER_RUN)
            .map(|asset| asset.id.clone())
            .collect();
        if due.is_empty() {
            return self.store.save(state);
        }
        job.phase = "releases".into();
        job.message = format!(
            "Looking up albums for {}",
            crate::count(due.len(), "track", "tracks")
        );
        job.begin_step("releases", None);
        self.progress(state, job)?;
        let now = crate::epoch();
        let (mut moved, mut genres, mut interrupted) = (0, 0, false);
        let mut shown = Instant::now();
        for id in due {
            let Some(asset) = state.assets.get(&id) else {
                continue;
            };
            let known = asset.metadata.clone();
            let found = match self.unlocked(state, || self.media.release(&known))? {
                Ok(found) => found,
                // The catalogue is busy or out of reach: the rest waits for a later sync.
                Err(Error::Temporary) => {
                    interrupted = true;
                    break;
                }
                // A failed lookup is tried again by a later sync.
                Err(_) => continue,
            };
            let Some(asset) = state.assets.get_mut(&id) else {
                continue;
            };
            let Some((album, genre)) = self.apply_release(asset, found, now) else {
                job.note_track(track_note(
                    state,
                    None,
                    &id,
                    "problem",
                    "The tags could not be written",
                ));
                continue;
            };
            moved += usize::from(album);
            genres += usize::from(genre);
            asset.release_rule = Asset::RELEASE_RULE;
            let release = |value: &Option<String>| value.as_deref().unwrap_or("").to_owned();
            let detail = match (album, genre) {
                (true, true) => Some(format!(
                    "Moved to {}, genre {}",
                    release(&asset.metadata.album),
                    release(&asset.metadata.genre)
                )),
                (true, false) => Some(format!("Moved to {}", release(&asset.metadata.album))),
                (false, true) => Some(format!("Genre {}", release(&asset.metadata.genre))),
                (false, false) => None,
            };
            if let Some(detail) = detail {
                job.note_track(track_note(state, None, &id, "done", &detail));
                self.progress_now_and_then(state, job, &mut shown)?;
            }
        }
        let summary = format!(
            "{} moved to their album, {} added",
            crate::count(moved, "track", "tracks"),
            crate::count(genres, "genre", "genres")
        );
        job.message = format!("Albums: {summary}");
        if interrupted {
            job.end_step("waiting", &format!("{summary}. Deezer asked to wait."));
        } else {
            job.end_step("done", &summary);
        }
        self.progress(state, job)?;
        self.store.save(state)
    }

    /// Moves a track to the release a catalogue found and gives it the release's genre.
    /// Returns whether its album and its genre changed, or `None` when the file could not be
    /// retagged.
    fn apply_release(
        &self,
        asset: &mut Asset,
        found: ReleaseInfo,
        now: u64,
    ) -> Option<(bool, bool)> {
        let mut metadata = asset.metadata.clone();
        let album = found
            .album
            .filter(|album| needs_album(asset) && metadata.album.as_ref() != Some(album));
        if let Some(album) = &album {
            metadata.album = Some(album.clone());
        }
        if needs_genre(asset) {
            metadata.genre = found.genre;
        }
        if metadata == asset.metadata {
            return Some((false, false));
        }
        let mut tags = metadata.clone();
        if let Some(edit) = &asset.edits {
            edit.apply_for_file(&mut tags);
        }
        self.media.retag(&asset.path, &asset.id, &tags).ok()?;
        let genre = metadata.genre != asset.metadata.genre;
        asset.metadata = metadata;
        // A cover this service chose follows the release. One not looked up yet is chosen by
        // `add_artwork`, which keeps a cover the file brought along.
        if album.is_some()
            && matches!(
                asset.artwork,
                Some(Artwork::Youtube | Artwork::Deezer | Artwork::Thumbnail)
            )
        {
            let recording = Recording {
                id: asset.id.clone(),
                album_audio: false,
                metadata: tags,
            };
            if let Ok(origin) = self.media.embed_artwork(&asset.path, &recording, true)
                && origin != Artwork::Thumbnail
            {
                asset.artwork = Some(origin);
                asset.artwork_checked = Some(now);
            }
        }
        Some((album.is_some(), genre))
    }

    /// Adds lyrics to tracks without any. A run handles a bounded number; a track the
    /// service had nothing for is asked again after [`Asset::LYRICS_RECHECK`].
    pub(super) fn add_lyrics(&self, state: &mut State, job: &mut Job) -> Result<()> {
        if !self.media.finds_lyrics() {
            return Ok(());
        }
        let now = crate::epoch();
        let due = self.lyrics_due(state, now);
        if due.is_empty() {
            return Ok(());
        }
        job.phase = "lyrics".into();
        job.message = format!(
            "Looking up lyrics for {}",
            crate::count(due.len(), "track", "tracks")
        );
        job.begin_step("lyrics", None);
        self.progress(state, job)?;
        let (mut found, mut interrupted, mut youtube) = (0, false, true);
        let checked = due.len();
        let mut shown = Instant::now();
        let tags_of = |asset: &Asset| {
            let mut tags = asset.metadata.clone();
            if let Some(edit) = &asset.edits {
                edit.apply_for_file(&mut tags);
            }
            tags
        };
        for id in due {
            let Some(asset) = state.assets.get(&id) else {
                continue;
            };
            let asked = tags_of(asset);
            let lyrics = self.lookup_lyrics(state, &id, &asked, &mut youtube)?;
            let Some(asset) = state.assets.get_mut(&id) else {
                continue;
            };
            let lyrics = match lyrics {
                Ok(lyrics) => lyrics,
                // The service is busy or out of reach: the rest waits for a later sync.
                Err(Error::Temporary) => {
                    interrupted = true;
                    break;
                }
                Err(_) => {
                    asset.retry_lyrics(now);
                    job.note_track(track_note(
                        state,
                        None,
                        &id,
                        "waiting",
                        "Lookup failed, tried again later",
                    ));
                    continue;
                }
            };
            // Lyrics the owner wrote during the lookup stay.
            let mut tags = tags_of(asset);
            if tags.lyrics.is_some() {
                asset.lyrics_checked = Some(now);
                continue;
            }
            let (outcome, detail) = if let Some((lyrics, from_video)) = lyrics {
                tags.lyrics = Some(lyrics.clone());
                if self.media.retag(&asset.path, &id, &tags).is_ok() {
                    asset.metadata.lyrics = Some(lyrics);
                    asset.lyrics_checked = Some(now);
                    found += 1;
                    let detail = if from_video {
                        "Lyrics added from YouTube Music"
                    } else {
                        "Lyrics added"
                    };
                    ("done", detail)
                } else {
                    asset.retry_lyrics(now);
                    ("problem", "The lyrics could not be written")
                }
            } else {
                asset.lyrics_checked = Some(now);
                ("none", "No lyrics found")
            };
            job.note_track(track_note(state, None, &id, outcome, detail));
            self.progress_now_and_then(state, job, &mut shown)?;
        }
        let waiting = if interrupted {
            ". LRCLIB asked to wait."
        } else {
            ""
        };
        job.message = format!(
            "Lyrics: found for {}{waiting}",
            crate::count(found, "track", "tracks")
        );
        let summary = format!(
            "Found for {found} of {}",
            crate::count(checked, "track", "tracks")
        );
        if interrupted {
            job.end_step("waiting", &format!("{summary}. LRCLIB asked to wait."));
        } else {
            job.end_step("done", &summary);
        }
        self.progress(state, job)?;
        self.store.save(state)
    }

    /// Asks the lyrics service, then YouTube Music for a video the service had nothing for.
    /// The found lyrics come with whether YouTube Music had them. When YouTube Music is busy,
    /// the track is tried again later and the rest of the run asks the service alone.
    fn lookup_lyrics(
        &self,
        state: &mut State,
        id: &str,
        asked: &Metadata,
        youtube: &mut bool,
    ) -> Result<Result<Option<(String, bool)>>> {
        let found = self.unlocked(state, || self.media.lyrics(asked))?;
        if !matches!(found, Ok(None)) || !video_id(id) {
            return Ok(found.map(|lyrics| lyrics.map(|text| (text, false))));
        }
        // Not "none found": YouTube Music was not asked, so the track comes back sooner.
        if !*youtube {
            return Ok(Err(Error::Throttled));
        }
        Ok(
            match self.unlocked(state, || self.media.video_lyrics(id))? {
                Ok(lyrics) => Ok(lyrics.map(|text| (text, true))),
                Err(Error::Throttled | Error::Temporary | Error::Timeout) => {
                    *youtube = false;
                    Err(Error::Throttled)
                }
                Err(_) => Ok(None),
            },
        )
    }

    /// The tracks a run asks lyrics for: those without any, not asked recently.
    fn lyrics_due(&self, state: &State, now: u64) -> Vec<String> {
        state
            .assets
            .values()
            .filter(|asset| {
                asset.metadata.lyrics.is_none()
                    && asset
                        .edits
                        .as_ref()
                        .is_none_or(|edit| edit.lyrics.is_none())
                    && asset
                        .lyrics_checked
                        .is_none_or(|checked| now.saturating_sub(checked) >= Asset::LYRICS_RECHECK)
                    && self.media.present(&asset.path)
            })
            .take(ARTWORK_PER_RUN)
            .map(|asset| asset.id.clone())
            .collect()
    }

    /// Gives library tracks whose cover was never looked up one. A run handles a bounded
    /// number, so a large library is covered over several syncs without delaying new songs.
    pub(super) fn add_artwork(&self, state: &mut State, job: &mut Job) -> Result<()> {
        let now = crate::epoch();
        // Tracks never looked at come first, then thumbnails due for another lookup.
        let mut due: Vec<_> = state
            .assets
            .values()
            .filter(|asset| match asset.artwork {
                None => true,
                Some(Artwork::Thumbnail) => asset
                    .artwork_checked
                    .is_none_or(|checked| now.saturating_sub(checked) >= Artwork::RECHECK),
                Some(_) => false,
            })
            .filter(|asset| self.media.present(&asset.path))
            .map(|asset| (asset.artwork.is_some(), asset.id.clone()))
            .collect();
        due.sort();
        let due: Vec<_> = due
            .into_iter()
            .take(ARTWORK_PER_RUN)
            .map(|(_, id)| id)
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        job.phase = "artwork".into();
        job.message = format!(
            "Adding covers to {}",
            crate::count(due.len(), "track", "tracks")
        );
        job.begin_step("artwork", None);
        self.progress(state, job)?;
        let mut found = BTreeMap::<&str, usize>::new();
        let mut shown = Instant::now();
        for id in due {
            self.let_changes_in(state)?;
            let Some(asset) = state.assets.get_mut(&id) else {
                continue;
            };
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits {
                edit.apply(&mut metadata);
            }
            let recording = Recording {
                id: id.clone(),
                album_audio: false,
                metadata,
            };
            let upgrade = asset.artwork == Some(Artwork::Thumbnail);
            let origin = self
                .media
                .embed_artwork(&asset.path, &recording, upgrade)
                .ok();
            if origin.is_some() {
                asset.artwork = origin;
                asset.artwork_checked = Some(now);
            }
            *found
                .entry(match origin {
                    Some(Artwork::Existing) => "kept",
                    Some(Artwork::Youtube) => "YouTube Music",
                    Some(Artwork::Deezer) => "Deezer",
                    Some(Artwork::Thumbnail) => "thumbnail",
                    Some(Artwork::Missing) => "none found",
                    Some(Artwork::Own) => "chosen by you",
                    None => "retry later",
                })
                .or_default() += 1;
            let (outcome, detail) = match origin {
                Some(Artwork::Existing) => ("done", "Kept the file's cover"),
                Some(Artwork::Youtube) => ("done", "Cover from YouTube Music"),
                Some(Artwork::Deezer) => ("done", "Cover from Deezer"),
                Some(Artwork::Thumbnail) => ("done", "Video thumbnail as cover"),
                Some(Artwork::Own) => ("done", "Kept your cover"),
                Some(Artwork::Missing) => ("none", "No cover found"),
                None => ("waiting", "Lookup failed, tried again later"),
            };
            job.note_track(track_note(state, None, &id, outcome, detail));
            self.progress_now_and_then(state, job, &mut shown)?;
        }
        let summary = found
            .iter()
            .map(|(origin, count)| format!("{count} {origin}"))
            .collect::<Vec<_>>()
            .join(", ");
        job.message = format!("Covers: {summary}");
        job.end_step("done", &summary);
        self.progress(state, job)?;
        self.store.save(state)
    }
}

/// A single or a track without an album may move to its release, unless the owner set one.
fn needs_album(asset: &Asset) -> bool {
    asset.edits.as_ref().is_none_or(|edit| edit.album.is_none())
        && (asset
            .metadata
            .album
            .as_deref()
            .is_none_or(|album| album.trim().is_empty())
            || is_single(&asset.metadata))
}

fn needs_genre(asset: &Asset) -> bool {
    asset.edits.as_ref().is_none_or(|edit| edit.genre.is_none())
        && asset
            .metadata
            .genre
            .as_deref()
            .is_none_or(|genre| genre.trim().is_empty())
}
