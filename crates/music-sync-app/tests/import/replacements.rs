//! Replacing a missing track with a library track or an uploaded file.

use std::path::Path;

use music_sync_app::{
    model::{Asset, Candidate, CandidateStatus, ImportScan},
    ports::{Error, Store},
};
use music_sync_core::Metadata;

use super::support::{A, B, C, GONE, audio, fixture, folder, missing_track, print};

#[test]
fn a_track_from_the_library_replaces_a_missing_one_without_a_download() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/015 - Ultra Mix (Reupload) [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            10_800,
            Some(A),
            "3 Hour Ultra Mix",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        f.app.replace_with_library_track(GONE, A).unwrap_err(),
        Error::NotFound,
        "only a missing track takes a replacement"
    );
    missing_track(&f);
    assert_eq!(
        f.app
            .replace_with_library_track(GONE, "nothing-here")
            .unwrap_err(),
        Error::NotFound
    );

    let chosen = f.app.replace_with_library_track(GONE, A).unwrap();
    assert_eq!(chosen.track_id, A);
    assert_eq!(chosen.title, "3 Hour Ultra Mix");
    assert_eq!(chosen.status, CandidateStatus::Approved);
    assert_eq!(chosen.reason, "Chosen from the library.");
    assert_eq!(
        f.files.imported.lock().unwrap().len(),
        1,
        "nothing is copied again"
    );
    assert_eq!(f.state().aliases.get(GONE).map(String::as_str), Some(A));

    // Undoing it removes the alias, so the track is missing again.
    f.app.candidate_action(chosen.id, false).unwrap();
    assert!(!f.state().aliases.contains_key(GONE));
}

#[test]
fn an_uploaded_file_replaces_a_missing_track_and_known_audio_is_not_copied_twice() {
    let f = fixture();
    missing_track(&f);
    let upload = Path::new("/state/uploads/one");
    f.scan(ImportScan {
        files: vec![audio(
            "/state/uploads/one/upload.m4a",
            "aac",
            256,
            10_800,
            None,
            "Ultra Mix",
        )],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/state/uploads/one/upload.m4a".into(), print(7));
    let chosen = f.app.replace_with_file(GONE, upload).unwrap();
    assert!(chosen.track_id.starts_with("local-"), "{}", chosen.track_id);
    assert_eq!(chosen.title, "Ultra Mix");
    assert_eq!(chosen.reason, "Uploaded by hand.");
    let state = f.state();
    assert!(state.assets.contains_key(&chosen.track_id));
    assert_eq!(state.aliases.get(GONE), Some(&chosen.track_id));
    assert_eq!(f.files.imported.lock().unwrap().len(), 1);

    // The same audio uploaded again plays the file the library already holds.
    let again = f.app.replace_with_file(GONE, upload).unwrap();
    assert_eq!(again.id, chosen.id);
    assert_eq!(f.files.imported.lock().unwrap().len(), 1);

    f.scan(ImportScan {
        files: vec![
            audio("/state/uploads/two/a.m4a", "aac", 256, 200, None, "A"),
            audio("/state/uploads/two/b.m4a", "aac", 256, 200, None, "B"),
        ],
        ..ImportScan::default()
    });
    assert_eq!(
        f.app
            .replace_with_file(GONE, Path::new("/state/uploads/two"))
            .unwrap_err(),
        Error::Invalid,
        "an upload is one file"
    );
}

#[test]
fn another_video_of_a_replaced_song_becomes_an_alias_instead_of_a_second_copy() {
    const D: &str = "aBcDeFgHiJk";
    let f = fixture();
    // The library holds B, the replacement chosen for A, downloaded before fingerprints were
    // kept, so it has none yet.
    {
        let mut state = f.store.load().unwrap();
        state.aliases.insert(A.into(), B.into());
        state.assets.insert(
            B.into(),
            Asset {
                id: B.into(),
                path: format!("Tracks/{B}.opus"),
                metadata: Metadata {
                    title: "Song".into(),
                    duration_secs: Some(200),
                    ..Metadata::default()
                },
                edits: None,
                retag_pending: false,
                fingerprint: Vec::new(),
                refresh_pending: false,
                artwork: None,
                artwork_checked: None,
                release_rule: 0,
                lyrics_checked: None,
            },
        );
        // D left YouTube before it was downloaded and waits in the review.
        let id = state.allocate();
        state.candidates.push(Candidate {
            id,
            source_track_id: D.into(),
            track_id: C.into(),
            title: "Other song (Live)".into(),
            artist: None,
            reason: "Candidate based on surviving metadata.".into(),
            status: CandidateStatus::Pending,
            duration_secs: None,
            original_duration_secs: None,
        });
        f.store.save(&state).unwrap();
        f.media
            .present
            .lock()
            .unwrap()
            .insert(format!("Tracks/{B}.opus"));
    }
    assert_eq!(f.app.review().unwrap().len(), 1);
    // Another library holds the original, another upload of the same song, and a new song.
    f.scan(ImportScan {
        files: vec![
            audio("/srv/music/a.m4a", "aac", 128, 200, Some(A), "Song"),
            audio(
                "/srv/music/c.m4a",
                "aac",
                128,
                201,
                Some(C),
                "Song (Official Audio)",
            ),
            audio("/srv/music/d.m4a", "aac", 128, 200, Some(D), "Other song"),
        ],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(format!("/library/Tracks/{B}.opus").into(), print(1));
        prints.insert("/srv/music/c.m4a".into(), print(1));
        prints.insert("/srv/music/d.m4a".into(), print(2));
    }

    let plan = f.app.import_library(folder(), true).unwrap();
    assert_eq!(
        (plan.already_in_library, plan.same_audio, plan.imported),
        (2, 1, 1)
    );
    let state = f.state();
    assert!(!state.aliases.contains_key(C));
    assert!(state.assets[B].fingerprint.is_empty());

    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        (
            report.already_in_library,
            report.same_audio,
            report.imported
        ),
        (2, 1, 1)
    );
    let state = f.state();
    assert_eq!(state.aliases.get(C).map(String::as_str), Some(B));
    assert_eq!(state.assets[B].fingerprint, print(1));
    assert!(state.assets.contains_key(D) && !state.assets.contains_key(C));
    let imported: Vec<_> = f
        .files
        .imported
        .lock()
        .unwrap()
        .iter()
        .map(|(_, id, _)| id.clone())
        .collect();
    assert_eq!(imported, [D]);
    // The import brought D back, so it no longer waits for a replacement.
    assert!(f.app.review().unwrap().is_empty());
}
