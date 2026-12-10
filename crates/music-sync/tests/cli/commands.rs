//! Source, cookie, sync, schedule and library commands.

use std::{fs, io::Write, os::unix::fs::PermissionsExt, process::Stdio};

use super::support::{PLAYLIST, Sandbox, TRACK, success};

#[test]
fn source_crud_is_persistent_and_discards_tracking_fields() {
    let sandbox = Sandbox::new();
    let input = format!("https://music.youtube.com/playlist?list={PLAYLIST}&si=omit-me");
    let canonical = format!("https://music.youtube.com/playlist?list={PLAYLIST}");
    let added = sandbox.ok(&[
        "source",
        "add",
        "playlist",
        &input,
        "--name",
        "Practice list",
    ]);
    assert!(added.contains(&canonical));
    assert!(!added.contains("omit-me"));
    let id = added
        .split_whitespace()
        .next()
        .unwrap()
        .trim_start_matches('#');

    let listed = sandbox.ok(&["source", "list"]);
    assert!(listed.contains(&canonical));
    assert!(
        sandbox
            .ok(&["source", "show", id])
            .contains("Practice list")
    );
    assert!(
        !sandbox
            .run(&["source", "add", "playlist", &canonical])
            .status
            .success()
    );

    let new_url = "https://music.youtube.com/playlist?list=PLreplacementfixture";
    let updated = sandbox.ok(&[
        "source",
        "update",
        id,
        "playlist",
        new_url,
        "--name",
        "New practice list",
    ]);
    assert!(updated.contains(new_url));
    assert!(updated.contains("New practice list"));
    assert!(sandbox.ok(&["playlist", id, "show"]).is_empty());

    sandbox.ok(&["source", "remove", id]);
    assert!(sandbox.ok(&["source", "list"]).is_empty());
    assert!(!sandbox.run(&["source", "show", id]).status.success());

    let track = format!("https://youtu.be/{TRACK}?si=omit-this-too");
    let expected = format!("https://www.youtube.com/watch?v={TRACK}");
    assert!(
        sandbox
            .ok(&["source", "add", "track", &track])
            .contains(&expected)
    );
}

