use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use music_sync_core::{
    Kind, Metadata, close_fingerprint, is_single, likely_same_song, plausible_replacement,
    playlist::{self, Entry},
    replacement_rank, variant_tokens, verified_album, video_id,
};

use crate::{
    App,
    locks::adopt_owner_changes,
    model::{
        Artwork, Asset, Candidate, CandidateStatus, Continuation, Job, JobKind, ListedDetails,
        Published, Recording, Snapshot, Source, State, UnavailableTrack,
    },
    occurrence,
    ports::{Error, PlaylistTarget, Result},
    stamp,
};

/// Tracks given a cover per sync run; the rest follow in later runs.
const ARTWORK_PER_RUN: usize = 100;

impl App {
    pub(crate) fn run_sync(
        &self,
        mut source_id: Option<u64>,
        scheduled: bool,
        started: impl FnOnce(u64),
    ) -> Result<Option<Job>> {
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        self.follow_library(&state)?;
        let mut resuming = false;
        if scheduled {
            if self.continuation_due(&state) {
                resuming = true;
                let now = crate::epoch();
                source_id = state
                    .continuations
                    .iter()
                    .find(|pending| pending.retry_at <= now)
                    .expect("a continuation is due")
                    .source_id;
                if source_id.is_some_and(|id| !state.sources.contains_key(&id)) {
                    state
                        .continuations
                        .retain(|pending| pending.source_id != source_id);
                    self.store.save(&state)?;
                    return Ok(None);
                }
            } else if state.continuations.is_empty() && crate::schedule_due(state.schedule.as_ref())
            {
                let schedule = state.schedule.as_mut().expect("due schedule exists");
                schedule.next_run_at = Some(
                    (chrono::Utc::now()
                        + chrono::Duration::seconds(schedule.interval_seconds as i64))
                    .to_rfc3339(),
                );
            } else {
                return Ok(None);
            }
        }
        let mut ids: Vec<u64> = match source_id {
            Some(id) if state.sources.contains_key(&id) => vec![id],
            Some(_) => return Err(Error::NotFound),
            None => state.sources.keys().copied().collect(),
        };
        if source_id.is_none() {
            if resuming {
                ids.retain(|id| !state.round_done.contains(id));
            } else {
                state.round_done.clear();
            }
            if let Some(next) = state.next_sync_source {
                let offset = ids.iter().position(|id| *id >= next).unwrap_or(0);
                ids.rotate_left(offset);
            }
        }
        // Keep the claim until the job finishes, so an interrupted run can be
        // recovered even if the process stops immediately after a pacing save.
        if !state
            .continuations
            .iter()
            .any(|pending| pending.source_id == source_id)
        {
            state.continuations.push(Continuation {
                source_id,
                retry_at: 0,
            });
        }
        let mut job = self.begin_job(
            &mut state,
            JobKind::Sync,
            source_id,
            "discovery",
            "Starting sync",
            ids.len(),
        )?;
        started(job.id);
        let mut failures = Vec::new();
        let job_requests_before = self.paced_calls.load(std::sync::atomic::Ordering::Relaxed);
        for id in ids {
            // The owner may remove a source while an earlier one syncs.
            let Some(mut source) = state.sources.get(&id).cloned() else {
                continue;
            };
            job.phase = "discovery".into();
            job.message = format!("Checking {}", source.display_name());
            job.begin_step("source", Some(id));
            self.progress(&mut state, &job)?;
            let requests_before = self.paced_calls.load(std::sync::atomic::Ordering::Relaxed);
            let tracks_before = state.assets.len();
            let outcome = self.sync_source(&mut state, &mut source, &mut job);
            if adopt_owner_changes(&state, &mut source) {
                state.sources.insert(id, source);
            }
            // Tracks downloaded so far reach the playlist file even when the source stopped early.
            let _ = self.write_playlist_files(&mut state);
            let added = state.assets.len().saturating_sub(tracks_before);
            let new_tracks = match added {
                0 => None,
                1 => Some("1 new track".to_owned()),
                count => Some(format!("{count} new tracks")),
            };
            match outcome {
                // The source itself was read; only some of its tracks are still missing.
                Err(Error::Unavailable) => {
                    failures.push((id, Error::Unavailable));
                    job.message = format!(
                        "{} synced; some tracks are unavailable",
                        name_of(&state, id)
                    );
                    let summary = match &new_tracks {
                        Some(new) => format!("{new}; some tracks are unavailable"),
                        None => "Some tracks are unavailable".into(),
                    };
                    job.end_step("done", &summary);
                }
                Err(error) => {
                    failures.push((id, error));
                    job.message = format!("{}: {error}", name_of(&state, id));
                    let outcome = if error.pauses_sync() {
                        "waiting"
                    } else {
                        "problem"
                    };
                    job.end_step(outcome, &error.to_string());
                }
                Ok(()) => {
                    job.message = format!("{} synced", name_of(&state, id));
                    job.end_step("done", new_tracks.as_deref().unwrap_or("Up to date"));
                }
            }
            if !outcome.is_err_and(Error::pauses_sync) {
                if source_id.is_none() {
                    state.round_done.insert(id);
                }
                job.current += 1;
                state.resume_occurrences.remove(&id);
                state.unavailable_during_resume.remove(&id);
                self.progress(&mut state, &job)?;
            }
            if outcome.is_err_and(|error| {
                error.pauses_sync() || matches!(error, Error::CookieFile | Error::Storage)
            }) {
                let requests_after = self.paced_calls.load(std::sync::atomic::Ordering::Relaxed);
                if source_id.is_none()
                    && outcome.is_err_and(Error::pauses_sync)
                    && requests_after > job_requests_before
                {
                    state.next_sync_source = if requests_after == requests_before {
                        Some(id)
                    } else {
                        state
                            .sources
                            .keys()
                            .copied()
                            .find(|next| *next > id)
                            .or_else(|| state.sources.keys().next().copied())
                    };
                    self.store.save(&state)?;
                }
                break;
            }
        }
        if failures
            .last()
            .is_none_or(|(_, error)| !error.pauses_sync())
        {
            self.complete_releases(&mut state, &mut job)?;
            self.add_artwork(&mut state, &mut job)?;
            self.add_lyrics(&mut state, &mut job)?;
        }
        job.phase = "finished".into();
        job.completed_at = Some(stamp());
        let pause = failures.last().filter(|(_, error)| error.pauses_sync());
        state
            .continuations
            .retain(|pending| pending.source_id != source_id);
        if pause.is_none() && source_id.is_none() {
            state.round_done.clear();
        }
        if let Some((id, error)) = pause {
            let retry_at = match error {
                Error::BudgetExhausted(time)
                | Error::ProviderBackoff(time)
                | Error::ProviderThrottled(time)
                | Error::ProviderVerification(time) => *time,
                _ => state.cooldown_until,
            };
            let eligible_at = retry_at.max(self.continuation_eligible_at(&state, crate::epoch()));
            job.status = "cooldown".into();
            let reason = match error {
                Error::BudgetExhausted(_) => "the hourly YouTube budget is used up",
                Error::ProviderThrottled(_) | Error::Throttled => "YouTube is limiting requests",
                Error::ProviderVerification(_) | Error::Verification => {
                    "YouTube asked for bot verification"
                }
                _ => "YouTube asked to wait",
            };
            job.message = format!(
                "{}: {reason}. Continues at {}.",
                name_of(&state, *id),
                crate::clock(eligible_at)
            );
            if failures.len() > 1 {
                job.message.push_str(&format!(
                    " {} need attention.",
                    crate::count(failures.len() - 1, "other source", "other sources")
                ));
            }
            state.continuations.push(Continuation {
                source_id,
                retry_at,
            });
        } else if !failures.is_empty()
            && failures
                .iter()
                .all(|(_, error)| matches!(error, Error::Unavailable))
        {
            // Deleted or private videos stay unavailable; the rest of the run succeeded.
            job.status = "unavailable".into();
            job.message = format!(
                "Sync complete; unavailable tracks in {}",
                crate::count(failures.len(), "source", "sources")
            );
        } else if !failures.is_empty() {
            // Unavailable tracks alone are no problem: the message names the sources that are.
            let problems: Vec<_> = failures
                .iter()
                .filter(|(_, error)| !matches!(error, Error::Unavailable))
                .collect();
            let (id, error) = problems.last().copied().unwrap_or(&failures[0]);
            job.status = "partial".into();
            job.message = format!("{}: {error}", name_of(&state, *id));
            if problems.len() > 1 {
                job.message = format!("{} sources need attention. {}", problems.len(), job.message);
            }
        } else {
            job.status = "complete".into();
            job.message = "Sync complete".into();
        }
        self.progress(&mut state, &job)?;
        Ok(Some(job))
    }

