//! Importing audio files: copies, duplicates, dry runs and failures.

use std::path::{Path, PathBuf};

use music_sync_app::{
    model::{ImportScan, Problem},
    ports::Error,
};

use super::support::{A, B, C, audio, file, fixture, folder, playlist, print};

#[test]
fn copies_of_one_video_import_once_preferring_complete_opus() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/Daily/027 - Song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio(
                "/srv/music/DJ/027 - Song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio(
                "/srv/music/youtube/cTpvirQ-hPA.opus",
                "opus",
                160,
                200,
                Some(A),
                "",
            ),
            audio(
                "/srv/music/youtube/cTpvirQ-hPA.webm",
                "opus",
                160,
                140,
                Some(A),
                "",
            ),
            audio(
                "/srv/music/Daily/066 - Other [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                180,
                Some(B),
                "Other",
            ),
        ],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.audio_files, 5);
    assert_eq!(report.recordings, 2);
    assert_eq!(report.imported, 2);
    assert_eq!(report.duplicates, 2);
    assert_eq!(report.metadata_refresh, 2);
    assert_eq!(
        report.problems,
        vec![Problem {
            path: "/srv/music/youtube/cTpvirQ-hPA.webm".into(),
            reason: "Shorter than another copy; likely incomplete".into()
        }]
    );
    let imported = f.files.imported.lock().unwrap().clone();
    assert_eq!(imported.len(), 2);
    assert_eq!(
        imported[0].0,
        PathBuf::from("/srv/music/youtube/cTpvirQ-hPA.opus")
    );
    assert_eq!(imported[0].1, A);
    let state = f.state();
    let asset = &state.assets[A];
    assert!(asset.refresh_pending);
    assert_eq!(asset.path, format!("Tracks/{A}.opus"));
    // The opus copy had no title tag; another copy of the same video supplies it.
    assert_eq!(asset.metadata.title, "Song");
    assert_eq!(asset.metadata.duration_secs, Some(200));
    let job = state.jobs.last().unwrap();
    assert_eq!(job.status, "partial");
    assert_eq!(state.import_report, Some(report));
}

#[test]
fn equal_quality_copies_choose_the_same_file_every_time() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/b/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "X",
            ),
            audio(
                "/srv/music/a/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "X",
            ),
            audio(
                "/srv/music/c/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                96,
                200,
                Some(A),
                "X",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        f.files.imported.lock().unwrap()[0].0,
        PathBuf::from("/srv/music/a/x [youtube-cTpvirQ-hPA].m4a")
    );
}

#[test]
fn a_dry_run_reports_the_plan_without_changing_the_library() {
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
            audio("/srv/music/b.opus", "opus", 160, 210, None, "B"),
        ],
        playlists: vec![playlist(
            "/srv/music/_playlists/road trip.m3u8",
            "road trip",
            1,
            vec![
                file("/srv/music/a [youtube-cTpvirQ-hPA].m4a"),
                file("/srv/music/b.opus"),
            ],
        )],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/srv/music/b.opus".into(), print(3));
    let report = f.app.import_library(folder(), true).unwrap();
    assert!(report.dry_run);
    assert_eq!(
        (report.imported, report.recordings, report.without_id),
        (2, 2, 1)
    );
    assert_eq!(report.playlists[0].matched, 2);
    assert_eq!(report.playlists[0].action, "Creates a local playlist");
    assert!(f.files.imported.lock().unwrap().is_empty());
    let state = f.state();
    assert!(state.assets.is_empty() && state.sources.is_empty());
    assert_eq!(state.jobs.last().unwrap().status, "complete");
    assert!(
        state
            .jobs
            .last()
            .unwrap()
            .message
            .starts_with("Import plan")
    );
}

