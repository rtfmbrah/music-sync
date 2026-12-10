//! What the activity view learns about single tracks.

use std::sync::Arc;

use music_sync_app::{model::TrackNote, ports::Error};

use super::support::{A, B, Library, app, subscribe};

fn notes(job: &music_sync_app::model::Job, kind: &str) -> Vec<TrackNote> {
    job.steps
        .iter()
        .filter(|step| step.kind == kind)
        .flat_map(|step| step.tracks.clone())
        .collect()
}

#[test]
fn a_sync_notes_what_happened_to_each_track() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(B.to_owned(), Err(Error::Unavailable));
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLnotes");
    media.set_playlist("PLnotes", &[A, B], true);
    let job = app.sync(Some(id)).unwrap();
    let source = notes(&job, "source");
    assert_eq!(source[0].track_id, A);
    assert_eq!(source[0].artist.as_deref(), Some("Fixture artist"));
    assert_eq!(source[0].title.as_deref(), Some(A));
    assert_eq!(
        (source[0].outcome.as_str(), source[0].detail.as_str()),
        ("done", "Added to the library")
    );
    assert_eq!(source[1].track_id, B);
    // Before a download, the playlist's own listing names the track.
    assert_eq!(source[1].title.as_deref(), Some("Track bbbbbbbbbbb"));
    assert_eq!(source[1].outcome, "problem");
    // Library steps note their result per track too.
    let lyrics = notes(&job, "lyrics");
    assert!(
        lyrics
            .iter()
            .any(|note| note.track_id == A && note.detail == "No lyrics found"),
        "{lyrics:?}"
    );

    // A track already in the library is not noted again.
    let again = app.sync(Some(id)).unwrap();
    assert!(
        notes(&again, "source")
            .iter()
            .all(|note| note.track_id != A)
    );
}

#[test]
fn only_recent_jobs_keep_their_track_notes() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLkeep");
    media.set_playlist("PLkeep", &[A], true);
    let first = app.sync(Some(id)).unwrap();
    assert!(!notes(&first, "source").is_empty());
    for _ in 0..5 {
        app.sync(Some(id)).unwrap();
    }
    let jobs = app.snapshot().unwrap().jobs;
    assert!(jobs[0].steps.iter().all(|step| step.tracks.is_empty()));
}
