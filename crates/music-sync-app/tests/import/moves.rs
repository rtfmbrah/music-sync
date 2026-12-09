//! Moving, adopting and following the library folder.

use std::path::{Path, PathBuf};

use music_sync_app::{
    model::{ImportScan, JobKind},
    ports::{Error, Store},
};

use super::support::{A, B, audio, fixture, folder};

#[test]
fn a_library_moved_by_another_process_is_followed_before_work_starts() {
    let f = fixture();
    let mut state = f.state();
    state.library_dir = Some("/srv/moved".into());
    f.store.save(&state).unwrap();
    f.app.import_library(folder(), true).unwrap();
    assert_eq!(f.app.library_dir(), PathBuf::from("/srv/moved"));

    *f.files.root.lock().unwrap() = "/library".into();
    f.app.sync(None).unwrap();
    assert_eq!(f.app.library_dir(), PathBuf::from("/srv/moved"));
}

#[test]
fn a_library_copied_to_another_machine_is_recorded_where_it_now_lives() {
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
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let mut state = f.state();
    state.library_dir = Some("/home/owner/Music".into());
    f.store.save(&state).unwrap();

    let adopted = f.app.adopt_library(Path::new("/data/Music")).unwrap();
    assert_eq!((adopted.found, adopted.total), (2, 2));
    assert_eq!(f.state().library_dir.as_deref(), Some("/data/Music"));
    assert!(f.files.copied.lock().unwrap().is_empty());
    assert!(f.files.removed.lock().unwrap().is_empty());

    // A folder without any of the files is the wrong one, and nothing changes.
    f.media.present.lock().unwrap().clear();
    assert_eq!(
        f.app.adopt_library(Path::new("/data/Wrong")).unwrap_err(),
        Error::NotFound
    );
    assert_eq!(f.state().library_dir.as_deref(), Some("/data/Music"));
    assert_eq!(f.app.library_dir(), PathBuf::from("/data/Music"));
}

#[test]
fn moving_the_library_copies_switches_and_then_removes_old_files() {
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
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let moved = f
        .app
        .move_library(Path::new("/srv/music-sync/library"))
        .unwrap();
    assert_eq!((moved.moved, moved.left_behind), (2, 0));
    assert_eq!(
        f.app.library_dir(),
        PathBuf::from("/srv/music-sync/library")
    );
    let state = f.state();
    assert_eq!(
        state.library_dir.as_deref(),
        Some("/srv/music-sync/library")
    );
    let kinds: Vec<JobKind> = state.jobs.iter().map(|job| job.kind).collect();
    assert_eq!(kinds, [JobKind::Import, JobKind::Library]);
    let copied = f.files.copied.lock().unwrap().clone();
    assert!(
        copied
            .iter()
            .all(|(root, _)| root == Path::new("/srv/music-sync/library"))
    );
    let removed = f.files.removed.lock().unwrap().clone();
    assert!(
        removed
            .iter()
            .all(|(root, _)| root == Path::new("/library"))
    );
    assert_eq!(removed.len(), 2);
    assert_eq!(f.state().jobs.last().unwrap().status, "complete");
}

#[test]
fn a_failed_copy_keeps_the_old_library_in_use() {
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
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    *f.files.fail_copy.lock().unwrap() = Some(format!("Tracks/{A}.aac"));
    assert_eq!(
        f.app.move_library(Path::new("/elsewhere")),
        Err(Error::Storage)
    );
    assert_eq!(f.app.library_dir(), PathBuf::from("/library"));
    assert_eq!(f.state().library_dir, None);
    assert!(f.files.removed.lock().unwrap().is_empty());
    assert_eq!(f.state().jobs.last().unwrap().status, "failed");
}

#[test]
fn a_failed_switch_restores_the_stored_setting() {
    let f = fixture();
    *f.files.fail_switch.lock().unwrap() = true;
    assert_eq!(
        f.app.move_library(Path::new("/elsewhere")),
        Err(Error::Storage)
    );
    assert_eq!(f.state().library_dir, None);
}

#[test]
fn files_left_in_the_old_library_are_reported() {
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
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    *f.files.fail_remove.lock().unwrap() = Some(format!("Tracks/{B}.aac"));
    let moved = f.app.move_library(Path::new("/new")).unwrap();
    assert_eq!((moved.moved, moved.left_behind), (1, 1));
    assert_eq!(f.app.library_dir(), PathBuf::from("/new"));
    assert_eq!(f.state().jobs.last().unwrap().status, "partial");
}

#[test]
fn choosing_the_current_library_only_stores_it() {
    let f = fixture();
    let moved = f.app.move_library(Path::new("/library")).unwrap();
    assert_eq!((moved.moved, moved.left_behind), (0, 0));
    assert!(f.files.copied.lock().unwrap().is_empty());
    assert_eq!(f.state().library_dir.as_deref(), Some("/library"));
    assert_eq!(
        f.app.move_library(Path::new("relative")),
        Err(Error::Invalid)
    );
}
