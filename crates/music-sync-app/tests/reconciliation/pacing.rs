//! Pacing, cooldowns, continuations and the schedule.

use chrono::Timelike;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use music_sync_app::{
    App, Pacing,
    model::State,
    ports::{Error, Result, StateLock, Store},
};

use super::support::{
    A, B, C, IgnoreEvents, InMemory, Library, NoFiles, RecordEvents, SingleThreaded, app, subscribe,
};

#[test]
fn verification_pauses_and_persists_cooldown() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Verification));
    let app = app(media.clone(), None);
    subscribe(&app, "PLchallenge");
    subscribe(&app, "PLlater");
    media.set_playlist("PLchallenge", &[A], true);
    media.set_playlist("PLlater", &[B], true);
    let job = app.sync(None).unwrap();
    assert_eq!((job.status.as_str(), job.current), ("cooldown", 0));
    assert!(job.message.contains("bot verification"));
    assert!(app.snapshot().unwrap().cooldown_until > 0);
    let retry = app.sync(None).unwrap();
    assert!(retry.message.contains("YouTube asked to wait"));
    assert!(media.downloaded.lock().unwrap().is_empty());
}

#[test]
fn schedule_claims_one_overdue_run_and_clearing_retains_other_state() {
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    assert!(!app.schedule(3600).unwrap().enabled);
    assert!(matches!(
        app.set_schedule(true, 59, None),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        app.set_schedule(true, 2_592_001, None),
        Err(Error::Invalid)
    ));
    app.set_schedule(true, 60, None).unwrap();
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 42;
        state.schedule.as_mut().unwrap().next_run_at = Some("2000-01-01T00:00:00+00:00".into());
    }
    assert!(app.run_scheduled_if_due().unwrap().is_some());
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    let next_id = app.snapshot().unwrap().next_id;
    app.clear_jobs().unwrap();
    let state = app.snapshot().unwrap();
    assert!(state.jobs.is_empty());
    assert_eq!(state.next_id, next_id);
    assert_eq!(state.cooldown_until, 42);
    assert!(state.schedule.unwrap().enabled);
    app.set_schedule(false, 60, None).unwrap();
    assert!(app.run_scheduled_if_due().unwrap().is_none());

    // A cron expression decides the next run, and one cron cannot read or that never runs is
    // refused.
    for bad in ["0 3 * *", "0 0 30 feb *"] {
        assert!(matches!(
            app.set_schedule(true, 60, Some(bad)),
            Err(Error::Invalid)
        ));
    }
    let schedule = app.set_schedule(true, 60, Some(" 0 3 * * * ")).unwrap();
    assert_eq!(schedule.cron.as_deref(), Some("0 3 * * *"));
    let next = chrono::DateTime::parse_from_rfc3339(schedule.next_run_at.as_deref().unwrap())
        .unwrap()
        .with_timezone(&chrono::Local);
    assert_eq!((next.hour(), next.minute()), (3, 0));
    assert!(
        next > chrono::Local::now() && next - chrono::Local::now() <= chrono::Duration::days(1)
    );
    // An empty expression switches back to the interval.
    assert_eq!(app.set_schedule(true, 60, Some("")).unwrap().cron, None);
}

#[test]
fn clear_jobs_keeps_running_records() {
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    app.sync(None).unwrap();
    let mut running = app.snapshot().unwrap().jobs[0].clone();
    running.status = "running".into();
    store.0.lock().unwrap().jobs.push(running);
    app.clear_jobs().unwrap();
    assert_eq!(app.snapshot().unwrap().jobs.len(), 1);
    assert_eq!(app.snapshot().unwrap().jobs[0].status, "running");
}

