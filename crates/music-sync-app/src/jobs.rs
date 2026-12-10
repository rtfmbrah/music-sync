//! Jobs, the schedule and the pacing of provider requests.

use std::{
    sync::{PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

use chrono::{Local, Utc};

use crate::model::{
    Continuation, Job, JobAction, JobControl, JobKind, Recording, Schedule, Snapshot, State,
};
use crate::ports::{Error, Result};
use crate::{App, cron::Cron, epoch, stamp};

/// The schedule intervals the owner may choose: a minute to thirty days, in seconds.
const INTERVALS: std::ops::RangeInclusive<u64> = 60..=30 * 86400;

impl App {
    pub fn sync(&self, source_id: Option<u64>) -> Result<Job> {
        self.run_sync(source_id, false, |_| {})?
            .ok_or(Error::Storage)
    }

    pub fn queue_sync(&self, source_id: Option<u64>) -> Result<u64> {
        self.queue(move |app, started| app.run_sync(source_id, false, started).map(|_| ()))
    }

    /// Runs `work` on a background thread and returns the ID of the job it started, or the
    /// error that prevented the job from starting.
    pub(crate) fn queue(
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
    pub(crate) fn follow_library(&self, state: &State) -> Result<()> {
        match state.library_dir.as_deref().map(std::path::Path::new) {
            Some(dir) if dir != self.files.root() => self.files.switch_root(dir),
            _ => Ok(()),
        }
    }

    /// Records a new running job. Jobs left running by a stopped process become interrupted.
    pub(crate) fn begin_job(
        &self,
        state: &mut State,
        kind: JobKind,
        source_id: Option<u64>,
        phase: &str,
        message: &str,
        total: usize,
    ) -> Result<Job> {
        state.job_control = None;
        for earlier in &mut state.jobs {
            if matches!(earlier.status.as_str(), "running" | "paused") {
                earlier.status = "interrupted".into();
                earlier.completed_at = Some(stamp());
                earlier.message = "The process stopped during this job.".into();
            }
        }
        if state.jobs.len() >= 100 {
            state.jobs.drain(..=(state.jobs.len() - 100));
        }
        // Track notes make a job large; the activity view shows them for recent jobs only.
        let older = state.jobs.len().saturating_sub(4);
        for step in state.jobs[..older]
            .iter_mut()
            .flat_map(|job| &mut job.steps)
        {
            step.tracks = Vec::new();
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
            interval_seconds: default_interval.clamp(*INTERVALS.start(), *INTERVALS.end()),
            cron: None,
            next_run_at: None,
        }))
    }

    /// Turns the schedule on or off. It runs every `interval_seconds`, or at the times a cron
    /// expression names; an expression that never runs is refused.
    pub fn set_schedule(
        &self,
        enabled: bool,
        interval_seconds: u64,
        cron: Option<&str>,
    ) -> Result<Schedule> {
        let cron = cron.map(str::trim).filter(|cron| !cron.is_empty());
        if !INTERVALS.contains(&interval_seconds)
            || cron.is_some_and(|cron| {
                cron.parse::<Cron>()
                    .map_or(true, |cron| cron.next_after(&Local::now()).is_none())
            })
        {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            let mut schedule = Schedule {
                enabled,
                interval_seconds,
                cron: cron.map(str::to_owned),
                next_run_at: None,
            };
            schedule.next_run_at = enabled.then(|| next_run(&schedule));
            state.schedule = Some(schedule.clone());
            Ok(schedule)
        })
    }

    pub fn clear_jobs(&self) -> Result<()> {
        self.change(|state| {
            state
                .jobs
                .retain(|job| matches!(job.status.as_str(), "running" | "paused"));
            Ok(())
        })
    }

    /// Pauses, resumes or stops sync job `id`. The job obeys when it next reports progress,
    /// which it does for every track, so the track it is downloading finishes first.
    pub fn control_job(&self, id: u64, action: JobAction) -> Result<()> {
        self.change(|state| {
            let job = state
                .jobs
                .iter()
                .find(|job| job.id == id)
                .ok_or(Error::NotFound)?;
            if job.kind != JobKind::Sync || !matches!(job.status.as_str(), "running" | "paused") {
                return Err(Error::Conflict);
            }
            state.job_control = match action {
                JobAction::Resume => None,
                action => Some(JobControl { job_id: id, action }),
            };
            Ok(())
        })
    }

    /// Atomically claims a due run under the same lock used by manual syncs.
    pub fn run_scheduled_if_due(&self) -> Result<Option<Job>> {
        let state = self.store.load()?;
        if self.due_continuation(&state).is_none()
            && (!state.continuations.is_empty() || !schedule_due(state.schedule.as_ref()))
        {
            return Ok(None);
        }
        self.run_sync(None, true, |_| {})
    }

    /// The first continuation that may run now.
    pub(crate) fn due_continuation<'state>(
        &self,
        state: &'state State,
    ) -> Option<&'state Continuation> {
        let now = epoch();
        let eligible_at = self.continuation_eligible_at(state, now);
        state
            .continuations
            .iter()
            .find(|pending| pending.retry_at.max(eligible_at) <= now)
    }

    pub(crate) fn continuation_eligible_at(&self, state: &State, now: u64) -> u64 {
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

    pub(super) fn change<T>(&self, update: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let _lock = self.store.lock()?;
        let mut state = self.store.load()?;
        let item = update(&mut state)?;
        self.store.save(&state)?;
        // The change is saved; a playlist file that cannot be written is retried later.
        self.refresh_playlist_files(&mut state);
        Ok(item)
    }

    /// Like [`App::progress`], at most once a second, for steps that note many tracks.
    pub(crate) fn progress_now_and_then(
        &self,
        state: &mut State,
        job: &Job,
        last: &mut Instant,
    ) -> Result<()> {
        if last.elapsed() < Duration::from_secs(1) {
            return Ok(());
        }
        *last = Instant::now();
        self.progress(state, job)
    }

    /// Stores the job's progress, after doing what the owner asked of it: waits while it is
    /// paused, and fails with [`Error::Stopped`] once it is stopped.
    pub(crate) fn progress(&self, state: &mut State, job: &Job) -> Result<()> {
        let mut paused = false;
        loop {
            match state.job_control {
                Some(JobControl { job_id, action }) if job_id == job.id => match action {
                    JobAction::Stop => return Err(Error::Stopped),
                    JobAction::Pause => {
                        if !paused {
                            paused = true;
                            let mut waiting = job.clone();
                            "paused".clone_into(&mut waiting.status);
                            self.record(state, &waiting)?;
                        }
                        // The owner keeps editing while the job waits.
                        self.unlocked(state, || std::thread::sleep(Duration::from_secs(1)))?;
                    }
                    JobAction::Resume => state.job_control = None,
                },
                _ => return self.record(state, job),
            }
        }
    }

    /// Stores the job as it is.
    pub(crate) fn record(&self, state: &mut State, job: &Job) -> Result<()> {
        let stored = state.jobs.last_mut().ok_or(Error::Storage)?;
        *stored = job.clone();
        self.store.save(state)?;
        self.events.progress(job);
        Ok(())
    }

    pub(crate) fn paced<T>(
        &self,
        state: &mut State,
        call: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.paced_as(state, true, call)
    }

    /// Like [`Self::paced`], for a call that may ask YouTube for nothing but media: a
    /// download that reuses an inspection made moments before. It honours a cooldown and
    /// starts one when YouTube pushes back, but it neither waits nor spends the hourly budget.
    pub(crate) fn paced_follow_up<T>(
        &self,
        state: &mut State,
        call: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.paced_as(state, false, call)
    }

    /// Reads a playlist from the web API, or with the downloader when that fails.
    pub(crate) fn read_playlist(&self, state: &mut State, id: &str) -> Result<Snapshot> {
        if self.media.browses() {
            match self.browsed(state, || self.media.browse_playlist(id)) {
                Err(error) if falls_back(error) => {}
                result => return result,
            }
        }
        self.paced(state, || self.media.playlist(id))
    }

    /// Reads a video's details from the web API, or with the downloader when that fails. A
    /// track already found unavailable goes to the downloader at once: only it tells why, and
    /// a replacement search depends on that answer.
    pub(crate) fn read_track(&self, state: &mut State, id: &str) -> Result<Recording> {
        if self.media.browses() && !state.unavailable_tracks.contains_key(id) {
            match self.browsed(state, || self.media.browse_track(id)) {
                Err(error) if falls_back(error) => {}
                result => return result,
            }
        }
        self.paced(state, || self.media.inspect(id))
    }

    /// Paces a call to the web API. It keeps a shorter gap of its own and spends none of the
    /// hourly budget, which counts downloader runs, but it honours and starts cooldowns.
    fn browsed<T>(&self, state: &mut State, call: impl FnOnce() -> Result<T>) -> Result<T> {
        if state.cooldown_until > epoch() {
            return Err(Error::ProviderBackoff(state.cooldown_until));
        }
        self.paced_calls.fetch_add(1, Ordering::Relaxed);
        let result = self.unlocked(state, || {
            let mut last = self
                .last_browse
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // An eighth of the downloader's gap: one second with the default of eight.
            let gap = self.pacing.minimum_interval / 8;
            if let Some(wait) = last.and_then(|at| gap.checked_sub(at.elapsed())) {
                std::thread::sleep(wait);
            }
            let result = call();
            *last = Some(Instant::now());
            result
        })?;
        self.after_call(state, result)
    }

    fn paced_as<T>(
        &self,
        state: &mut State,
        counted: bool,
        call: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let now = epoch();
        state
            .request_times
            .retain(|time| time.saturating_add(3600) > now);
        if state.cooldown_until > now {
            return Err(Error::ProviderBackoff(state.cooldown_until));
        }
        if !counted {
            let result = self.unlocked(state, call)?;
            return self.after_call(state, result);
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
        self.after_call(state, result)
    }

    /// Starts a cooldown when YouTube throttled the call or asked for verification.
    fn after_call<T>(&self, state: &mut State, result: Result<T>) -> Result<T> {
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

/// Whether a failed web API call is retried with the downloader. Pauses and storage
/// failures are not: the downloader would meet the same limit or the same disk.
fn falls_back(error: Error) -> bool {
    !(error.pauses_sync() || matches!(error, Error::Storage | Error::Busy))
}

/// When a schedule runs next: at the next time its cron expression names, or one interval
/// from now.
pub(crate) fn next_run(schedule: &Schedule) -> String {
    if let Some(next) = schedule
        .cron
        .as_deref()
        .and_then(|cron| cron.parse::<Cron>().ok())
        .and_then(|cron| cron.next_after(&Local::now()))
    {
        return next.to_rfc3339();
    }
    let interval = Duration::from_secs(
        schedule
            .interval_seconds
            .clamp(*INTERVALS.start(), *INTERVALS.end()),
    );
    // The clamp keeps the interval far inside chrono's range.
    let interval = chrono::Duration::from_std(interval).unwrap_or(chrono::Duration::days(30));
    (Utc::now() + interval).to_rfc3339()
}

pub(crate) fn schedule_due(schedule: Option<&Schedule>) -> bool {
    schedule
        .filter(|schedule| schedule.enabled)
        .and_then(|schedule| schedule.next_run_at.as_deref())
        .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
        .is_some_and(|time| time <= Utc::now())
}
