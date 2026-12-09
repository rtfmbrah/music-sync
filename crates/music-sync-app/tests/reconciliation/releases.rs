//! Covers, releases and lyrics added after the downloads.

use std::{sync::Arc, time::Duration};

use music_sync_app::{
    App, Pacing,
    model::{Artwork, Asset},
    ports::Error,
};

use super::support::{
    A, B, C, IgnoreEvents, InMemory, Library, NoFiles, path_for, released, subscribe,
};

#[test]
fn downloads_get_a_cover_at_once_and_failed_lookups_are_retried_by_a_later_sync() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLcovers");
    media.set_playlist("PLcovers", &[A, B, C], true);
    media.artwork_failures.lock().unwrap().insert(B.into());
    media.thumbnail_only.lock().unwrap().insert(C.into());
    app.sync(Some(id)).unwrap();
    let artwork = |track: &str| store.0.lock().unwrap().assets[track].artwork;
    // A fresh download still knows it is YouTube Music album audio.
    assert_eq!(artwork(A), Some(Artwork::Youtube));
    assert_eq!(artwork(B), None);
    assert_eq!(artwork(C), Some(Artwork::Thumbnail));

    media.artwork_failures.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(artwork(B), Some(Artwork::Deezer));
    app.sync(Some(id)).unwrap();
    // A once; B at download, in the same run's catch-up and once more after the failure.
    // C's thumbnail waits for its re-check.
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [
            (path_for(A), true, false),
            (path_for(B), true, false),
            (path_for(C), true, false),
            (path_for(B), false, false),
            (path_for(B), false, false),
        ]
    );

    // After the re-check interval a release cover may replace the thumbnail.
    media.thumbnail_only.lock().unwrap().clear();
    {
        let mut state = store.0.lock().unwrap();
        let asset = state.assets.get_mut(C).unwrap();
        asset.artwork_checked = asset.artwork_checked.map(|time| time - Artwork::RECHECK);
    }
    app.sync(Some(id)).unwrap();
    assert_eq!(artwork(C), Some(Artwork::Deezer));
    assert_eq!(
        media.artwork_calls.lock().unwrap().last(),
        Some(&(path_for(C), false, true))
    );
}

#[test]
fn a_single_moves_to_its_ep_once_the_catalogue_answers() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let single = |id: &str, title: &str| {
        let mut recording = released(id, title);
        recording.metadata.album = Some(format!("{title} - Single"));
        recording
    };
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Ok(single(A, "To the Hellfire")));
    media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Ok(single(C, "Only a single")));
    let id = subscribe(&app, "PLsingles");
    media.set_playlist("PLsingles", &[A, B, C], true);
    *media.collection_down.lock().unwrap() = true;
    app.sync(Some(id)).unwrap();
    let album = |track: &str| store.0.lock().unwrap().assets[track].metadata.album.clone();
    // The catalogue could not be asked, so the single stays until a later sync.
    assert_eq!(album(A).as_deref(), Some("To the Hellfire - Single"));

    *media.collection_down.lock().unwrap() = false;
    media.artwork_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        album(A).as_deref(),
        Some("...And I Return To Nothingness - EP")
    );
    assert_eq!(album(B).as_deref(), Some("Fixture album"));
    assert_eq!(album(C).as_deref(), Some("Only a single - Single"));
    // Singles, and B for its genre, are looked up only until the catalogue answered; while
    // it is out of reach, a sync stops at the first failed lookup.
    assert_eq!(
        media.collection_calls.lock().unwrap().clone(),
        ["To the Hellfire", "To the Hellfire", B, "Only a single"]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[A].metadata.genre.as_deref(),
        Some("Metal")
    );
    assert_eq!(
        media.retagged.lock().unwrap().clone(),
        [(
            path_for(A),
            Some("...And I Return To Nothingness - EP".to_owned())
        )]
    );
    // The single's cover gives way to the EP's.
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [(path_for(A), false, true)]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[A].artwork,
        Some(Artwork::Deezer)
    );

    // A wrong move is undone by reading the tags again: the stricter catalogue answer now
    // keeps the song as a title track, and the cover follows the restored album.
    media
        .title_tracks
        .lock()
        .unwrap()
        .insert("To the Hellfire".into());
    assert_eq!(app.refresh_tags("local-abc"), Err(Error::Invalid));
    app.refresh_tags(A).unwrap();
    media.artwork_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(album(A).as_deref(), Some("To the Hellfire - Single"));
    assert_eq!(
        media
            .collection_calls
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("To the Hellfire")
    );
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [(path_for(A), true, true)]
    );
    assert_eq!(
        media.retagged.lock().unwrap().last(),
        Some(&(path_for(A), Some("To the Hellfire - Single".to_owned())))
    );

    // A stricter rule checks the tracks still on a single again, without asking YouTube.
    store
        .0
        .lock()
        .unwrap()
        .assets
        .get_mut(C)
        .unwrap()
        .release_rule = Asset::RELEASE_RULE - 1;
    media.collection_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        media.collection_calls.lock().unwrap().clone(),
        ["Only a single"]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[C].release_rule,
        Asset::RELEASE_RULE
    );
}