    fn sync_source(&self, state: &mut State, source: &mut Source, job: &mut Job) -> Result<()> {
        if source.kind == Kind::Track {
            job.phase = "acquire".into();
            self.progress(state, job)?;
            self.ensure_asset(state, &source.provider_id, source.name.as_deref())?;
            return Ok(());
        }

        // A local playlist has no upstream provider; its imported baseline is fixed.
        if source.kind != Kind::Local {
            let snapshot = self.paced(state, || self.media.playlist(&source.provider_id))?;
            if !still_listed(state, source) {
                return Ok(());
            }
            let upstream = reconcile_snapshot(source, &snapshot)?;
            source.upstream_title = Some(snapshot.title);
            source.suspect_snapshot = None;
            source.accept_suspect = false;
            source.has_snapshot = true;
            if source.upstream != upstream {
                source.revision += 1;
            }
            source.upstream = upstream;
            for listed in snapshot.tracks {
                let Some(id) = listed.video_id else {
                    continue;
                };
                let details = ListedDetails {
                    channel: listed.channel,
                    duration_secs: listed.duration_secs,
                };
                if details != ListedDetails::default()
                    && source.listed_details.get(&id) != Some(&details)
                {
                    // A missing track searched by its title alone is searched again with
                    // the artist and length at its next check.
                    if let Some(track) = state.unavailable_tracks.get_mut(&id) {
                        track.next_check = 0;
                    }
                    source.listed_details.insert(id.clone(), details);
                }
                if let Some(title) = listed.title {
                    source.listed_titles.insert(id, title);
                }
            }
            if let Some(cover) = snapshot.cover
                && source.cover_origin.as_ref() != Some(&cover)
                && self.media.cache_cover(source.id, &cover).is_ok()
            {
                source.cover_origin = Some(cover);
                source.cover_ready = true;
            }
        }
        source.effective = playlist::merge(&source.upstream, &source.overlay);
        if let Some(target) = self.target.as_deref() {
            self.read_remote(state, source, target)?;
        }
        state.sources.insert(source.id, source.clone());
        self.store.save(state)?;

        job.phase = "acquire".into();
        let mut visited = BTreeSet::new();
        let mut unresolved = false;
        let start = state
            .resume_occurrences
            .get(&source.id)
            .and_then(|id| source.effective.iter().position(|entry| &entry.id == id))
            .unwrap_or(0);
        for index in (start..source.effective.len()).chain(0..start) {
            let entry = &source.effective[index];
            if !video_id(&entry.track_id) || !visited.insert(&entry.track_id) {
                continue;
            }
            if asset_for(state, &entry.track_id).is_none()
                && state
                    .unavailable_during_resume
                    .get(&source.id)
                    .is_some_and(|tracks| tracks.contains(&entry.track_id))
                && !state.aliases.contains_key(&entry.track_id)
            {
                unresolved = true;
                continue;
            }
            if asset_for(state, &entry.track_id).is_none()
                && !state.aliases.contains_key(&entry.track_id)
                && !state.candidates.iter().any(|candidate| {
                    candidate.source_track_id == entry.track_id
                        && candidate.status == CandidateStatus::Approved
                })
                && state
                    .unavailable_tracks
                    .get(&entry.track_id)
                    .is_some_and(|track| track.next_check > crate::epoch())
            {
                unresolved = true;
                continue;
            }
            if asset_for(state, &entry.track_id).is_none() {
                job.message = format!(
                    "{}: track {} of {}",
                    source.display_name(),
                    index + 1,
                    source.effective.len()
                );
                self.progress(state, job)?;
            }
            match self.ensure_asset(
                state,
                &entry.track_id,
                source
                    .listed_titles
                    .get(&entry.track_id)
                    .map(String::as_str),
            ) {
                Ok(()) => {
                    state.unavailable_tracks.remove(&entry.track_id);
                }
                Err(Error::Unavailable) => {
                    unresolved = true;
                    let track = state
                        .unavailable_tracks
                        .entry(entry.track_id.clone())
                        .or_default();
                    track.checks += 1;
                    track.next_check = crate::epoch() + UnavailableTrack::delay(track.checks);
                    state
                        .unavailable_during_resume
                        .entry(source.id)
                        .or_default()
                        .insert(entry.track_id.clone());
                    job.message = format!(
                        "{}: track {} of {} is unavailable",
                        source.display_name(),
                        index + 1,
                        source.effective.len()
                    );
                    self.progress(state, job)?;
                }
                Err(error) => {
                    if error.pauses_sync() {
                        state.resume_occurrences.insert(source.id, entry.id.clone());
                        self.store.save(state)?;
                    }
                    return Err(error);
                }
            }
        }
        state.resume_occurrences.remove(&source.id);
        self.store.save(state)?;
        // Publish the order the owner may have edited during the downloads.
        if !still_listed(state, source) {
            return Ok(());
        }
        if let Some(target) = self.target.as_deref() {
            job.phase = "publish".into();
            job.message = format!("Publishing {}", source.display_name());
            self.progress(state, job)?;
            self.publish(state, source, target)?;
        }
        if unresolved {
            Err(Error::Unavailable)
        } else {
            Ok(())
        }
    }

