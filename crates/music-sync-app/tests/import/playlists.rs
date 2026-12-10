//! Imported playlists and the playlist files kept for Navidrome.

use std::collections::BTreeMap;

use music_sync_app::{
    model::{ImportScan, PlaylistItem, Recording},
    ports::Error,
};
use music_sync_core::{Kind, Metadata};

use super::support::{A, B, C, audio, file, fixture, playlist, print};

#[test]
fn every_playlist_is_kept_as_a_file_for_navidrome_and_follows_each_change() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
        ],
        playlists: vec![playlist(
            "/srv/music/_playlists/road trip.m3u8",
            "Girly/pop",
            1,
            vec![
                file("/srv/music/a [youtube-cTpvirQ-hPA].m4a"),
                file("/srv/music/b [youtube-eOA5-AsRKC0].m4a"),
            ],
        )],
        ..ImportScan::default()
    });
    f.app.scan_incoming().unwrap();
    let written = |name: &str| f.files.playlists.lock().unwrap().get(name).cloned();
    let a = format!("../Tracks/{A}.aac");
    let b = format!("../Tracks/{B}.aac");
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{a}\n{b}\n")
    );

    // An edit saved in Music Sync rewrites the file at once.
    let id = *f.state().sources.keys().next().unwrap();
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
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "A",
        )],
        playlists: vec![playlist(
            "/srv/music/_playlists/road trip.m3u8",
            "Road trip",
            1,
            vec![file("/srv/music/a [youtube-cTpvirQ-hPA].m4a")],
        )],
        ..ImportScan::default()
    });
    *f.files.fail_playlists.lock().unwrap() = true;
    f.app.scan_incoming().unwrap();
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
    let id = *f.state().sources.keys().next().unwrap();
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
fn playlists_become_local_playlists_unless_a_youtube_source_has_their_name() {
    let f = fixture();
    let youtube = f
        .app
        .add_source(
            Kind::Playlist,
            "https://music.youtube.com/playlist?list=PLdjmix",
            Some("DJ Mix".into()),
        )
        .unwrap();
    let a = "/srv/music/x/a [youtube-cTpvirQ-hPA].m4a";
    let a_copy = "/srv/music/y/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/x/b.opus";
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert(b.into(), print(9));
    f.scan(ImportScan {
        files: vec![
            audio(a, "aac", 128, 200, Some(A), "A"),
            audio(a_copy, "aac", 128, 200, Some(A), "A"),
            audio(b, "opus", 160, 210, None, "B"),
        ],
        playlists: vec![
            playlist(
                "/srv/music/_playlists/DJ-Mix.m3u",
                "DJ-Mix",
                5,
                vec![file(a)],
            ),
            playlist(
                "/srv/music/_playlists/road trip.m3u8",
                "road trip",
                5,
                vec![
                    file(a),
                    file(b),
                    file(a_copy),
                    PlaylistItem::Video(C.into()),
                    PlaylistItem::Missing("/old/machine/gone.mp3".into()),
                ],
            ),
            playlist(
                "/srv/music/_playlists.bak/road trip.m3u8",
                "road trip",
                1,
                vec![file(a)],
            ),
            playlist(
                "/srv/music/_playlists/empty.m3u",
                "empty",
                5,
                vec![PlaylistItem::Missing("x".into())],
            ),
        ],
        ..ImportScan::default()
    });
    let report = f.app.scan_incoming().unwrap();
    let actions: BTreeMap<_, _> = report
        .playlists
        .iter()
        .map(|list| {
            (
                list.name.as_str(),
                (list.action.clone(), list.matched, list.missing),
            )
        })
        .collect();
    assert_eq!(
        actions["DJ-Mix"].0,
        format!("Matches YouTube source #{}; left unchanged", youtube.id)
    );
    assert_eq!(actions["road trip"].1, 4);
    assert_eq!(actions["road trip"].2, 1);
    assert_eq!(actions["empty"].0, "No tracks could be matched; skipped");
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.path == "/srv/music/_playlists.bak/road trip.m3u8")
    );

    let state = f.state();
    let local = state
        .sources
        .values()
        .find(|s| s.kind == Kind::Local)
        .unwrap();
    assert_eq!(local.name.as_deref(), Some("road trip"));
    let tracks: Vec<_> = local
        .effective
        .iter()
        .map(|e| e.track_id.as_str())
        .collect();
    let b_id = state
        .assets
        .keys()
        .find(|id| id.starts_with("local-"))
        .unwrap();
    assert_eq!(tracks, [A, b_id.as_str(), A, C]);
    assert_ne!(local.effective[0].id, local.effective[2].id);
    assert!(state.sources[&youtube.id].upstream.is_empty());
    assert_eq!(state.sources.len(), 2);
}

