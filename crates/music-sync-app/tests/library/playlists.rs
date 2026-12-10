//! Local playlists and the playlist files kept for Navidrome.

use music_sync_app::{model::Recording, ports::Error};
use music_sync_core::Metadata;

use super::support::{A, B, C, audio, fixture, library_track, local_playlist};

#[test]
fn every_playlist_is_kept_as_a_file_for_navidrome_and_follows_each_change() {
    let f = fixture();
    library_track(&f, &audio("a.m4a", "aac", 128, 200, Some(A), "A"));
    library_track(&f, &audio("b.m4a", "aac", 128, 200, Some(B), "B"));
    let id = local_playlist(&f, "Girly/pop", &[A, B]);
    f.app.sync(None).unwrap();
    let written = |name: &str| f.files.playlists.lock().unwrap().get(name).cloned();
    let a = format!("../Tracks/{A}.aac");
    let b = format!("../Tracks/{B}.aac");
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{a}\n{b}\n")
    );

    // An edit saved in Music Sync rewrites the file at once.
    f.app
        .edit_playlist(id, &[B.into(), A.into(), B.into()])
        .unwrap();
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{b}\n{a}\n{b}\n")
    );

    // A track whose file is gone is left out until it is back.
    f.media
        .present
        .lock()
        .unwrap()
        .remove(&format!("Tracks/{A}.aac"));
    f.app.edit_playlist(id, &[B.into(), A.into()]).unwrap();
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{b}\n")
    );

    f.app.remove_source(id).unwrap();
    assert!(f.files.playlists.lock().unwrap().is_empty());
    assert!(f.state().playlist_files.is_empty());
}

#[test]
fn a_playlist_file_that_cannot_be_written_is_named_in_the_sync_log() {
    let f = fixture();
    library_track(&f, &audio("a.m4a", "aac", 128, 200, Some(A), "A"));
    let id = local_playlist(&f, "Road trip", &[A]);
    *f.files.fail_playlists.lock().unwrap() = true;
    f.app.edit_playlist(id, &[A.into()]).unwrap();
    assert!(f.state().playlist_files.is_empty());
    assert_eq!(
        *f.log.0.lock().unwrap(),
        vec![format!(
            "Playlist files could not be written: {}",
            Error::Storage
        )]
    );

    // The next change writes the file.
    *f.files.fail_playlists.lock().unwrap() = false;
    f.app.edit_playlist(id, &[A.into(), A.into()]).unwrap();
    assert!(
        f.files
            .playlists
            .lock()
            .unwrap()
            .contains_key("Road trip.m3u")
    );
}

#[test]
fn local_playlists_sync_without_youtube_and_download_only_missing_video_ids() {
    let f = fixture();
    library_track(&f, &audio("a.m4a", "aac", 128, 200, Some(A), "A"));
    let local = library_track(&f, &audio("b.opus", "opus", 160, 210, Some("local-b"), "B"));
    let id = local_playlist(&f, "Mix", &[A, &local, C]);
    f.media.inspected.lock().unwrap().insert(
        C.into(),
        Ok(Recording {
            id: C.into(),
            album_audio: true,
            metadata: Metadata {
                title: "C".into(),
                album: Some("Album".into()),
                ..Metadata::default()
            },
        }),
    );
    let job = f.app.sync(None).unwrap();
    assert_eq!(job.status, "complete", "{}", job.message);
    assert!(f.media.playlist_calls.lock().unwrap().is_empty());
    assert_eq!(*f.media.downloads.lock().unwrap(), vec![C.to_owned()]);
    f.app.edit_playlist(id, &[local.clone(), A.into()]).unwrap();
    let tracks: Vec<_> = f.state().sources[&id]
        .effective
        .iter()
        .map(|e| e.track_id.clone())
        .collect();
    assert_eq!(tracks, [local, A.to_owned()]);
}

#[test]
fn a_chosen_cover_lies_beside_the_playlist_file_for_navidrome() {
    let f = fixture();
    library_track(&f, &audio("a.m4a", "aac", 128, 200, Some(A), "A"));
    let id = local_playlist(&f, "Mix", &[A]);
    f.app.sync(None).unwrap();
    let covers = || f.files.covers.lock().unwrap().clone();
    // Without a chosen cover Navidrome tiles the covers of the tracks itself.
    assert!(covers().is_empty());

    f.app.set_source_cover(id, b"first").unwrap();
    assert_eq!(
        covers().get("Mix.m3u").map(Vec::as_slice),
        Some(&b"first"[..])
    );
    f.app.set_source_cover(id, b"second").unwrap();
    assert_eq!(
        covers().get("Mix.m3u").map(Vec::as_slice),
        Some(&b"second"[..])
    );

    f.app.reset_source_cover(id).unwrap();
    assert!(covers().is_empty());
    assert!(f.state().playlist_covers.is_empty());

    // A removed playlist takes its cover along.
    f.app.set_source_cover(id, b"third").unwrap();
    f.app.remove_source(id).unwrap();
    assert!(covers().is_empty());
}