    fn ensure_asset(&self, state: &mut State, original: &str, title: Option<&str>) -> Result<()> {
        let approved = state
            .candidates
            .iter()
            .find(|candidate| {
                candidate.source_track_id == original
                    && candidate.status == CandidateStatus::Approved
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
        if state
            .assets
            .get(&selected)
            .is_some_and(|asset| asset.refresh_pending && self.media.present(&asset.path))
        {
            self.refresh_metadata(state, &selected)?;
        }
        if let Some(asset) = state.assets.get_mut(&selected)
            && self.media.present(&asset.path)
        {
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
            return Ok(());
        }
        let mut recording = match self.paced(state, || self.media.inspect(&selected)) {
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
        if recording.id == original
            && !recording.album_audio
            && recording.metadata.album.is_none()
            && variant_tokens(&recording.metadata).is_empty()
            && let Some(artist) = recording.metadata.artist.as_deref()
        {
            let query = format!("{artist} {} album audio", recording.metadata.title);
            let results = self.paced(state, || self.media.search(&query));
            match results {
                Ok(candidates) => {
                    for item in candidates
                        .into_iter()
                        .filter(|item| item.id != original)
                        .take(3)
                    {
                        if !plausible_replacement(&recording.metadata, &item.metadata) {
                            continue;
                        }
                        match self.paced(state, || self.media.inspect(&item.id)) {
                            Ok(candidate)
                                if candidate.album_audio
                                    && verified_album(&recording.metadata, &candidate.metadata) =>
                            {
                                recording = candidate;
                                break;
                            }
                            Err(error) if error.pauses_sync() || error == Error::Storage => {
                                return Err(error);
                            }
                            _ => {}
                        }
                    }
                }
                Err(error) if error.pauses_sync() || error == Error::Storage => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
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

    /// Replaces the tags of a file with provider metadata, keeping its own lyrics when the
    /// provider has none. Owner edits still apply when the file is retagged. A new album
    /// brings a new cover if this service chose the old one, and a new single check.
    fn refresh_metadata(&self, state: &mut State, id: &str) -> Result<()> {
        let recording = match self.paced(state, || self.media.inspect(id)) {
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
                metadata.lyrics = asset.metadata.lyrics.clone();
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
            let (path, fingerprint) = self.paced(state, || self.media.acquire(&to_write))?;
            // The owner may have edited the tags during the download.
            let edits = state.assets.get(&id).and_then(|asset| asset.edits.clone());
            let retag_pending = edits.is_some() && edits != to_write_edits;
            // A playlist may add another upload of a song the library already holds. Its ID
            // proves nothing, so the new file is compared by audio, length and version, and a
            // match keeps the library's file: both IDs become aliases of it.
            if let Some(existing) = self
                .same_audio(state, &[], &fingerprint, &recording.metadata, true)
                .filter(|existing| existing != &id)
            {
                // A file left behind only costs space; the sync goes on either way.
                let _ = self.files.remove_from(&self.files.root(), &path);
                if id != original {
                    state.aliases.insert(id.clone(), existing.clone());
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
                },
            );
        }
        if id != original {
            state.aliases.insert(original.to_owned(), id);
        } else {
            state.aliases.remove(original);
        }
        self.store.save(state)
    }

    /// Completes tracks from a music catalogue. A song first released as a single often sits
    /// on a later EP or album too, and a plain video carries no album at all: such a track
    /// moves to its release, so the library groups it with the release's other songs. Every
    /// track also gets the release's genre. An album or genre the owner set stays.
    fn complete_releases(&self, state: &mut State, job: &mut Job) -> Result<()> {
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
            if metadata != asset.metadata {
                let mut tags = metadata.clone();
                if let Some(edit) = &asset.edits {
                    edit.apply_for_file(&mut tags);
                }
                if self.media.retag(&asset.path, &id, &tags).is_err() {
                    continue;
                }
                genres += usize::from(metadata.genre != asset.metadata.genre);
                asset.metadata = metadata;
                // A cover this service chose follows the release. One not looked up yet is
                // chosen by `add_artwork`, which keeps a cover the file brought along.
                if album.is_some() {
                    moved += 1;
                    if matches!(
                        asset.artwork,
                        Some(Artwork::Youtube | Artwork::Deezer | Artwork::Thumbnail)
                    ) {
                        let recording = Recording {
                            id: id.clone(),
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
                }
            }
            asset.release_rule = Asset::RELEASE_RULE;
        }
        let summary = format!(
            "{} moved to their album, {} added",
            crate::count(moved, "track", "tracks"),
            crate::count(genres, "genre", "genres")
        );
        job.message = format!("Albums: {summary}");
        if interrupted {
            job.end_step("waiting", &format!("{summary}; Deezer asked to wait"));
        } else {
            job.end_step("done", &summary);
        }
        self.progress(state, job)?;
        self.store.save(state)
    }

    /// Adds lyrics to tracks without any. A run handles a bounded number; a track the
    /// service had nothing for is asked again after [`Asset::LYRICS_RECHECK`].
    fn add_lyrics(&self, state: &mut State, job: &mut Job) -> Result<()> {
        if !self.media.finds_lyrics() {
            return Ok(());
        }
        let now = crate::epoch();
        let due: Vec<_> = state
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
            .collect();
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
        let (mut found, mut interrupted) = (0, false);
        let checked = due.len();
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
            let lyrics = self.unlocked(state, || self.media.lyrics(&asked))?;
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
                    continue;
                }
            };
            // Lyrics the owner wrote during the lookup stay.
            let mut tags = tags_of(asset);
            if tags.lyrics.is_some() {
                asset.lyrics_checked = Some(now);
                continue;
            }
            if let Some(lyrics) = lyrics {
                tags.lyrics = Some(lyrics.clone());
                if self.media.retag(&asset.path, &id, &tags).is_err() {
                    asset.retry_lyrics(now);
                    continue;
                }
                asset.metadata.lyrics = Some(lyrics);
                found += 1;
            }
            asset.lyrics_checked = Some(now);
        }
        job.message = if interrupted {
            format!(
                "Lyrics: found for {}; LRCLIB asked to wait",
                crate::count(found, "track", "tracks")
            )
        } else {
            format!(
                "Lyrics: found for {}",
                crate::count(found, "track", "tracks")
            )
        };
        let summary = format!(
            "Found for {found} of {}",
            crate::count(checked, "track", "tracks")
        );
        if interrupted {
            job.end_step("waiting", &format!("{summary}; LRCLIB asked to wait"));
        } else {
            job.end_step("done", &summary);
        }
        self.progress(state, job)?;
        self.store.save(state)
    }

    /// Gives library tracks whose cover was never looked up one. A run handles a bounded
    /// number, so a large library is covered over several syncs without delaying new songs.
    fn add_artwork(&self, state: &mut State, job: &mut Job) -> Result<()> {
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
                    None => "retry later",
                })
                .or_default() += 1;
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

    pub(crate) fn find_replacement(
        &self,
        state: &mut State,
        original: &str,
        title: Option<&str>,
        reference: Option<&Asset>,
        inspected: Option<Metadata>,
    ) -> Result<()> {
        let listed = listed_details(state, original);
        let (metadata, query_artist) = match (reference, inspected, title) {
            (Some(asset), _, _) => (asset.metadata.clone(), None),
            (_, Some(metadata), _) => (metadata, None),
            (None, None, Some(title)) if !title.starts_with('[') => (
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
            ),
            _ => {
                return Err(Error::Unavailable);
            }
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
            let mut matching = false;
            if let Some(asset) = reference.filter(|asset| !asset.fingerprint.is_empty()) {
                let local = state
                    .assets
                    .get(&choice.id)
                    .map(|existing| existing.fingerprint.clone());
                let candidate_fingerprint = match local {
                    Some(fingerprint) => fingerprint,
                    None if index < 2 => {
                        match self.paced(state, || self.media.probe_fingerprint(&choice)) {
                            Ok(fingerprint) => fingerprint,
                            Err(error) if error.pauses_sync() || error == Error::Storage => {
                                return Err(error);
                            }
                            Err(_) => Vec::new(),
                        }
                    }
                    None => Vec::new(),
                };
                matching = close_fingerprint(&asset.fingerprint, &candidate_fingerprint);
            }
            let reason = if matching {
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
                Ok(_) => {}
                Err(error) if error.pauses_sync() || error == Error::Storage => return Err(error),
                Err(_) => {}
            }
        }
        Ok(found)
    }

    pub(crate) fn read_remote(
        &self,
        state: &mut State,
        source: &mut Source,
        target: &dyn PlaylistTarget,
    ) -> Result<()> {
        let Some(remote_id) = source.navidrome_id.as_deref() else {
            return Ok(());
        };
        let remote = target.get(remote_id)?;
        let song_ids = remote
            .songs
            .iter()
            .map(|song| song.id.as_str())
            .collect::<Vec<_>>();
        if let Some(pending) = source.pending.take() {
            if same_songs(&pending, &song_ids) {
                source.published = pending;
            } else if !same_songs(&source.published, &song_ids) {
                source.pending = Some(pending);
                source.remote_conflict = true;
                return Err(Error::NavidromeConflict);
            }
        }
        source.remote_conflict = false;
        if !same_songs(&source.published, &song_ids) {
            let before = source
                .published
                .iter()
                .map(|p| Entry {
                    id: p.entry.id.clone(),
                    track_id: p.song_id.clone(),
                })
                .collect::<Vec<_>>();
            let tracks = song_ids
                .iter()
                .map(|id| (*id).to_owned())
                .collect::<Vec<_>>();
            let aligned = playlist::align(&before, &tracks, || occurrence("local"));
            let existing = source
                .published
                .iter()
                .map(|p| (p.entry.id.as_str(), &p.entry))
                .collect::<HashMap<_, _>>();
            let edited = aligned
                .into_iter()
                .map(|entry| {
                    existing
                        .get(entry.id.as_str())
                        .map(|e| (*e).clone())
                        .unwrap_or_else(|| Entry {
                            id: entry.id,
                            track_id: format!("nav:{}", entry.track_id),
                        })
                })
                .collect::<Vec<_>>();
            for (entry, song) in edited.iter().zip(remote.songs) {
                source
                    .listed_titles
                    .insert(entry.track_id.clone(), song.title);
            }
            let previous = source
                .published
                .iter()
                .map(|item| item.entry.clone())
                .collect::<Vec<_>>();
            source.overlay = playlist::observe(&source.overlay, &previous, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            source.published = edited
                .into_iter()
                .zip(tracks)
                .map(|(entry, song_id)| Published { entry, song_id })
                .collect();
        }
        state.sources.insert(source.id, source.clone());
        self.store.save(state)
    }

    fn publish(
        &self,
        state: &mut State,
        source: &mut Source,
        target: &dyn PlaylistTarget,
    ) -> Result<()> {
        self.read_remote(state, source, target)?;
        let paths = source
            .effective
            .iter()
            .filter(|entry| video_id(&entry.track_id))
            .filter_map(|entry| asset_for(state, &entry.track_id))
            .filter(|asset| self.media.present(&asset.path))
            .map(|asset| asset.path.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let resolved = target.resolve(&paths)?;
        publishable(source, &song_mapping(source, state, &resolved))?;
        if source.navidrome_id.is_none() {
            let marker = format!("music-sync:{}", source.provider_id);
            source.pending_creation = true;
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            source.navidrome_id = Some(match target.find_created(&marker)? {
                Some(id) => id,
                None => target.create(source.display_name(), &marker)?,
            });
            source.pending_creation = false;
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            self.read_remote(state, source, target)?;
        }
        let desired = song_mapping(source, state, &resolved);
        publishable(source, &desired)?;
        let id = source.navidrome_id.clone().ok_or(Error::Storage)?;
        let before = source
            .published
            .iter()
            .map(|p| p.song_id.clone())
            .collect::<Vec<_>>();
        let after = desired
            .iter()
            .map(|p| p.song_id.clone())
            .collect::<Vec<_>>();
        if source.cover_ready
            && source.published_cover.is_none()
            && target.get(&id)?.has_custom_cover == Some(false)
        {
            target.upload_cover(&id, self.media.cover(source.id)?)?;
            source.published_cover = source.cover_origin.clone();
        }
        if before != after {
            source.pending = Some(desired.clone());
            state.sources.insert(source.id, source.clone());
            self.store.save(state)?;
            match target.replace(&id, &before, &after) {
                Err(Error::NavidromeChanged) => {
                    source.pending = None;
                    return Err(Error::NavidromeChanged);
                }
                other => other?,
            }
        }
        source.published = desired;
        source.pending = None;
        state.sources.insert(source.id, source.clone());
        self.store.save(state)?;
        Ok(())
    }
}

fn song_mapping(
    source: &Source,
    state: &State,
    resolved: &BTreeMap<String, String>,
) -> Vec<Published> {
    let previously_published = source
        .published
        .iter()
        .map(|row| (&row.entry.id, &row.song_id))
        .collect::<BTreeMap<_, _>>();
    source
        .effective
        .iter()
        .filter_map(|entry| {
            let song_id = if let Some(remote) = entry.track_id.strip_prefix("nav:") {
                remote.to_owned()
            } else {
                asset_for(state, &entry.track_id)
                    .and_then(|asset| resolved.get(&asset.path))
                    .or_else(|| previously_published.get(&entry.id).copied())?
                    .clone()
            };
            Some(Published {
                entry: entry.clone(),
                song_id,
            })
        })
        .collect()
}

fn publishable(source: &Source, desired: &[Published]) -> Result<()> {
    if desired.is_empty() && !source.effective.is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(())
}

fn same_songs(entries: &[Published], songs: &[&str]) -> bool {
    entries
        .iter()
        .map(|entry| entry.song_id.as_str())
        .eq(songs.iter().copied())
}

/// The channel and length a playlist lists for a track, from the first source that has them.
pub(crate) fn listed_details<'a>(state: &'a State, track: &str) -> Option<&'a ListedDetails> {
    state
        .sources
        .values()
        .find_map(|source| source.listed_details.get(track))
}

/// The name a source shows, for job messages.
fn name_of(state: &State, id: u64) -> String {
    state.sources.get(&id).map_or_else(
        || format!("Source {id}"),
        |source| source.display_name().to_owned(),
    )
}

/// Takes the owner's changes to `source`. False when the owner removed it or linked another
/// playlist, whose tracks this run has not read.
fn still_listed(state: &State, source: &mut Source) -> bool {
    let read = source.provider_id.clone();
    adopt_owner_changes(state, source) && source.provider_id == read
}

pub(crate) fn asset_for<'a>(state: &'a State, source: &str) -> Option<&'a Asset> {
    state.assets.get(
        state
            .aliases
            .get(source)
            .map(String::as_str)
            .unwrap_or(source),
    )
}

/// Keeps previously confirmed entries that a snapshot with hidden unavailable entries does not
/// list. Each one stays after the entry that preceded it before, so additions and reorders still
/// apply while missing entries are not treated as removed.
fn retain_missing(previous: &[Entry], output: &mut Vec<Entry>) {
    let listed: BTreeSet<_> = output.iter().map(|entry| entry.id.clone()).collect();
    let mut anchor: Option<String> = None;
    for entry in previous {
        if !listed.contains(&entry.id) {
            let position = anchor
                .as_ref()
                .and_then(|id| output.iter().position(|item| &item.id == id))
                .map_or(0, |index| index + 1);
            output.insert(position, entry.clone());
        }
        anchor = Some(entry.id.clone());
    }
}

fn reconcile_snapshot(source: &mut Source, snapshot: &Snapshot) -> Result<Vec<Entry>> {
    if !snapshot.complete
        || snapshot
            .tracks
            .iter()
            .any(|track| track.video_id.as_ref().is_none_or(|id| !video_id(id)))
    {
        source.suspect_snapshot = None;
        source.accept_suspect = false;
        return Err(Error::Incomplete);
    }
    let mut previous: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for entry in &source.upstream {
        previous
            .entry(entry.track_id.clone())
            .or_default()
            .push_back(entry.id.clone());
    }
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for track in &snapshot.tracks {
        let track_id = track.video_id.as_ref().unwrap().clone();
        let fallback = previous.get_mut(&track_id).and_then(VecDeque::pop_front);
        let id = track
            .occurrence_id
            .as_ref()
            .map(|id| format!("up:{}:{id}", source.provider_id))
            .or(fallback)
            .unwrap_or_else(|| occurrence("up"));
        if !seen.insert(id.clone()) {
            return Err(Error::Incomplete);
        }
        output.push(Entry { id, track_id });
    }
    if snapshot.hidden_unavailable > 0 {
        retain_missing(&source.upstream, &mut output);
    }
    let suspicious = !source.upstream.is_empty()
        && (output.is_empty()
            || (source.upstream.len() > 5 && output.len() * 2 < source.upstream.len()));
    if suspicious {
        let matches_previous = source.suspect_snapshot.as_ref().is_some_and(|old| {
            old.iter()
                .map(|entry| &entry.track_id)
                .eq(output.iter().map(|entry| &entry.track_id))
        });
        if !matches_previous {
            source.suspect_snapshot = Some(output);
            source.accept_suspect = false;
            source.revision += 1;
            return Err(Error::Incomplete);
        }
        if !source.accept_suspect {
            return Err(Error::Incomplete);
        }
    }
    Ok(output)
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