#[test]
fn schedule_poll_avoids_lock_until_due_and_claim_is_saved_with_job() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Default)]
    struct ObservedStore {
        state: Mutex<State>,
        locks: AtomicUsize,
        saves: Mutex<Vec<State>>,
    }
    impl Store for ObservedStore {
        fn lock(&self) -> Result<Box<dyn StateLock>> {
            self.locks.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(SingleThreaded))
        }
        fn job_lock(&self) -> Result<Box<dyn StateLock>> {
            self.locks.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(SingleThreaded))
        }
        fn load(&self) -> Result<State> {
            Ok(self.state.lock().unwrap().clone())
        }
        fn save(&self, state: &State) -> Result<()> {
            self.saves.lock().unwrap().push(state.clone());
            *self.state.lock().unwrap() = state.clone();
            Ok(())
        }
    }
    let store = Arc::new(ObservedStore::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    assert_eq!(store.locks.load(Ordering::SeqCst), 0);
    app.set_schedule(true, 60, None).unwrap();
    let count = store.locks.load(Ordering::SeqCst);
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    assert_eq!(store.locks.load(Ordering::SeqCst), count);
    store
        .state
        .lock()
        .unwrap()
        .schedule
        .as_mut()
        .unwrap()
        .next_run_at = Some("2000-01-01T00:00:00Z".into());
    store.saves.lock().unwrap().clear();
    app.run_scheduled_if_due().unwrap().unwrap();
    let saves = store.saves.lock().unwrap();
    assert_eq!(saves[0].jobs.len(), 1);
    assert_eq!(saves[0].jobs[0].status, "running");
    assert_ne!(
        saves[0].schedule.as_ref().unwrap().next_run_at.as_deref(),
        Some("2000-01-01T00:00:00Z")
    );
}

#[test]
fn budget_pause_resumes_after_restart_and_rotates_sources() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 4,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let first = subscribe(&app, "PLbudgetfirst");
    let second = subscribe(&app, "PLbudgetsecond");
    media.set_playlist("PLbudgetfirst", &[A, B], true);
    media.set_playlist("PLbudgetsecond", &[C], true);
    let paused = app.sync(None).unwrap();
    assert!(
        paused
            .message
            .contains("the hourly YouTube budget is used up")
    );
    assert!(paused.message.contains("Continues at"));
    let state = app.snapshot().unwrap();
    assert_eq!(state.cooldown_until, 0);
    assert_eq!(state.next_sync_source, Some(second));
    let already_blocked = app.sync(None).unwrap();
    assert!(already_blocked.message.contains("budget is used up"));
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
    assert_eq!(
        state.resume_occurrences.get(&first),
        Some(&state.sources[&first].effective[1].id)
    );
    drop(app);
    store.0.lock().unwrap().request_times.clear();
    let restarted = make_app();
    let job = restarted.sync(None).unwrap();
    assert!(job.message.contains("budget is used up"));
    assert!(media.downloaded.lock().unwrap().contains(&C.to_owned()));
    store.0.lock().unwrap().request_times.clear();
    assert_eq!(restarted.sync(Some(first)).unwrap().status, "complete");
    assert!(media.downloaded.lock().unwrap().contains(&B.to_owned()));
    assert!(
        !restarted
            .snapshot()
            .unwrap()
            .resume_occurrences
            .contains_key(&first)
    );
}

#[test]
fn lowered_budget_reports_when_enough_requests_have_expired() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 2,
            cooldown: Duration::from_secs(60),
        },
    );
    subscribe(&app, "PLloweredbudget");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    store.0.lock().unwrap().request_times = vec![now - 100, now - 300, now - 200];
    let expected = chrono::DateTime::from_timestamp(i64::try_from(now - 100 + 3600).unwrap(), 0)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string();
    let job = app.sync(None).unwrap();
    assert!(job.message.contains(&expected), "{}", job.message);
}

#[test]
fn exhausted_between_sources_resumes_with_unstarted_source() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store,
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 3,
            cooldown: Duration::from_secs(60),
        },
    );
    subscribe(&app, "PLexactfirst");
    let second = subscribe(&app, "PLexactsecond");
    media.set_playlist("PLexactfirst", &[A], true);
    media.set_playlist("PLexactsecond", &[B], true);
    assert!(
        app.sync(None)
            .unwrap()
            .message
            .contains("budget is used up")
    );
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
    assert!(
        app.sync(None)
            .unwrap()
            .message
            .contains("budget is used up")
    );
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
}