#[test]
fn a_dry_run_counts_copies_without_an_id_as_duplicates_like_the_real_run() {
    let f = fixture();
    let first = "/srv/music/peace/song.flac";
    let copy = "/srv/music/peace/copies/song (copy).flac";
    f.scan(ImportScan {
        files: vec![
            audio(first, "flac", 900, 200, None, "Song"),
            audio(copy, "flac", 900, 201, None, "Song"),
            audio(
                "/srv/music/silent.wav",
                "pcm_s16le",
                1411,
                30,
                None,
                "Silence",
            ),
        ],
        playlists: vec![playlist(
            "/srv/music/a.m3u",
            "a",
            1,
            vec![file(first), file(copy)],
        )],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(first.into(), print(5));
        prints.insert(copy.into(), print(5));
    }
    let plan = f.app.import_library(folder(), true).unwrap();
    let done = f.app.import_library(folder(), false).unwrap();
    for report in [&plan, &done] {
        assert_eq!(
            (report.recordings, report.imported, report.duplicates),
            (2, 2, 1)
        );
        assert_eq!(report.playlists[0].matched, 2);
        assert_eq!(
            report.problems,
            vec![Problem {
                path: "/srv/music/silent.wav".into(),
                reason: "No audio fingerprint; imported without a duplicate check".into()
            }]
        );
    }
    let state = f.state();
    let source = state.sources.values().next().unwrap();
    assert_eq!(source.upstream[0].track_id, source.upstream[1].track_id);
}

#[test]
fn copies_of_one_video_share_lyrics_and_tags_with_the_chosen_copy() {
    let f = fixture();
    let mut tagged = audio(
        "/srv/music/Daily/027 - Song [youtube-cTpvirQ-hPA].m4a",
        "aac",
        128,
        200,
        Some(A),
        "Song",
    );
    tagged.metadata.artist = Some("Singer".into());
    tagged.metadata.lyrics = Some("[00:01.00]First line".into());
    tagged.metadata.year = Some(1999);
    let mut best = audio(
        "/srv/music/youtube/cTpvirQ-hPA.opus",
        "opus",
        160,
        200,
        Some(A),
        "Own title",
    );
    best.metadata.artist = Some("Own artist".into());
    f.scan(ImportScan {
        files: vec![tagged, best],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let imported = f.files.imported.lock().unwrap().clone();
    assert_eq!(
        imported[0].0,
        PathBuf::from("/srv/music/youtube/cTpvirQ-hPA.opus")
    );
    let metadata = &imported[0].2;
    assert_eq!(metadata.title, "Own title");
    assert_eq!(metadata.artist.as_deref(), Some("Own artist"));
    assert_eq!(metadata.lyrics.as_deref(), Some("[00:01.00]First line"));
    assert_eq!(metadata.year, Some(1999));
    assert_eq!(f.state().assets[A].metadata, *metadata);
}

#[test]
fn importing_again_finds_everything_already_in_the_library() {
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
            audio("/srv/music/b.opus", "opus", 160, 210, None, "B"),
        ],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/srv/music/b.opus".into(), print(2));
    f.app.import_library(folder(), false).unwrap();
    let again = f.app.import_library(folder(), false).unwrap();
    assert_eq!(again.imported, 0);
    assert_eq!(again.already_in_library, 1);
    assert_eq!(again.duplicates, 2);
    assert_eq!(f.files.imported.lock().unwrap().len(), 2);
    assert_eq!(f.state().assets.len(), 2);
}

#[test]
fn a_track_whose_file_disappeared_is_imported_again_with_its_edits() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "Old",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    f.app
        .edit_metadata(
            A,
            &music_sync_core::MetadataEdit {
                title: Some("Owner title".into()),
                ..Default::default()
            },
        )
        .unwrap();
    f.files.present.lock().unwrap().clear();
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    let imported = f.files.imported.lock().unwrap();
    assert_eq!(imported.last().unwrap().2.title, "Owner title");
    assert!(f.state().assets[A].edits.is_some());
}

#[test]
fn files_without_an_id_merge_only_with_the_same_audio_length_and_version() {
    let f = fixture();
    let mut remix = audio(
        "/srv/music/song (Club Remix).mp3",
        "mp3",
        320,
        200,
        None,
        "Song (Club Remix)",
    );
    remix.metadata.duration_secs = Some(200);
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/id/song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio("/srv/music/copy1/song.mp3", "mp3", 192, 200, None, "Song"),
            audio("/srv/music/copy2/song.opus", "opus", 160, 201, None, "Song"),
            remix,
            audio("/srv/music/other.flac", "flac", 900, 300, None, "Other"),
            audio(
                "/srv/music/other-edit.flac",
                "flac",
                900,
                260,
                None,
                "Other",
            ),
        ],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(
            "/srv/music/id/song [youtube-cTpvirQ-hPA].m4a".into(),
            print(1),
        );
        prints.insert("/srv/music/copy1/song.mp3".into(), print(1));
        prints.insert("/srv/music/copy2/song.opus".into(), print(1));
        prints.insert("/srv/music/song (Club Remix).mp3".into(), print(1));
        prints.insert("/srv/music/other.flac".into(), print(3));
        prints.insert("/srv/music/other-edit.flac".into(), print(3));
    }
    let report = f.app.import_library(folder(), false).unwrap();
    // The ID copy, the remix, and both lengths of "Other" are distinct recordings.
    assert_eq!(report.recordings, 4);
    assert_eq!(report.imported, 4);
    assert_eq!(report.duplicates, 2);
    let state = f.state();
    assert_eq!(state.assets.len(), 4);
    let local: Vec<_> = state
        .assets
        .keys()
        .filter(|id| id.starts_with("local-"))
        .collect();
    assert_eq!(local.len(), 3);
    assert!(
        state
            .assets
            .values()
            .all(|asset| !asset.fingerprint.is_empty())
    );
    assert!(
        state
            .assets
            .values()
            .filter(|asset| asset.id.starts_with("local-"))
            .all(|asset| !asset.refresh_pending)
    );
}

#[test]
fn a_file_without_fingerprint_is_imported_and_reported() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio("/srv/music/a.ogg", "vorbis", 160, 100, None, "A")],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(
        report.problems[0].reason,
        "No audio fingerprint; imported without a duplicate check"
    );
}

#[test]
fn one_failing_file_does_not_stop_the_import_but_storage_errors_do() {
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
            audio("/srv/music/c.wma", "wmav2", 128, 200, Some(C), "C"),
        ],
        skipped: vec![Problem {
            path: "/srv/music/broken.mp3".into(),
            reason: "No audio stream".into(),
        }],
        ..ImportScan::default()
    });
    f.files
        .failures
        .lock()
        .unwrap()
        .insert("/srv/music/a [youtube-cTpvirQ-hPA].m4a".into(), Error::Tool);
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    let reasons: Vec<_> = report.problems.iter().map(|p| p.reason.as_str()).collect();
    assert!(reasons.contains(&"No audio stream"));
    assert!(reasons.contains(&"Unsupported codec wmav2"));
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("A media tool failed"))
    );

    let g = fixture();
    g.scan(f.files.scan.lock().unwrap().clone());
    g.files.failures.lock().unwrap().insert(
        "/srv/music/a [youtube-cTpvirQ-hPA].m4a".into(),
        Error::Storage,
    );
    assert_eq!(g.app.import_library(folder(), false), Err(Error::Storage));
    let state = g.state();
    assert_eq!(state.jobs.last().unwrap().status, "failed");
    assert!(state.import_report.is_some());
}

#[test]
fn an_import_folder_must_be_absolute() {
    let f = fixture();
    assert_eq!(
        f.app.import_library(Path::new("music"), true),
        Err(Error::Invalid)
    );
    assert!(f.state().jobs.is_empty());
}