#[test]
fn cookies_import_never_prints_the_synthetic_value() {
    let sandbox = Sandbox::new();
    let marker = "fixture_cookie_value_do_not_print";
    let fixture = format!(
        "# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tfixture\t{marker}\n"
    );
    assert!(
        sandbox
            .ok(&["cookies", "status"])
            .contains("missing or unreadable")
    );
    let mut process = sandbox
        .command(&["cookies", "import", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start cookie import");
    process
        .stdin
        .take()
        .unwrap()
        .write_all(fixture.as_bytes())
        .unwrap();
    let imported = process.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&imported.stdout).contains(marker));
    assert!(!String::from_utf8_lossy(&imported.stderr).contains(marker));
    success(imported);
    assert_eq!(fs::read_to_string(sandbox.cookie_file()).unwrap(), fixture);
    assert_eq!(
        fs::metadata(sandbox.cookie_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(sandbox.ok(&["cookies", "status"]).contains("configured"));
}

#[test]
fn empty_library_sync_is_local_and_leaves_a_human_readable_job() {
    let sandbox = Sandbox::new();
    let result = sandbox.run(&["sync"]);
    assert!(String::from_utf8_lossy(&result.stderr).contains("Sync complete"));
    success(result);
    let status = sandbox.ok(&["status"]);
    assert!(status.contains("0 tracks"));
    assert!(status.contains("0 albums"));
    assert!(status.contains("Sync complete"));
    assert!(sandbox.dir.path().join("state/sync.log").is_file());
}

#[test]
fn the_web_schedule_and_job_history_are_managed_from_the_cli() {
    let sandbox = Sandbox::new();
    assert_eq!(
        sandbox.ok(&["schedule", "--show"]),
        "Web schedule off, every 6 hour(s)\n"
    );
    let on = sandbox.ok(&["schedule", "--on", "--every", "10m"]);
    assert!(
        on.starts_with("Web schedule on, every 10 minute(s); next run at "),
        "{on}"
    );
    for wrong in ["30s", "10x", "31d"] {
        assert!(
            !sandbox
                .run(&["schedule", "--every", wrong])
                .status
                .success()
        );
    }
    assert_eq!(
        sandbox.ok(&["schedule", "--off"]),
        "Web schedule off, every 10 minute(s)\n"
    );

    sandbox.ok(&["sync"]);
    let jobs = sandbox.ok(&["jobs"]);
    assert!(
        jobs.contains(" complete all sources – Sync complete"),
        "{jobs}"
    );
    assert_eq!(sandbox.ok(&["jobs", "--clear"]), "Finished jobs cleared.\n");
    assert_eq!(sandbox.ok(&["jobs"]), "");
    assert!(!sandbox.run(&["tags", TRACK]).status.success());
    // A YouTube ID may start with a hyphen; it is a missing track, not an unknown option.
    let hyphen = sandbox.run(&["tags", "-B19u9tHnIs"]);
    assert_eq!(
        String::from_utf8_lossy(&hyphen.stderr).trim(),
        "The requested item was not found."
    );
}

#[test]
fn serve_only_exists_when_the_web_feature_is_enabled() {
    let sandbox = Sandbox::new();
    let help = sandbox.ok(&["--help"]);
    assert_eq!(
        help.lines()
            .any(|line| line.split_whitespace().next() == Some("serve")),
        cfg!(feature = "web")
    );
}

#[test]
fn library_path_moves_the_library_and_rejects_unsafe_targets() {
    let sandbox = Sandbox::new();
    let initial = sandbox.ok(&["library", "path"]);
    assert!(initial.trim_end().ends_with("state/Music"), "{initial}");

    let moved = sandbox.ok(&["library", "path", "collection"]);
    assert!(
        moved.contains("collection: 0 files moved, 0 copies left"),
        "{moved}"
    );
    let current = sandbox.ok(&["library", "path"]);
    assert!(current.trim_end().ends_with("/collection"), "{current}");
    assert!(sandbox.dir.path().join("collection").is_dir());

    // The stored choice outlives the environment default and survives restarts.
    let status = sandbox
        .command(&["library", "path"])
        .env("MUSIC_SYNC_MUSIC_DIR", sandbox.dir.path().join("ignored"))
        .output()
        .unwrap();
    assert!(success(status).trim_end().ends_with("/collection"));

    // Copied elsewhere, the library is recorded there without copying it again.
    fs::rename(
        sandbox.dir.path().join("collection"),
        sandbox.dir.path().join("copied"),
    )
    .unwrap();
    let adopted = sandbox.ok(&["library", "path", "copied", "--adopt"]);
    assert!(adopted.contains("copied: 0 of 0 files found"), "{adopted}");
    assert!(!sandbox.dir.path().join("collection").exists());
    assert!(
        sandbox
            .ok(&["library", "path"])
            .trim_end()
            .ends_with("/copied")
    );
    fs::rename(
        sandbox.dir.path().join("copied"),
        sandbox.dir.path().join("collection"),
    )
    .unwrap();
    sandbox.ok(&["library", "path", "collection", "--adopt"]);

    for nested in ["collection/inside", "."] {
        let refused = sandbox.run(&["library", "path", nested]);
        assert!(!refused.status.success(), "{nested} must be refused");
    }
    assert!(
        sandbox
            .ok(&["library", "path"])
            .trim_end()
            .ends_with("/collection")
    );

    // The Incoming folder lives inside the library and is hidden from Navidrome.
    let empty = sandbox.ok(&["library", "incoming"]);
    assert_eq!(empty, "The Incoming folder holds no music.\n");
    assert!(
        sandbox
            .dir
            .path()
            .join("collection/Incoming/.ndignore")
            .is_file()
    );
}