#[test]
fn a_resumed_round_skips_the_sources_it_already_finished() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let events = Arc::new(RecordEvents::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        events.clone(),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let first = subscribe(&app, "PLroundone");
    subscribe(&app, "PLroundtwo");
    subscribe(&app, "PLroundthree");
    media.set_playlist("PLroundone", &[A], true);
    media.set_playlist("PLroundtwo", &[B], true);
    media.set_playlist("PLroundthree", &[C], true);
    media
        .download_failures
        .lock()
        .unwrap()
        .insert(B.into(), Error::Throttled);
    assert_eq!(app.sync(None).unwrap().status, "cooldown");
    assert_eq!(app.snapshot().unwrap().round_done, BTreeSet::from([first]));

    media.download_failures.lock().unwrap().clear();
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 0;
        state.continuations[0].retry_at = 0;
    }
    let resumed = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!((resumed.status.as_str(), resumed.total), ("complete", 2));
    assert!(app.snapshot().unwrap().round_done.is_empty());
    let checking = "Checking PLroundone".to_owned();
    let messages = events.0.lock().unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|(_, message)| *message == checking)
            .count(),
        1
    );
}

#[test]
fn large_cooldown_deadline_is_not_formatted_as_a_negative_date() {
    let message = Error::ProviderBackoff(u64::MAX).to_string();
    assert!(message.contains(&u64::MAX.to_string()));
}

#[test]
fn one_off_continuation_survives_restart_and_waits_for_combined_deadlines() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 1,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let id = subscribe(&app, "PLresumeone");
    subscribe(&app, "PLresumetwo");
    media.set_playlist("PLresumeone", &[A], true);
    assert!(
        app.sync(Some(id))
            .unwrap()
            .message
            .contains("budget is used up")
    );
    let pending = app.snapshot().unwrap().continuations;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].source_id, Some(id));
    drop(app);
    let restarted = make_app();
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.continuations[0].retry_at = 0;
        state.cooldown_until = u64::MAX;
        state.request_times.clear();
    }
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 0;
        state.request_times.push(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        );
    }
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    store.0.lock().unwrap().request_times.clear();
    let job = restarted.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.source_id, Some(id));
    assert!(job.message.contains("budget is used up"));
}

#[test]
fn resumed_ordinary_failure_does_not_create_recurring_retries() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 10,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLmissingresume");
    store
        .0
        .lock()
        .unwrap()
        .continuations
        .push(music_sync_app::model::Continuation {
            source_id: Some(id),
            retry_at: 0,
        });
    let job = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.status, "partial");
    assert!(app.snapshot().unwrap().continuations.is_empty());
    assert!(app.run_scheduled_if_due().unwrap().is_none());
}

#[test]
fn continuation_waits_for_a_batch_and_takes_priority_over_recurring_schedule() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 4,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLbatchresume");
    app.set_schedule(true, 60, None).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    {
        let mut state = store.0.lock().unwrap();
        state.request_times = vec![now, now];
        state
            .continuations
            .push(music_sync_app::model::Continuation {
                source_id: Some(id),
                retry_at: 0,
            });
        state.schedule.as_mut().unwrap().next_run_at = Some("2000-01-01T00:00:00+00:00".into());
    }
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    store.0.lock().unwrap().request_times.pop();
    let job = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.source_id, Some(id));
    assert!(app.snapshot().unwrap().continuations.is_empty());
    assert!(app.run_scheduled_if_due().unwrap().is_some());
}

#[test]
fn unavailable_track_does_not_spend_budget_again_during_continuation() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 4,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let id = subscribe(&app, "PLunavailresume");
    media.set_playlist("PLunavailresume", &[A, B], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    let paused = app.sync(Some(id)).unwrap();
    assert_eq!((paused.status.as_str(), paused.current), ("cooldown", 0));
    assert!(paused.message.contains("Continues at"));
    assert!(app.snapshot().unwrap().unavailable_during_resume[&id].contains(A));

    drop(app);
    {
        let mut state = store.0.lock().unwrap();
        state.request_times.clear();
        state.continuations[0].retry_at = 0;
    }
    let app = make_app();
    let resumed = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(resumed.status, "unavailable");
    assert_eq!(*media.downloaded.lock().unwrap(), [B]);
    let state = app.snapshot().unwrap();
    assert_eq!(state.request_times.len(), 3);
    assert!(!state.unavailable_during_resume.contains_key(&id));

    store.0.lock().unwrap().request_times.clear();
    media.inspected.lock().unwrap().remove(A);
    // A fresh run leaves the unavailable track alone until its re-check is due.
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    assert_eq!(app.snapshot().unwrap().request_times.len(), 1);
    store
        .0
        .lock()
        .unwrap()
        .unavailable_tracks
        .get_mut(A)
        .unwrap()
        .next_check = 0;
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert_eq!(*media.downloaded.lock().unwrap(), [B, A]);
    assert!(app.snapshot().unwrap().unavailable_tracks.is_empty());
}

