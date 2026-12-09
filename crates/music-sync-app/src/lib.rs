use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::Utc;
use music_sync_core::{
    Kind, Link, Metadata, MetadataEdit,
    import::video_id_from_text,
    likely_same_song,
    playlist::{self, Overlay},
    video_id,
};
use uuid::Uuid;

mod import;
mod library;
mod locks;
pub mod model;
mod playlist_files;
pub mod ports;
mod sync;

pub use library::{LibraryAdoption, LibraryMove};
use model::{Candidate, CandidateStatus, EditEntry, Job, JobKind, Review, Schedule, Source, State};
use ports::{Acquirer, Error, Events, LibraryFiles, PlaylistTarget, Result, Store};

#[derive(Clone, Copy)]
pub struct Pacing {
    pub minimum_interval: Duration,
    pub hourly_requests: usize,
    pub cooldown: Duration,
}

#[derive(Clone)]
pub struct App {
    store: Arc<dyn Store>,
    media: Arc<dyn Acquirer>,
    files: Arc<dyn LibraryFiles>,
    target: Option<Arc<dyn PlaylistTarget>>,
    events: Arc<dyn Events>,
    pacing: Pacing,
    paced_calls: Arc<AtomicU64>,
}

impl App {
    pub fn new(
        store: Arc<dyn Store>,
        media: Arc<dyn Acquirer>,
        files: Arc<dyn LibraryFiles>,
        target: Option<Arc<dyn PlaylistTarget>>,
        events: Arc<dyn Events>,
        pacing: Pacing,
    ) -> Self {
        Self {
            store,
            media,
            files,
            target,
            events,
            pacing: Pacing {
                hourly_requests: pacing.hourly_requests.max(1),
                ..pacing
            },
            paced_calls: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn snapshot(&self) -> Result<State> {
        self.store.load()
    }

    pub fn add_source(&self, kind: Kind, url: &str, name: Option<String>) -> Result<Source> {
        let link = Link::parse(kind, url).ok_or(Error::Invalid)?;
        self.change(|state| {
            check_duplicate(state, &link, None)?;
            let id = state.allocate();
            let source = Source {
                id,
                kind,
                url: link.url(),
                provider_id: link.id,
                name: checked_name(name)?,
                upstream_title: None,
                cover_ready: false,
                cover_origin: None,
                upstream: Vec::new(),
                effective: Vec::new(),
                overlay: Overlay::default(),
                listed_titles: BTreeMap::new(),
                listed_details: BTreeMap::new(),
                navidrome_id: None,
                published: Vec::new(),
                pending: None,
                pending_creation: false,
                published_cover: None,
                has_snapshot: false,
                suspect_snapshot: None,
                accept_suspect: false,
                revision: 0,
                remote_conflict: false,
            };
            state.sources.insert(id, source.clone());
            Ok(source)
        })
    }

    pub fn update_source(
        &self,
        id: u64,
        kind: Kind,
        url: &str,
        name: Option<String>,
    ) -> Result<Source> {
        let link = Link::parse(kind, url).ok_or(Error::Invalid)?;
        self.change(|state| {
            check_duplicate(state, &link, Some(id))?;
            let source = state.sources.get_mut(&id).ok_or(Error::NotFound)?;
            if source.kind != kind {
                return Err(Error::Conflict);
            }
            if source.provider_id != link.id {
                state.resume_occurrences.remove(&id);
                state.unavailable_during_resume.remove(&id);
                source.provider_id = link.id.clone();
                source.cover_ready = false;
                source.cover_origin = None;
                source.has_snapshot = false;
                source.suspect_snapshot = None;
                source.accept_suspect = false;
                source.revision += 1;
            }
            source.url = link.url();
            source.name = checked_name(name)?;
            Ok(source.clone())
        })
    }

    pub fn remove_source(&self, id: u64) -> Result<()> {
        self.change(|state| {
            state.sources.remove(&id).ok_or(Error::NotFound)?;
            state.resume_occurrences.remove(&id);
            state.unavailable_during_resume.remove(&id);
            state
                .continuations
                .retain(|pending| pending.source_id != Some(id));
            Ok(())
        })
    }

    pub fn edit_playlist(&self, source_id: u64, tracks: Vec<String>) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&source_id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if tracks.len() > 50_000
                || tracks.iter().any(|id| {
                    !video_id(id)
                        && !state.assets.contains_key(id)
                        && !source.effective.iter().any(|e| &e.track_id == id)
                })
            {
                return Err(Error::Invalid);
            }
            let edited = playlist::align(&source.effective, &tracks, || occurrence("local"));
            source.overlay = playlist::observe(&source.overlay, &source.effective, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            Ok(())
        })
    }