#[test]
fn importing_a_playlist_again_updates_it_and_keeps_edits() {
    let f = fixture();
    let a = "/srv/music/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/b [youtube-eOA5-AsRKC0].m4a";
    let files = vec![
        audio(a, "aac", 128, 200, Some(A), "A"),
        audio(b, "aac", 128, 200, Some(B), "B"),
    ];
    f.scan(ImportScan {
        files: files.clone(),
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            1,
            vec![file(a), file(b)],
        )],
        ..ImportScan::default()
    });
    f.app.scan_incoming().unwrap();
    let id = *f.state().sources.keys().next().unwrap();
    let first = f.state().sources[&id].upstream.clone();
    // The owner hides B locally; a later import adds C and keeps A's occurrence.
    f.app.edit_playlist(id, &[A.into()]).unwrap();
    f.scan(ImportScan {
        files,
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            2,
            vec![file(a), file(b), PlaylistItem::Video(C.into())],
        )],
        ..ImportScan::default()
    });
    let report = f.app.scan_incoming().unwrap();
    assert_eq!(
        report.playlists[0].action,
        format!("Updates local playlist #{id}")
    );
    let source = &f.state().sources[&id];
    assert_eq!(source.upstream[0].id, first[0].id);
    let effective: Vec<_> = source
        .effective
        .iter()
        .map(|e| e.track_id.as_str())
        .collect();
    assert_eq!(effective, [A, C]);
}

#[test]
fn local_playlists_sync_without_youtube_and_download_only_missing_video_ids() {
    let f = fixture();
    let a = "/srv/music/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/b.opus";
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert(b.into(), print(4));
    f.scan(ImportScan {
        files: vec![
            audio(a, "aac", 128, 200, Some(A), "A"),
            audio(b, "opus", 160, 210, None, "B"),
        ],
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            1,
            vec![file(a), file(b), PlaylistItem::Video(C.into())],
        )],
        ..ImportScan::default()
    });
    f.app.scan_incoming().unwrap();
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
    let local_id = f
        .state()
        .assets
        .keys()
        .find(|id| id.starts_with("local-"))
        .unwrap()
        .clone();
    let id = *f.state().sources.keys().next().unwrap();
    f.app
        .edit_playlist(id, &[local_id.clone(), A.into()])
        .unwrap();
    let tracks: Vec<_> = f.state().sources[&id]
        .effective
        .iter()
        .map(|e| e.track_id.clone())
        .collect();
    assert_eq!(tracks, [local_id, A.to_owned()]);
}

#[test]
fn an_older_copy_of_a_playlist_leaves_the_folder_with_the_newer_one() {
    let f = fixture();
    let a = "/srv/music/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/b [youtube-eOA5-AsRKC0].m4a";
    f.scan(ImportScan {
        files: vec![
            audio(a, "aac", 128, 200, Some(A), "A"),
            audio(b, "aac", 128, 200, Some(B), "B"),
        ],
        playlists: vec![
            playlist(
                "/srv/music/backup/Road Trip.m3u",
                "Road Trip",
                1,
                vec![file(a)],
            ),
            playlist(
                "/srv/music/Road Trip.m3u",
                "Road Trip",
                2,
                vec![file(a), file(b)],
            ),
        ],
        ..ImportScan::default()
    });
    let report = f.app.scan_incoming().unwrap();
    assert_eq!(report.playlists.len(), 1);
    assert!(
        report.problems[0]
            .reason
            .starts_with("Older copy of playlist Road Trip")
    );
    let taken = f.files.taken.lock().unwrap().clone();
    for path in [
        "/srv/music/backup/Road Trip.m3u",
        "/srv/music/Road Trip.m3u",
    ] {
        assert!(
            taken
                .iter()
                .any(|p| p.as_path() == std::path::Path::new(path)),
            "{path}"
        );
    }
    // A later pass finds nothing left that could undo the newer copy.
    let source = *f.state().sources.keys().next().unwrap();
    f.app.scan_incoming().unwrap();
    assert_eq!(f.state().sources[&source].effective.len(), 2);
}