#[test]
fn a_download_reusing_its_inspection_spends_no_budget_but_honours_throttling() {
    let media = Arc::new(Library::default());
    *media.reuses_inspection.lock().unwrap() = true;
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 3,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLfollowup");
    media.set_playlist("PLfollowup", &[A, B], true);
    // One playlist read and two inspections fit the budget; the downloads cost nothing.
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert_eq!(*media.downloaded.lock().unwrap(), [A, B]);
    assert_eq!(app.snapshot().unwrap().request_times.len(), 3);

    store.0.lock().unwrap().request_times.clear();
    media.set_playlist("PLfollowup", &[A, B, C], true);
    media
        .download_failures
        .lock()
        .unwrap()
        .insert(C.into(), Error::Throttled);
    let paused = app.sync(Some(id)).unwrap();
    assert_eq!(paused.status, "cooldown");
    assert!(app.snapshot().unwrap().cooldown_until > 0);
}

fn browsing_app(media: &Arc<Library>, store: &Arc<InMemory>, budget: usize) -> App {
    *media.browses.lock().unwrap() = true;
    App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: budget,
            cooldown: Duration::from_secs(60),
        },
    )
}

#[test]
fn web_api_reads_spend_no_budget_and_failures_fall_back_to_the_downloader() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = browsing_app(&media, &store, 3);
    let id = subscribe(&app, "PLbrowse");
    media.set_playlist("PLbrowse", &[A, B], true);
    // Only the two downloads count.
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert_eq!(*media.browse_calls.lock().unwrap(), ["PLbrowse", A, B]);
    assert!(media.inspect_calls.lock().unwrap().is_empty());
    assert_eq!(app.snapshot().unwrap().request_times.len(), 2);

    // A failed web read costs one counted downloader read instead.
    store.0.lock().unwrap().request_times.clear();
    media.set_playlist("PLbrowse", &[A, B, C], true);
    media.browse_failures.lock().unwrap().extend([
        ("PLbrowse".to_owned(), Error::Incomplete),
        (C.to_owned(), Error::Tool),
    ]);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert_eq!(*media.inspect_calls.lock().unwrap(), [C]);
    assert_eq!(*media.downloaded.lock().unwrap(), [A, B, C]);
    // The playlist read, the inspection and the download.
    assert_eq!(app.snapshot().unwrap().request_times.len(), 3);
}

#[test]
fn a_throttled_web_read_starts_a_cooldown_instead_of_falling_back() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = browsing_app(&media, &store, 10);
    let id = subscribe(&app, "PLthrottled");
    media.set_playlist("PLthrottled", &[A], true);
    media
        .browse_failures
        .lock()
        .unwrap()
        .insert(A.into(), Error::Throttled);
    let paused = app.sync(Some(id)).unwrap();
    assert_eq!(paused.status, "cooldown");
    assert!(app.snapshot().unwrap().cooldown_until > 0);
    assert!(media.inspect_calls.lock().unwrap().is_empty());
    assert!(media.downloaded.lock().unwrap().is_empty());
    // The cooldown holds back the web API as well.
    let before = media.browse_calls.lock().unwrap().len();
    assert!(
        app.sync(Some(id))
            .unwrap()
            .message
            .contains("YouTube asked to wait")
    );
    assert_eq!(media.browse_calls.lock().unwrap().len(), before);
}

#[test]
fn a_track_found_unavailable_is_rechecked_by_the_downloader() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = browsing_app(&media, &store, 50);
    let id = subscribe(&app, "PLgone");
    media.set_playlist("PLgone", &[A], true);
    media
        .browse_failures
        .lock()
        .unwrap()
        .insert(A.into(), Error::Unavailable);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    app.sync(Some(id)).unwrap();
    assert!(app.snapshot().unwrap().unavailable_tracks.contains_key(A));
    assert_eq!(*media.inspect_calls.lock().unwrap(), [A]);

    store
        .0
        .lock()
        .unwrap()
        .unavailable_tracks
        .get_mut(A)
        .unwrap()
        .next_check = 0;
    media.browse_failures.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(*media.browse_calls.lock().unwrap(), ["PLgone", A, "PLgone"]);
    assert_eq!(*media.inspect_calls.lock().unwrap(), [A, A]);
}
