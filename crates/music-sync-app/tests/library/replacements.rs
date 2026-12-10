//! Replacing a missing track with a library track or an uploaded file.

use std::path::Path;

use music_sync_app::{
    model::{CandidateStatus, ImportScan},
    ports::Error,
};

use super::support::{A, GONE, audio, fixture, library_track, missing_track, print};

#[test]
fn a_track_from_the_library_replaces_a_missing_one_without_a_download() {
    let f = fixture();
    library_track(
        &f,
        &audio("mix.m4a", "aac", 128, 10_800, Some(A), "3 Hour Ultra Mix"),
    );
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
    assert!(
        f.files.imported.lock().unwrap().is_empty(),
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
