//! Refreshing the tags of imported tracks.

use music_sync_app::{model::ImportScan, ports::Error};

use super::support::{A, B, C, audio, fixture, folder, provider, youtube_playlist};

#[test]
fn sync_refreshes_imported_tags_once_without_downloading() {
    let f = fixture();
    let mut with_lyrics = audio(
        "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
        "aac",
        128,
        200,
        Some(A),
        "a slop title",
    );
    with_lyrics.metadata.lyrics = Some("[00:01.00]imported line".into());
    f.scan(ImportScan {
        files: vec![
            with_lyrics,
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "b",
            ),
            audio(
                "/srv/music/c [youtube-dQw4w9WgXcQ].m4a",
                "aac",
                128,
                200,
                Some(C),
                "c",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    youtube_playlist(&f, &[A, B, C]);
    {
        let mut inspected = f.media.inspected.lock().unwrap();
        inspected.insert(A.into(), Ok(provider(A, "Clean title", None)));
        inspected.insert(
            B.into(),
            Ok(provider(B, "B title", Some("provider lyrics"))),
        );
        inspected.insert(C.into(), Err(Error::Temporary));
    }
    f.app.sync(None).unwrap();
    assert!(f.media.downloads.lock().unwrap().is_empty());
    let state = f.state();
    let a = &state.assets[A];
    assert_eq!(a.metadata.title, "Clean title");
    assert_eq!(
        a.metadata.lyrics.as_deref(),
        Some("[00:01.00]imported line")
    );
    assert_eq!(a.metadata.duration_secs, Some(200));
    assert!(!a.refresh_pending && !a.retag_pending);
    assert_eq!(
        state.assets[B].metadata.lyrics.as_deref(),
        Some("provider lyrics")
    );
    // A transient failure keeps the request for the next sync.
    assert!(state.assets[C].refresh_pending);
    assert_eq!(f.media.retagged.lock().unwrap().len(), 2);

    f.media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Err(Error::Unavailable));
    f.app.sync(None).unwrap();
    let calls = f.media.inspect_calls.lock().unwrap().clone();
    assert_eq!(calls, [A, B, C, C]);
    let state = f.state();
    assert!(!state.assets[C].refresh_pending);
    assert_eq!(state.assets[C].metadata.title, "c");
    f.app.sync(None).unwrap();
    assert_eq!(f.media.inspect_calls.lock().unwrap().len(), 4);
}

#[test]
fn a_metadata_refresh_keeps_owner_edits_and_pauses_on_the_budget() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "a",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    f.app
        .edit_metadata(
            A,
            &music_sync_core::MetadataEdit {
                artist: Some("Owner artist".into()),
                ..Default::default()
            },
        )
        .unwrap();
    youtube_playlist(&f, &[A]);
    f.media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Ok(provider(A, "Clean", None)));
    f.app.sync(None).unwrap();
    let retagged = f.media.retagged.lock().unwrap().last().unwrap().1.clone();
    assert_eq!(retagged.title, "Clean");
    assert_eq!(retagged.artist.as_deref(), Some("Owner artist"));
}
