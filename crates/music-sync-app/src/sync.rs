use std::{collections::BTreeSet, sync::atomic::Ordering};

use music_sync_core::{Kind, playlist, video_id};

use crate::{
    App,
    locks::adopt_owner_changes,
    model::{
        Asset, CandidateStatus, Continuation, Job, JobKind, ListedDetails, Source, State,
        TrackNote, UnavailableTrack,
    },
    ports::{Error, Result},
    stamp,
};

mod assets;
mod enrich;
mod loudness;
mod remote;
mod replacements;
use remote::reconcile_snapshot;

impl App {
    pub(crate) fn run_sync(
        &self,
        source_id: Option<u64>,
        scheduled: bool,
        started: impl FnOnce(u64),
    ) -> Result<Option<Job>> {
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        self.follow_library(&state)?;
        let Some((source_id, resuming)) = self.claim_run(&mut state, source_id, scheduled)? else {
            return Ok(None);
        };
        let mut ids = run_order(&mut state, source_id, resuming)?;
        // The schedule leaves out the sources the owner syncs by hand.
        if scheduled && source_id.is_none() {
            ids.retain(|id| {
                state
                    .sources
                    .get(id)
                    .is_none_or(|source| !source.manual_only)
            });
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
        match self.sync_steps(&mut state, &mut job, source_id, ids) {
            Ok(failures) => self.finish_sync(&mut state, &mut job, source_id, &failures),
            Err(Error::Stopped) => stop_sync(&mut state, &mut job, source_id),
            Err(error) => return Err(error),
        }
        state.job_control = None;
        self.record(&mut state, &job)?;
        Ok(Some(job))
    }

    /// The sources, then the library steps unless a source paused the sync.
    fn sync_steps(
        &self,
        state: &mut State,
        job: &mut Job,
        source_id: Option<u64>,
        ids: Vec<u64>,
    ) -> Result<Vec<(u64, Error)>> {
        let failures = self.sync_sources(state, job, source_id, ids)?;
        if failures
            .last()
            .is_none_or(|(_, error)| !error.pauses_sync())
        {
            self.complete_releases(state, job)?;
            self.add_artwork(state, job)?;
            self.add_lyrics(state, job)?;
            self.add_loudness(state, job)?;
        }
        Ok(failures)
    }

    /// Decides whether a run goes ahead. A scheduled run goes ahead when an interrupted run
    /// may continue or the schedule is due. Returns the source to sync, `None` for all, and
    /// whether the run continues an interrupted one.
    fn claim_run(
        &self,
        state: &mut State,
        source_id: Option<u64>,
        scheduled: bool,
    ) -> Result<Option<(Option<u64>, bool)>> {
        if !scheduled {
            return Ok(Some((source_id, false)));
        }
        if let Some(due) = self.due_continuation(state) {
            let source_id = due.source_id;
            if source_id.is_some_and(|id| !state.sources.contains_key(&id)) {
                state
                    .continuations
                    .retain(|pending| pending.source_id != source_id);
                self.store.save(state)?;
                return Ok(None);
            }
            return Ok(Some((source_id, true)));
        }
        if state.continuations.is_empty()
            && let Some(schedule) = state
                .schedule
                .as_mut()
                .filter(|schedule| crate::jobs::schedule_due(Some(schedule)))
        {
            schedule.next_run_at = Some(crate::jobs::next_run(schedule));
            return Ok(Some((source_id, false)));
        }
        Ok(None)
    }

    /// Syncs the sources in turn and returns their failures. Stops at the first failure that
    /// pauses the sync or leaves the library unusable.
    fn sync_sources(
        &self,
        state: &mut State,
        job: &mut Job,
        source_id: Option<u64>,
        ids: Vec<u64>,
    ) -> Result<Vec<(u64, Error)>> {
        let mut failures = Vec::new();
        let job_requests_before = self.paced_calls.load(Ordering::Relaxed);
        for id in ids {
            // The owner may remove a source while an earlier one syncs.
            let Some(mut source) = state.sources.get(&id).cloned() else {
                continue;
            };
            job.phase = "discovery".into();
            job.message = format!("Checking {}", source.display_name());
            job.begin_step("source", Some(id));
            self.progress(state, job)?;
            let requests_before = self.paced_calls.load(Ordering::Relaxed);
            let tracks_before = state.assets.len();
            let outcome = self.sync_source(state, &mut source, job);
            if adopt_owner_changes(state, &mut source) {
                state.sources.insert(id, source);
            }
            // Tracks downloaded so far reach the playlist file even when the source stopped early.
            self.refresh_playlist_files(state);
            if matches!(outcome, Err(Error::Stopped)) {
                return Err(Error::Stopped);
            }
            let added = state.assets.len().saturating_sub(tracks_before);
            report_source(state, job, id, outcome, added);
            if let Err(error) = outcome {
                failures.push((id, error));
            }
            if !outcome.is_err_and(Error::pauses_sync) {
                if source_id.is_none() {
                    state.round_done.insert(id);
                }
                job.current += 1;
                state.resume_occurrences.remove(&id);
                state.unavailable_during_resume.remove(&id);
                self.progress(state, job)?;
            }
            if outcome.is_err_and(|error| {
                error.pauses_sync() || matches!(error, Error::CookieFile | Error::Storage)
            }) {
                let requests_after = self.paced_calls.load(Ordering::Relaxed);
                if source_id.is_none()
                    && outcome.is_err_and(Error::pauses_sync)
                    && requests_after > job_requests_before
                {
                    state.next_sync_source =
                        resume_point(state, id, requests_after == requests_before);
                    self.store.save(state)?;
                }
                break;
            }
        }
        Ok(failures)
    }

    /// Sets the job's final status and message, and schedules the continuation of a paused run.
    /// A stopped run is finished by [`stop_sync`] instead.
    fn finish_sync(
        &self,
        state: &mut State,
        job: &mut Job,
        source_id: Option<u64>,
        failures: &[(u64, Error)],
    ) {
        job.phase = "finished".into();
        job.completed_at = Some(stamp());
        let pause = failures.last().filter(|(_, error)| error.pauses_sync());
        state
            .continuations
            .retain(|pending| pending.source_id != source_id);
        let Some(&(id, error)) = pause else {
            if source_id.is_none() {
                state.round_done.clear();
            }
            let (status, message) = run_summary(state, failures, source_id.is_none());
            job.status = status.into();
            job.message = message;
            return;
        };
        let retry_at = match error {
            Error::BudgetExhausted(time)
            | Error::ProviderBackoff(time)
            | Error::ProviderThrottled(time)
            | Error::ProviderVerification(time) => time,
            _ => state.cooldown_until,
        };
        let eligible_at = retry_at.max(self.continuation_eligible_at(state, crate::epoch()));
        let others = if failures.len() > 1 {
            format!(
                " {} need attention.",
                crate::count(failures.len() - 1, "other source", "other sources")
            )
        } else {
            String::new()
        };
        job.status = "cooldown".into();
        job.message = format!(
            "{}: {}. Continues at {}.{others}",
            name_of(state, id),
            pause_reason(error),
            crate::clock(eligible_at)
        );
        state.continuations.push(Continuation {
            source_id,
            retry_at,
        });
    }

    fn sync_source(&self, state: &mut State, source: &mut Source, job: &mut Job) -> Result<()> {
        if source.kind == Kind::Track {
            job.phase = "acquire".into();
            self.progress(state, job)?;
            self.ensure_asset(state, &source.provider_id, source.name.as_deref())?;
            return Ok(());
        }
        // A local playlist has no upstream provider; its imported baseline is fixed.
        if source.kind != Kind::Local && !self.read_upstream(state, source)? {
            return Ok(());
        }
        source.effective = playlist::merge(&source.upstream, &source.overlay);
        if let Some(target) = self.target.as_deref() {
            self.read_remote(state, source, target)?;
        }
        state.sources.insert(source.id, source.clone());
        self.store.save(state)?;

        job.phase = "acquire".into();
        let unresolved = self.acquire_tracks(state, source, job)?;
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

    /// Reads the playlist from YouTube into `source`. False when the owner removed or relinked
    /// the source meanwhile.
    fn read_upstream(&self, state: &mut State, source: &mut Source) -> Result<bool> {
        let snapshot = self.read_playlist(state, &source.provider_id)?;
        if !still_listed(state, source) {
            return Ok(false);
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
            source.cover_version += 1;
        }
        Ok(true)
    }

    /// Downloads the tracks of `source` that are missing, starting where an interrupted run
    /// stopped. True when some tracks are still unavailable.
    fn acquire_tracks(&self, state: &mut State, source: &Source, job: &mut Job) -> Result<bool> {
        let mut visited = BTreeSet::new();
        let mut unresolved = false;
        let start = state
            .resume_occurrences
            .get(&source.id)
            .and_then(|id| source.effective.iter().position(|entry| &entry.id == id))
            .unwrap_or(0);
        let count = source.effective.len();
        for index in (start..count).chain(0..start) {
            let entry = &source.effective[index];
            if !video_id(&entry.track_id) || !visited.insert(&entry.track_id) {
                continue;
            }
            let note = |state: &State, outcome: &str, detail: &str| {
                track_note(state, Some(source), &entry.track_id, outcome, detail)
            };
            if waits_for_check(state, source.id, &entry.track_id) {
                unresolved = true;
                job.note_track(note(state, "waiting", "Unavailable, checked again later"));
                continue;
            }
            let position = format!("{}: track {} of {count}", source.display_name(), index + 1);
            let missing = asset_for(state, &entry.track_id).is_none();
            if missing {
                job.message.clone_from(&position);
                job.note_track(note(state, "running", "Downloading"));
                self.progress(state, job)?;
            }
            let title = source.listed_titles.get(&entry.track_id);
            match self.ensure_asset(state, &entry.track_id, title.map(String::as_str)) {
                Ok(()) => {
                    state.unavailable_tracks.remove(&entry.track_id);
                    if missing {
                        job.note_track(if asset_for(state, &entry.track_id).is_some() {
                            note(state, "done", "Added to the library")
                        } else {
                            note(state, "waiting", "A replacement waits for review")
                        });
                        self.progress(state, job)?;
                    }
                }
                Err(Error::Unavailable) => {
                    unresolved = true;
                    mark_unavailable(state, source.id, &entry.track_id);
                    job.message = format!("{position} is unavailable");
                    job.note_track(note(state, "problem", "Unavailable on YouTube"));
                    self.progress(state, job)?;
                }
                Err(error) => {
                    let outcome = if error.pauses_sync() {
                        state.resume_occurrences.insert(source.id, entry.id.clone());
                        self.store.save(state)?;
                        "waiting"
                    } else {
                        "problem"
                    };
                    job.note_track(note(state, outcome, &error.to_string()));
                    return Err(error);
                }
            }
        }
        Ok(unresolved)
    }
}

/// A note on what happened to a track, named by its library tags or else by what the
/// playlist lists.
pub(crate) fn track_note(
    state: &State,
    source: Option<&Source>,
    track_id: &str,
    outcome: &str,
    detail: &str,
) -> TrackNote {
    let (artist, title) = if let Some(asset) = asset_for(state, track_id) {
        let mut tags = asset.metadata.clone();
        if let Some(edit) = &asset.edits {
            edit.apply(&mut tags);
        }
        (tags.artist, Some(tags.title))
    } else {
        let listed = |source: &Source| {
            let channel = source
                .listed_details
                .get(track_id)
                .and_then(|details| details.channel.as_deref())
                .map(|channel| channel.trim_end_matches(" - Topic").to_owned());
            (channel, source.listed_titles.get(track_id).cloned())
        };
        source.map(listed).unwrap_or_default()
    };
    TrackNote {
        track_id: track_id.to_owned(),
        artist,
        title,
        outcome: outcome.into(),
        detail: detail.into(),
    }
}

/// The sources of a run, starting where an interrupted round stopped.
/// Ends a job the owner stopped. It does not continue on its own; a later run of all sources
/// starts with those this round has not finished.
fn stop_sync(state: &mut State, job: &mut Job, source_id: Option<u64>) {
    job.end_step("waiting", "Stopped");
    job.phase = "finished".into();
    job.status = "stopped".into();
    job.message = "Stopped".into();
    job.completed_at = Some(stamp());
    state
        .continuations
        .retain(|pending| pending.source_id != source_id);
}

fn run_order(state: &mut State, source_id: Option<u64>, resuming: bool) -> Result<Vec<u64>> {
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
    Ok(ids)
}

/// Writes how one source went into the job's message and its step.
fn report_source(state: &State, job: &mut Job, id: u64, outcome: Result<()>, added: usize) {
    let new_tracks = match added {
        0 => None,
        1 => Some("1 new track".to_owned()),
        count => Some(format!("{count} new tracks")),
    };
    match outcome {
        // The source itself was read; only some of its tracks are still missing.
        Err(Error::Unavailable) => {
            job.message = format!(
                "{} synced. Some tracks are unavailable.",
                name_of(state, id)
            );
            let summary = match &new_tracks {
                Some(new) => format!("{new}. Some tracks are unavailable."),
                None => "Some tracks are unavailable".into(),
            };
            job.end_step("done", &summary);
        }
        Err(error) => {
            job.message = format!("{}: {error}", name_of(state, id));
            let step = if error.pauses_sync() {
                "waiting"
            } else {
                "problem"
            };
            job.end_step(step, &error.to_string());
        }
        Ok(()) => {
            job.message = format!("{} synced", name_of(state, id));
            job.end_step("done", new_tracks.as_deref().unwrap_or("Up to date"));
        }
    }
}

/// Where the next round starts after a pause: the paused source again when it made no
/// requests yet, otherwise the one after it.
fn resume_point(state: &State, id: u64, unrequested: bool) -> Option<u64> {
    if unrequested {
        return Some(id);
    }
    state
        .sources
        .keys()
        .copied()
        .find(|next| *next > id)
        .or_else(|| state.sources.keys().next().copied())
}

/// Why a run paused, for its message.
fn pause_reason(error: Error) -> &'static str {
    match error {
        Error::BudgetExhausted(_) => "the hourly YouTube budget is used up",
        Error::ProviderThrottled(_) | Error::Throttled => "YouTube is limiting requests",
        Error::ProviderVerification(_) | Error::Verification => {
            "YouTube asked for bot verification"
        }
        _ => "YouTube asked to wait",
    }
}

/// The status and message of a run that did not pause, in one sentence the UI shows on its
/// own. Unavailable tracks alone are no problem: a run of all sources counts the sources that
/// have them.
fn run_summary(state: &State, failures: &[(u64, Error)], all: bool) -> (&'static str, String) {
    if failures.is_empty() {
        return ("complete", "Sync complete".into());
    }
    let problems: Vec<_> = failures
        .iter()
        .filter(|(_, error)| !matches!(error, Error::Unavailable))
        .collect();
    let Some(&&(id, error)) = problems.last() else {
        // Deleted or private videos stay unavailable; the rest of the run succeeded.
        let message = match failures.len() {
            _ if !all => "Sync complete. Some tracks are unavailable.".to_owned(),
            1 => "Sync complete. Unavailable tracks in 1 source.".to_owned(),
            count => format!("Sync complete. Unavailable tracks in {count} sources."),
        };
        return ("unavailable", message);
    };
    let message = format!("{}: {error}", name_of(state, id));
    if problems.len() > 1 {
        (
            "partial",
            format!("{} sources need attention. {message}", problems.len()),
        )
    } else {
        ("partial", message)
    }
}

/// Whether a missing track waits for its next check instead of being tried in this run.
fn waits_for_check(state: &State, source_id: u64, track: &str) -> bool {
    if asset_for(state, track).is_some() || state.aliases.contains_key(track) {
        return false;
    }
    let missed_in_this_round = state
        .unavailable_during_resume
        .get(&source_id)
        .is_some_and(|tracks| tracks.contains(track));
    let approved = state.candidates.iter().any(|candidate| {
        candidate.source_track_id == track && candidate.status == CandidateStatus::Approved
    });
    let checked_recently = state
        .unavailable_tracks
        .get(track)
        .is_some_and(|missing| missing.next_check > crate::epoch());
    missed_in_this_round || (!approved && checked_recently)
}

/// Counts a failed download and sets when the track is tried again.
fn mark_unavailable(state: &mut State, source_id: u64, track: &str) {
    let missing = state
        .unavailable_tracks
        .entry(track.to_owned())
        .or_default();
    missing.checks += 1;
    missing.next_check = crate::epoch() + UnavailableTrack::delay(missing.checks);
    state
        .unavailable_during_resume
        .entry(source_id)
        .or_default()
        .insert(track.to_owned());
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
    state
        .assets
        .get(state.aliases.get(source).map_or(source, String::as_str))
}
