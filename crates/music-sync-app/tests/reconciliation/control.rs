//! The owner pauses, resumes and stops a running sync, and leaves sources out of the schedule.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use music_sync_app::{model::JobAction, ports::Error};

use super::support::{A, B, C, InMemory, Library, app, app_with, subscribe};

fn running_job(app: &music_sync_app::App) -> u64 {
    app.snapshot().unwrap().jobs.last().unwrap().id
}

#[test]
fn a_stopped_sync_ends_after_the_current_track_and_does_not_come_back() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLstop");
    media.set_playlist("PLstop", &[A, B, C], true);
    let owner = app.clone();
    *media.during_download.lock().unwrap() = Some(Box::new(move || {
        owner
            .control_job(running_job(&owner), JobAction::Stop)
            .unwrap();
    }));
    let job = app.sync(None).unwrap();
    assert_eq!(job.status, "stopped");
    let state = app.snapshot().unwrap();
    // The track that was downloading is kept; the rest wait for the next sync.
    assert!(state.assets.contains_key(A));
    assert!(!state.assets.contains_key(B) && !state.assets.contains_key(C));
    assert!(state.continuations.is_empty());
    assert!(state.job_control.is_none());
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    // A finished job takes no more requests.
    assert!(matches!(
        app.control_job(job.id, JobAction::Pause),
        Err(Error::Conflict)
    ));
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert!(app.snapshot().unwrap().assets.contains_key(C));
}

#[test]
fn a_paused_sync_waits_while_the_owner_edits_and_goes_on_when_resumed() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLpause");
    media.set_playlist("PLpause", &[A, B], true);
    let owner = app.clone();
    *media.during_download.lock().unwrap() = Some(Box::new(move || {
        let job = running_job(&owner);
        owner.control_job(job, JobAction::Pause).unwrap();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while owner.snapshot().unwrap().jobs.last().unwrap().status != "paused" {
                assert!(Instant::now() < deadline, "the job never paused");
                std::thread::sleep(Duration::from_millis(20));
            }
            // The paused job leaves the state free for edits.
            owner.edit_playlist(id, &[B.into(), A.into()]).unwrap();
            owner.control_job(job, JobAction::Resume).unwrap();
        });
    }));
    let job = app.sync(None).unwrap();
    assert_eq!(job.status, "complete");
    let state = app.snapshot().unwrap();
    assert!(state.assets.contains_key(A) && state.assets.contains_key(B));
    let order: Vec<_> = state.sources[&id]
        .effective
        .iter()
        .map(|entry| entry.track_id.as_str())
        .collect();
    assert_eq!(order, [B, A]);
}

#[test]
fn the_schedule_leaves_out_sources_synced_by_hand() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = app_with(store.clone(), media.clone(), None);
    let scheduled = subscribe(&app, "PLscheduled");
    let by_hand = subscribe(&app, "PLbyhand");
    media.set_playlist("PLscheduled", &[A], true);
    media.set_playlist("PLbyhand", &[B], true);
    assert!(app.set_manual_only(by_hand, true).unwrap().manual_only);
    app.set_schedule(true, 60, None).unwrap();
    store
        .0
        .lock()
        .unwrap()
        .schedule
        .as_mut()
        .unwrap()
        .next_run_at = Some("2000-01-01T00:00:00+00:00".into());
    let job = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.status, "complete");
    let state = app.snapshot().unwrap();
    assert!(state.assets.contains_key(A));
    assert!(!state.assets.contains_key(B));
    assert!(state.sources[&scheduled].has_snapshot && !state.sources[&by_hand].has_snapshot);
    // By hand, all sources still sync.
    app.sync(None).unwrap();
    assert!(app.snapshot().unwrap().assets.contains_key(B));
    assert!(matches!(
        app.set_manual_only(999, true),
        Err(Error::NotFound)
    ));
}