    pub fn edit_playlist_exact(
        &self,
        source_id: u64,
        revision: u64,
        entries: Vec<EditEntry>,
    ) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&source_id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if source.revision != revision {
                return Err(Error::Conflict);
            }
            if entries.len() > 50_000 {
                return Err(Error::Invalid);
            }
            let before = source
                .effective
                .iter()
                .map(|entry| (&entry.id, &entry.track_id))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut ids = BTreeSet::new();
            let edited = entries
                .into_iter()
                .map(|entry| {
                    let id = match entry.id {
                        Some(id)
                            if before.get(&id) == Some(&&entry.track_id)
                                && ids.insert(id.clone()) =>
                        {
                            id
                        }
                        None if video_id(&entry.track_id)
                            || state.assets.contains_key(&entry.track_id) =>
                        {
                            occurrence("local")
                        }
                        _ => return Err(Error::Invalid),
                    };
                    Ok(playlist::Entry {
                        id,
                        track_id: entry.track_id,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            source.overlay = playlist::observe(&source.overlay, &source.effective, &edited);
            source.effective = playlist::merge(&source.upstream, &source.overlay);
            source.revision += 1;
            Ok(())
        })
    }

    pub fn reset_playlist(&self, id: u64, revision: Option<u64>) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if revision.is_some_and(|revision| revision != source.revision) {
                return Err(Error::Conflict);
            }
            source.overlay = Overlay::default();
            source.effective = source.upstream.clone();
            source.revision += 1;
            Ok(())
        })
    }

    pub fn accept_snapshot(&self, id: u64, revision: Option<u64>) -> Result<()> {
        self.change(|state| {
            let source = state
                .sources
                .get_mut(&id)
                .filter(|s| s.kind != Kind::Track)
                .ok_or(Error::NotFound)?;
            if source.suspect_snapshot.is_none()
                || revision.is_some_and(|revision| revision != source.revision)
            {
                return Err(Error::Conflict);
            }
            source.accept_suspect = true;
            Ok(())
        })
    }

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

    /// The suggested replacements grouped by the track they replace: tracks still waiting
    /// for a decision first, then the most recently suggested.
    pub fn review(&self) -> Result<Vec<Review>> {
        let state = self.store.load()?;
        let mut groups: Vec<Review> = Vec::new();
        for candidate in state.candidates.iter().rev() {
            let original = &candidate.source_track_id;
            let index = match groups.iter().position(|group| &group.track_id == original) {
                Some(index) => index,
                None => {
                    groups.push(review_group(&state, original));
                    groups.len() - 1
                }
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
        self.change(|state| {
            known_missing(state, original)?;
            let recording = self.paced(state, || self.media.inspect(&id))?;
            let metadata = recording.metadata;
            Ok(approve_replacement(
                state,
                original,
                &id,
                (metadata.title, metadata.artist, metadata.duration_secs),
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
            let id = match self.same_audio(state, &[], &fingerprint, &metadata, true) {
                Some(existing) => existing,
                None => {
                    let id = format!("local-{}", Uuid::new_v4().simple());
                    self.import_file(state, file, metadata, &id, fingerprint, false)?;
                    id
                }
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

    pub fn edit_metadata(&self, id: &str, edits: MetadataEdit) -> Result<()> {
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
        asset.edits = Some(current);
        asset.retag_pending = true;
        let mut metadata = asset.metadata.clone();
        asset.edits.as_ref().unwrap().apply_for_file(&mut metadata);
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

    pub fn accept_remote_state(&self, id: u64) -> Result<()> {
        let target = self.target.as_deref().ok_or(Error::Invalid)?;
        // A sync publishes the same playlists, so this waits until none runs.
        let _job = self.store.job_lock()?;
        self.change(|state| {
            let mut source = state.sources.get(&id).cloned().ok_or(Error::NotFound)?;
            if source.pending.is_none() || source.navidrome_id.is_none() {
                return Err(Error::Conflict);
            }
            source.pending = None;
            source.remote_conflict = false;
            self.read_remote(state, &mut source, target)
        })
    }

    pub fn sync(&self, source_id: Option<u64>) -> Result<Job> {
        self.run_sync(source_id, false, |_| {})?
            .ok_or(Error::Storage)
    }

    pub fn queue_sync(&self, source_id: Option<u64>) -> Result<u64> {
        self.queue(move |app, started| app.run_sync(source_id, false, started).map(|_| ()))
    }

    /// Runs `work` on a background thread and returns the ID of the job it started, or the
    /// error that prevented the job from starting.
    fn queue(
        &self,
        work: impl FnOnce(&App, &mut dyn FnMut(u64)) -> Result<()> + Send + 'static,
    ) -> Result<u64> {
        let app = self.clone();
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("music-sync-job".into())
            .spawn(move || {
                let early = send.clone();
                let mut started = move |id| {
                    let _ = early.send(Ok(id));
                };
                if let Err(error) = work(&app, &mut started) {
                    let _ = send.send(Err(error));
                }
            })
            .map_err(|_| Error::Temporary)?;
        receive.recv().map_err(|_| Error::Temporary)?
    }

    /// Uses the library directory stored in the catalog. Another process, such as the web
    /// service, may have moved the library since this one started.
    fn follow_library(&self, state: &State) -> Result<()> {
        match state.library_dir.as_deref().map(std::path::Path::new) {
            Some(dir) if dir != self.files.root() => self.files.switch_root(dir),
            _ => Ok(()),
        }
    }

    /// Records a new running job. Jobs left running by a stopped process become interrupted.
    fn begin_job(
        &self,
        state: &mut State,
        kind: JobKind,
        source_id: Option<u64>,
        phase: &str,
        message: &str,
        total: usize,
    ) -> Result<Job> {
        for earlier in &mut state.jobs {
            if earlier.status == "running" {
                earlier.status = "interrupted".into();
                earlier.completed_at = Some(stamp());
                earlier.message = "The process stopped during this job.".into();
            }
        }
        if state.jobs.len() >= 100 {
            state.jobs.drain(..=(state.jobs.len() - 100));
        }
        let job = Job {
            id: state.allocate(),
            kind,
            source_id,
            status: "running".into(),
            phase: phase.into(),
            message: message.into(),
            current: 0,
            total,
            started_at: stamp(),
            completed_at: None,
            steps: Vec::new(),
        };
        state.jobs.push(job.clone());
        self.progress(state, &job)?;
        Ok(job)
    }

    pub fn schedule(&self, default_interval: u64) -> Result<Schedule> {
        Ok(self.store.load()?.schedule.unwrap_or(Schedule {
            enabled: false,
            interval_seconds: default_interval.clamp(60, 30 * 86400),
            next_run_at: None,
        }))
    }

    pub fn set_schedule(&self, enabled: bool, interval_seconds: u64) -> Result<Schedule> {
        if !(60..=30 * 86400).contains(&interval_seconds) {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            let schedule = Schedule {
                enabled,
                interval_seconds,
                next_run_at: enabled.then(|| {
                    (Utc::now() + chrono::Duration::seconds(interval_seconds as i64)).to_rfc3339()
                }),
            };
            state.schedule = Some(schedule.clone());
            Ok(schedule)
        })
    }

    pub fn clear_jobs(&self) -> Result<()> {
        self.change(|state| {
            state.jobs.retain(|job| job.status == "running");
            Ok(())
        })
    }

    /// Atomically claims a due run under the same lock used by manual syncs.
    pub fn run_scheduled_if_due(&self) -> Result<Option<Job>> {
        let state = self.store.load()?;
        if !self.continuation_due(&state)
            && (!state.continuations.is_empty() || !schedule_due(state.schedule.as_ref()))
        {
            return Ok(None);
        }
        self.run_sync(None, true, |_| {})
    }

    fn continuation_due(&self, state: &State) -> bool {
        let now = epoch();
        let eligible_at = self.continuation_eligible_at(state, now);
        state
            .continuations
            .iter()
            .any(|pending| pending.retry_at.max(eligible_at) <= now)
    }

    fn continuation_eligible_at(&self, state: &State, now: u64) -> u64 {
        let mut active: Vec<_> = state
            .request_times
            .iter()
            .copied()
            .filter(|time| time.saturating_add(3600) > now)
            .collect();
        active.sort_unstable();
        // A continuation reads its playlist again before it goes on, so it waits for a tenth
        // of the budget instead of starting for every slot that frees up.
        let batch = (self.pacing.hourly_requests / 10)
            .clamp(3, 25)
            .min(self.pacing.hourly_requests);
        let budget = if active.len().saturating_add(batch) > self.pacing.hourly_requests {
            active[active.len() + batch - self.pacing.hourly_requests - 1].saturating_add(3600)
        } else {
            0
        };
        state.cooldown_until.max(budget)
    }

    fn change<T>(&self, update: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let _lock = self.store.lock()?;
        let mut state = self.store.load()?;
        let item = update(&mut state)?;
        self.store.save(&state)?;
        // The change is saved; a playlist file that cannot be written is retried later.
        let _ = self.write_playlist_files(&mut state);
        Ok(item)
    }

    fn progress(&self, state: &mut State, job: &Job) -> Result<()> {
        let stored = state.jobs.last_mut().ok_or(Error::Storage)?;
        *stored = job.clone();
        self.store.save(state)?;
        self.events.progress(job);
        Ok(())
    }

    fn paced<T>(&self, state: &mut State, call: impl FnOnce() -> Result<T>) -> Result<T> {
        let now = epoch();
        state
            .request_times
            .retain(|time| time.saturating_add(3600) > now);
        if state.cooldown_until > now {
            return Err(Error::ProviderBackoff(state.cooldown_until));
        }
        if state.request_times.len() >= self.pacing.hourly_requests {
            let mut active = state.request_times.clone();
            active.sort_unstable();
            let next = active[active.len() - self.pacing.hourly_requests].saturating_add(3600);
            return Err(Error::BudgetExhausted(next));
        }
        let wait = state.request_times.last().map_or(Duration::ZERO, |last| {
            let elapsed = Duration::from_secs(now.saturating_sub(*last));
            self.pacing.minimum_interval.saturating_sub(elapsed)
        });
        state
            .request_times
            .push(now + wait.as_secs() + u64::from(wait.subsec_nanos() > 0));
        self.store.save(state)?;
        self.paced_calls.fetch_add(1, Ordering::Relaxed);
        // A long job lets the owner edit while it waits for YouTube.
        let result = self.unlocked(state, || {
            std::thread::sleep(wait);
            call()
        })?;
        if matches!(result, Err(Error::Throttled | Error::Verification)) {
            state.cooldown_until = epoch().saturating_add(self.pacing.cooldown.as_secs());
            self.store.save(state)?;
            return Err(if matches!(result, Err(Error::Verification)) {
                Error::ProviderVerification(state.cooldown_until)
            } else {
                Error::ProviderThrottled(state.cooldown_until)
            });
        }
        result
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

fn checked_name(name: Option<String>) -> Result<Option<String>> {
    let name = name
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if name
        .as_ref()
        .is_some_and(|value| value.len() > 200 || value.chars().any(char::is_control))
    {
        return Err(Error::Invalid);
    }
    Ok(name)
}

fn check_duplicate(state: &State, link: &Link, id: Option<u64>) -> Result<()> {
    if state.sources.values().any(|source| {
        Some(source.id) != id && source.kind == link.kind && source.provider_id == link.id
    }) {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub(crate) fn occurrence(prefix: &str) -> String {
    format!("{prefix}:{}", Uuid::new_v4())
}
fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn albums(state: &State) -> usize {
    state
        .assets
        .values()
        .filter_map(|asset| {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits {
                edit.apply(&mut metadata);
            }
            let album = metadata.album?.to_lowercase();
            let artist = metadata
                .album_artist
                .or(metadata.artist)
                .unwrap_or_default()
                .to_lowercase();
            Some((artist, album))
        })
        .collect::<BTreeSet<_>>()
        .len()
}

pub(crate) fn stamp() -> String {
    Utc::now().to_rfc3339()
}

/// A local time of day for messages, with the day when it is not today.
pub(crate) fn clock(epoch: u64) -> String {
    let Some(time) = i64::try_from(epoch)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
    else {
        return epoch.to_string();
    };
    let time = time.with_timezone(&chrono::Local);
    if time.date_naive() == chrono::Local::now().date_naive() {
        time.format("%H:%M").to_string()
    } else {
        time.format("%-d %b %Y, %H:%M").to_string()
    }
}

/// `count` with the singular or plural noun.
pub(crate) fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn schedule_due(schedule: Option<&Schedule>) -> bool {
    schedule
        .filter(|schedule| schedule.enabled)
        .and_then(|schedule| schedule.next_run_at.as_deref())
        .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
        .is_some_and(|time| time <= Utc::now())
}
