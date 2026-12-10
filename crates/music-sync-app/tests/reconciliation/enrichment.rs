//! Lyrics from YouTube Music and `ReplayGain` tags, added after the downloads.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use music_sync_app::{model::Loudness, ports::Error};

use super::support::{A, B, C, InMemory, Library, app, app_with, path_for, released, subscribe};

fn library(titles: &[(&str, &str)]) -> Arc<Library> {
    let media = Arc::new(Library::default());
    for (id, title) in titles {
        media
            .inspected
            .lock()
            .unwrap()
            .insert((*id).into(), Ok(released(id, title)));
    }
    media
}

#[test]
fn youtube_music_fills_in_lyrics_lrclib_lacks_and_waits_when_busy() {
    let media = library(&[(A, "Quiet song"), (B, "Sung song"), (C, "Other quiet")]);
    media
        .video_lyrics
        .lock()
        .unwrap()
        .extend([(A.into(), Err(Error::Throttled))]);
    let store = Arc::new(InMemory::default());
    let app = app_with(store.clone(), media.clone(), None);
    let id = subscribe(&app, "PLlyrics");
    media.set_playlist("PLlyrics", &[A, B, C], true);
    app.sync(Some(id)).unwrap();
    let asset = |track: &str| app.snapshot().unwrap().assets[track].clone();
    // LRCLIB had B. YouTube Music was busy for A, so C was not asked either: both come
    // back after a day, not after a month as when nothing was found.
    assert_eq!(*media.video_lyrics_calls.lock().unwrap(), [A]);
    assert_eq!(
        asset(B).metadata.lyrics.as_deref(),
        Some("[00:01.00] La la")
    );
    for track in [A, C] {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let checked = asset(track).lyrics_checked.unwrap();
        assert!(checked < now - 20 * 24 * 3600, "{track}");
        assert!(asset(track).metadata.lyrics.is_none());
    }

    // Once YouTube Music answers, it fills in what LRCLIB lacks.
    media.video_lyrics.lock().unwrap().extend([
        (A.into(), Ok(Some("[00:02.00]From the app".into()))),
        (C.into(), Ok(None)),
    ]);
    for track in [A, C] {
        store
            .0
            .lock()
            .unwrap()
            .assets
            .get_mut(track)
            .unwrap()
            .lyrics_checked = None;
    }
    app.sync(Some(id)).unwrap();
    assert_eq!(
        asset(A).metadata.lyrics.as_deref(),
        Some("[00:02.00]From the app")
    );
    assert!(asset(C).metadata.lyrics.is_none());
    let notes = app.snapshot().unwrap().jobs.last().unwrap().steps.clone();
    let lyrics = notes.iter().find(|step| step.kind == "lyrics").unwrap();
    assert!(
        lyrics
            .tracks
            .iter()
            .any(|note| note.track_id == A && note.detail == "Lyrics added from YouTube Music")
    );
}

#[test]
fn tracks_get_replaygain_tags_once_and_failures_come_back() {
    let media = library(&[(A, "Loud song"), (B, "Old format"), (C, "Silence")]);
    *media.measures.lock().unwrap() = true;
    media.untaggable.lock().unwrap().insert(path_for(B));
    media
        .loudness
        .lock()
        .unwrap()
        .extend([(path_for(C), Ok(None)), (path_for(A), Err(Error::Tool))]);
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLgain");
    media.set_playlist("PLgain", &[A, B, C], true);
    app.sync(Some(id)).unwrap();
    let asset = |track: &str| app.snapshot().unwrap().assets[track].clone();
    // A failed measurement is tried again; a format without tags and silence are done.
    assert!(!asset(A).loudness_checked);
    assert!(asset(B).loudness_checked && asset(B).loudness.is_none());
    assert!(asset(C).loudness_checked && asset(C).loudness.is_none());
    let job = app.snapshot().unwrap().jobs.last().unwrap().clone();
    let step = job
        .steps
        .iter()
        .find(|step| step.kind == "loudness")
        .unwrap();
    assert_eq!(step.outcome, "problem");

    media.loudness.lock().unwrap().remove(&path_for(A));
    app.sync(Some(id)).unwrap();
    assert_eq!(
        asset(A).loudness,
        Some(Loudness {
            integrated: -9.0,
            true_peak: 0.5
        })
    );
    assert_eq!(*media.gain_written.lock().unwrap(), [path_for(A)]);
    // Measured tracks are left alone by later syncs.
    app.sync(Some(id)).unwrap();
    assert_eq!(media.gain_written.lock().unwrap().len(), 1);
    assert!(
        !app.snapshot()
            .unwrap()
            .jobs
            .last()
            .unwrap()
            .steps
            .iter()
            .any(|step| step.kind == "loudness")
    );
}
