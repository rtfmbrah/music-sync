//! Covers the owner chooses for playlists and tracks.

use std::sync::Arc;

use music_sync_app::{model::Artwork, ports::Error};
use music_sync_core::Kind;

use super::support::{A, B, FixtureTarget, Library, app, path_for, subscribe};

#[test]
fn a_chosen_playlist_cover_replaces_the_published_one_until_reset() {
    let media = Arc::new(Library::default());
    let target = Arc::new(FixtureTarget::default());
    target
        .available
        .lock()
        .unwrap()
        .extend([A.to_owned(), B.to_owned()]);
    let app = app(media.clone(), Some(target.clone()));
    let id = subscribe(&app, "PLchosen");
    media.set_playlist("PLchosen", &[A, B], true);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    // Without a cover of its own the playlist shows a collage, and Navidrome gets nothing.
    assert_eq!(app.cover(id), Err(Error::NotFound));
    assert!(target.covers.lock().unwrap().is_empty());

    assert_eq!(app.set_source_cover(id, b""), Err(Error::Invalid));
    app.set_source_cover(id, b"first").unwrap();
    assert_eq!(app.cover(id).unwrap(), b"first");
    *target.custom_cover.lock().unwrap() = Some(false);
    app.sync(Some(id)).unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(*target.covers.lock().unwrap(), [b"first".to_vec()]);

    // A second choice replaces the cover the first sync published.
    app.set_source_cover(id, b"second").unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        *target.covers.lock().unwrap(),
        [b"first".to_vec(), b"second".to_vec()]
    );
    let version = app.snapshot().unwrap().sources[&id].cover_version;

    app.reset_source_cover(id).unwrap();
    let source = app.snapshot().unwrap().sources[&id].clone();
    assert!(!source.own_cover);
    assert!(source.cover_version > version);
    assert_eq!(app.cover(id), Err(Error::NotFound));
    assert!(media.own_covers.lock().unwrap().is_empty());
    // With no cover from YouTube there is nothing to publish in its place.
    app.sync(Some(id)).unwrap();
    assert_eq!(target.covers.lock().unwrap().len(), 2);
}

#[test]
fn a_cover_set_in_navidrome_stays() {
    let media = Arc::new(Library::default());
    let target = Arc::new(FixtureTarget::default());
    target.available.lock().unwrap().insert(A.to_owned());
    *target.custom_cover.lock().unwrap() = Some(true);
    let app = app(media.clone(), Some(target.clone()));
    let id = subscribe(&app, "PLkept");
    media.set_playlist("PLkept", &[A], true);
    app.set_source_cover(id, b"chosen").unwrap();
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert!(target.covers.lock().unwrap().is_empty());
}

#[test]
fn a_chosen_track_cover_is_embedded_and_kept_by_later_syncs() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLtrack");
    media.set_playlist("PLtrack", &[A], true);
    app.sync(Some(id)).unwrap();
    let before = app.snapshot().unwrap().assets[A].artwork_checked;

    app.set_track_cover(A, b"cover").unwrap();
    assert_eq!(
        app.set_track_cover("missing-id", b"cover"),
        Err(Error::NotFound)
    );
    let asset = app.snapshot().unwrap().assets[A].clone();
    assert_eq!(asset.artwork, Some(Artwork::Own));
    assert!(asset.artwork_checked > before);
    assert_eq!(
        *media.embedded.lock().unwrap(),
        [(path_for(A), b"cover".to_vec())]
    );

    let calls = media.artwork_calls.lock().unwrap().len();
    app.sync(Some(id)).unwrap();
    assert_eq!(media.artwork_calls.lock().unwrap().len(), calls);
    assert_eq!(
        app.snapshot().unwrap().assets[A].artwork,
        Some(Artwork::Own)
    );
}

#[test]
fn a_single_track_source_has_no_playlist_cover() {
    let app = app(Arc::new(Library::default()), None);
    let id = app
        .add_source(
            Kind::Track,
            "https://music.youtube.com/watch?v=aaaaaaaaaaa",
            None,
        )
        .unwrap()
        .id;
    assert_eq!(app.set_source_cover(id, b"cover"), Err(Error::NotFound));
}

#[test]
fn a_playlist_shows_its_tracks_until_the_owner_picks_the_cover_from_youtube() {
    let media = Arc::new(Library::default());
    let target = Arc::new(FixtureTarget::default());
    target.available.lock().unwrap().insert(A.to_owned());
    *target.custom_cover.lock().unwrap() = Some(false);
    let app = app(media.clone(), Some(target.clone()));
    let id = subscribe(&app, "PLstill");
    media.set_playlist("PLstill", &[A], true);
    media.set_playlist_cover(
        "PLstill",
        "https://i.ytimg.com/vi/aaaaaaaaaaa/hqdefault.jpg",
    );
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    // YouTube's cover is cached but mostly a video still, so the collage stays in front.
    let source = app.snapshot().unwrap().sources[&id].clone();
    assert!(source.cover_ready && !source.has_cover());
    assert_eq!(app.cover(id), Err(Error::NotFound));
    assert!(target.covers.lock().unwrap().is_empty());

    app.use_youtube_cover(id).unwrap();
    let image = b"image from https://i.ytimg.com/vi/aaaaaaaaaaa/hqdefault.jpg".to_vec();
    assert_eq!(app.cover(id).unwrap(), image);
    app.sync(Some(id)).unwrap();
    assert_eq!(*target.covers.lock().unwrap(), std::slice::from_ref(&image));

    // A chosen image wins; going back to the collage forgets both choices.
    app.set_source_cover(id, b"own").unwrap();
    assert_eq!(app.cover(id).unwrap(), b"own");
    app.reset_source_cover(id).unwrap();
    assert_eq!(app.cover(id), Err(Error::NotFound));
    app.use_youtube_cover(id).unwrap();
    assert_eq!(app.cover(id).unwrap(), image);
    assert!(media.own_covers.lock().unwrap().is_empty());
}

#[test]
fn only_a_playlist_with_a_cover_on_youtube_can_show_it() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLbare");
    media.set_playlist("PLbare", &[A], true);
    app.sync(Some(id)).unwrap();
    assert_eq!(app.use_youtube_cover(id), Err(Error::NotFound));
}