#[test]
fn tracks_without_album_get_their_release_and_lyrics_come_later() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let video = |id: &str, title: &str| {
        let mut recording = released(id, title);
        recording.album_audio = false;
        recording.metadata.album = None;
        recording
    };
    for (id, title) in [(A, "Loose video"), (B, "Sung song"), (C, "Quiet song")] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(id.into(), Ok(video(id, title)));
    }
    let id = subscribe(&app, "PLvideos");
    media.set_playlist("PLvideos", &[A, B, C], true);
    *media.lyrics_down.lock().unwrap() = true;
    app.sync(Some(id)).unwrap();
    let asset = |track: &str| store.0.lock().unwrap().assets[track].clone();
    // The video found its release, genre and the release's cover.
    assert_eq!(asset(A).metadata.album.as_deref(), Some("Found album"));
    assert_eq!(asset(A).metadata.genre.as_deref(), Some("Electro"));
    assert_eq!(
        media.artwork_calls.lock().unwrap().last(),
        Some(&(path_for(A), false, true))
    );
    // An unreleased video keeps no album.
    assert_eq!(asset(C).metadata.album, None);
    // LRCLIB could not be asked: the step stops at the first failure and marks nothing,
    // so the next sync asks again.
    assert_eq!(media.lyrics_calls.lock().unwrap().len(), 1);
    assert!(asset(B).lyrics_checked.is_none());
    // The job records its steps for the activity view: the source, then the library steps.
    let steps = store.0.lock().unwrap().jobs.last().unwrap().steps.clone();
    let outline: Vec<_> = steps
        .iter()
        .map(|step| (step.kind.as_str(), step.outcome.as_str()))
        .collect();
    assert_eq!(outline.first(), Some(&("source", "done")));
    assert_eq!(steps[0].source_id, Some(id));
    assert_eq!(steps[0].summary, "3 new tracks");
    assert!(outline.contains(&("releases", "done")));
    assert_eq!(outline.last(), Some(&("lyrics", "waiting")));
    assert!(steps.iter().all(|step| step.finished_at.is_some()));

    *media.lyrics_down.lock().unwrap() = false;
    media.lyrics_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        asset(B).metadata.lyrics.as_deref(),
        Some("[00:01.00] La la")
    );
    assert_eq!(
        media.lyrics_calls.lock().unwrap().clone(),
        ["Loose video", "Sung song", "Quiet song"]
    );

    // A song without lyrics is asked again after a month; owner lyrics are never replaced.
    {
        let mut state = store.0.lock().unwrap();
        let quiet = state.assets.get_mut(C).unwrap();
        quiet.lyrics_checked = quiet
            .lyrics_checked
            .map(|time| time - Asset::LYRICS_RECHECK);
        let loose = state.assets.get_mut(A).unwrap();
        loose.lyrics_checked = Some(0);
        loose.edits = Some(music_sync_core::MetadataEdit {
            lyrics: Some(String::new()),
            ..Default::default()
        });
    }
    media.lyrics_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(media.lyrics_calls.lock().unwrap().clone(), ["Quiet song"]);
}
