use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, SystemTime},
};

const PLAYLIST: &str = "PLtestfixture";
const TRACK: &str = "abcdefghi01";

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("temporary directory"),
        }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_music-sync"));
        command
            .env_clear()
            .env("MUSIC_SYNC_STATE_DIR", self.dir.path().join("state"))
            .env("MUSIC_SYNC_YOUTUBE_COOKIES_FILE", self.cookie_file())
            // Lyrics and cover lookups are on by default; tests stay offline.
            .env("MUSIC_SYNC_LRCLIB", "0")
            .env("MUSIC_SYNC_DEEZER", "0")
            .current_dir(self.dir.path())
            .args(arguments);
        command
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments)
            .output()
            .expect("execute music-sync")
    }

    fn ok(&self, arguments: &[&str]) -> String {
        success(self.run(arguments))
    }

    fn cookie_file(&self) -> PathBuf {
        self.dir.path().join("credentials/youtube-cookies.txt")
    }
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "unexpected exit status {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 command output")
}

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

#[cfg(feature = "web")]
#[test]
fn local_web_api_shares_cli_state_and_enforces_origin() {
    use std::{
        io::{BufRead, BufReader, Read},
        net::{SocketAddr, TcpStream},
        process::Child,
        sync::mpsc,
        thread,
        time::Duration,
    };

    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn request(address: SocketAddr, message: &str) -> String {
        let timeout = Duration::from_secs(4);
        let mut connection = TcpStream::connect_timeout(&address, timeout).unwrap();
        connection.set_read_timeout(Some(timeout)).unwrap();
        connection.set_write_timeout(Some(timeout)).unwrap();
        connection.write_all(message.as_bytes()).unwrap();
        let mut response = String::new();
        connection.read_to_string(&mut response).unwrap();
        response
    }

    let sandbox = Sandbox::new();
    let frontend = sandbox.dir.path().join("frontend");
    fs::create_dir(&frontend).unwrap();
    fs::write(
        frontend.join("index.html"),
        "<!doctype html><title>Fixture</title>",
    )
    .unwrap();
    let mut server = Server(
        sandbox
            .command(&["serve", "--port", "0", "--web-dir"])
            .arg(frontend)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start local API server"),
    );
    let stdout = server.0.stdout.take().unwrap();
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut line = String::new();
        if BufReader::new(stdout).read_line(&mut line).is_ok() {
            let _ = send.send(line);
        }
    });
    let line = receive
        .recv_timeout(Duration::from_secs(8))
        .expect("local server readiness");
    let address: SocketAddr = line
        .trim()
        .strip_prefix("Music Sync Web UI at http://")
        .unwrap()
        .parse()
        .unwrap();
    assert!(address.ip().is_loopback());

    let schedule_request = |method: &str, body: &str| {
        format!(
            "{method} /api/settings/schedule HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let initial = request(address, &schedule_request("GET", ""));
    assert!(initial.starts_with("HTTP/1.1 200"));
    assert!(initial.contains("\"enabled\":false"));
    let invalid = request(
        address,
        &schedule_request("PUT", r#"{"enabled":true,"interval_seconds":59}"#),
    );
    assert!(invalid.starts_with("HTTP/1.1 400"));
    let enabled = request(
        address,
        &schedule_request("PUT", r#"{"enabled":true,"interval_seconds":60}"#),
    );
    assert!(enabled.starts_with("HTTP/1.1 200"));
    assert!(enabled.contains("\"next_run_at\":\""));
    // While another process runs a job, edits go through and a second job is refused.
    let job = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sandbox.dir.path().join("state/sync.lock"))
        .unwrap();
    job.try_lock().unwrap();
    let sync = format!(
        "POST /api/sync HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
    );
    assert!(request(address, &sync).starts_with("HTTP/1.1 409"));
    assert!(
        request(
            address,
            &schedule_request("PUT", r#"{"enabled":false,"interval_seconds":60}"#)
        )
        .starts_with("HTTP/1.1 200")
    );
    let clear = format!(
        "DELETE /api/jobs HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nConnection: close\r\n\r\n"
    );
    assert!(request(address, &clear).starts_with("HTTP/1.1 204"));
    drop(job);

    let payload =
        format!(r#"{{"kind":"track","url":"https://youtu.be/{TRACK}","name":"Web fixture"}}"#);
    let post = |host: &str, origin: &str| {
        format!(
            "POST /api/sources HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    };
    let address_string = address.to_string();
    let get_log = |origin: &str| {
        format!(
            "GET /api/logs/sync HTTP/1.1\r\nHost: {address_string}\r\nOrigin: {origin}\r\nConnection: close\r\n\r\n"
        )
    };
    assert!(request(address, &get_log("http://remote.example")).starts_with("HTTP/1.1 403"));
    // Opened by the server's address on the local network, as from another device.
    let lan = format!(
        "GET /api/logs/sync HTTP/1.1\r\nHost: 192.168.1.20:{port}\r\nOrigin: http://192.168.1.20:{port}\r\nConnection: close\r\n\r\n",
        port = address.port()
    );
    assert!(request(address, &lan).starts_with("HTTP/1.1 200"));
    let named = format!(
        "GET /api/logs/sync HTTP/1.1\r\nHost: services.lan:{port}\r\nConnection: close\r\n\r\n",
        port = address.port()
    );
    assert!(request(address, &named).starts_with("HTTP/1.1 403"));
    let log_path = sandbox.dir.path().join("state/sync.log");
    let response = request(address, &get_log(&format!("http://{address}")));
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains(r#"{"lines":[]}"#));
    fs::write(&log_path, "synthetic progress\n").unwrap();
    let response = request(address, &get_log(&format!("http://{address}")));
    assert!(response.contains(r#"{"lines":["synthetic progress"]}"#));
    assert!(
        request(address, &post(&address_string, "http://remote.example"))
            .starts_with("HTTP/1.1 403")
    );
    assert!(
        request(address, &post("remote.example", "http://remote.example"))
            .starts_with("HTTP/1.1 403")
    );
    assert!(sandbox.ok(&["source", "list"]).is_empty());

    let response = request(
        address,
        &post(&address_string, &format!("http://{address}")),
    );
    assert!(
        response.starts_with("HTTP/1.1 201") || response.starts_with("HTTP/1.1 200"),
        "{response}"
    );
    assert!(sandbox.ok(&["source", "list"]).contains("Web fixture"));
    // A single track is no playlist, so Navidrome gets no file for it.
    assert!(
        !sandbox
            .dir
            .path()
            .join("state/Music/_playlists/Web fixture.m3u")
            .exists()
    );

    let call = |method: &str, path: &str, body: &str| {
        request(
            address,
            &format!(
                "{method} {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
    };
    // A replacement from the computer must be an audio file, one from the library a known track.
    for name in ["notes.txt", "no-extension", "bad.ex%2Fe"] {
        let response = call(
            "POST",
            &format!("/api/review/18lCr6u2ry4/upload?name={name}"),
            "not audio",
        );
        assert!(response.starts_with("HTTP/1.1 400"), "{name}: {response}");
    }
    let response = call(
        "POST",
        "/api/review/18lCr6u2ry4/library",
        r#"{"track":"unknown"}"#,
    );
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    assert!(
        fs::read_dir(sandbox.dir.path().join("state/uploads"))
            .unwrap()
            .next()
            .is_none(),
        "uploads are cleaned up"
    );
    let library = call("GET", "/api/settings/library", "");
    assert!(library.starts_with("HTTP/1.1 200"), "{library}");
    assert!(library.contains("state/Music"));
    for (method, path, body) in [
        (
            "PUT",
            "/api/settings/library",
            r#"{"path":"relative/library"}"#,
        ),
        (
            "POST",
            "/api/import",
            r#"{"folder":"relative/folder","dry_run":true}"#,
        ),
    ] {
        let response = call(method, path, body);
        assert!(response.starts_with("HTTP/1.1 400"), "{path}: {response}");
    }
    let missing = sandbox.dir.path().join("missing");
    let response = call(
        "POST",
        "/api/import",
        &format!(r#"{{"folder":"{}","dry_run":true}}"#, missing.display()),
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    // The job ID returns as soon as the job starts; it finishes in the background.
    let finished = (0..40).any(|_| {
        thread::sleep(Duration::from_millis(100));
        call("GET", "/api/jobs", "").contains("Import stopped")
    });
    assert!(finished, "the import job reports the missing folder");
    assert!(call("GET", "/api/import", "").contains(r#""dry_run":true"#));

    // The folder picker browses the machine that runs the service.
    let root = sandbox.dir.path();
    let folders = call("GET", &format!("/api/folders?path={}", root.display()), "");
    assert!(folders.starts_with("HTTP/1.1 200"), "{folders}");
    assert!(folders.contains(r#""name":"state""#));
    assert!(folders.contains(r#""name":"frontend""#));
    let nearest = call(
        "GET",
        &format!("/api/folders?path={}/state/not-yet/created", root.display()),
        "",
    );
    assert!(nearest.contains(&format!(r#""path":"{}/state""#, root.display())));
    for path in ["relative", "/srv/../etc"] {
        let response = call("GET", &format!("/api/folders?path={path}"), "");
        assert!(response.starts_with("HTTP/1.1 400"), "{path}: {response}");
    }
    let remote = format!(
        "GET /api/folders?path=/ HTTP/1.1\r\nHost: {address}\r\nOrigin: http://remote.example\r\nConnection: close\r\n\r\n"
    );
    assert!(request(address, &remote).starts_with("HTTP/1.1 403"));

    // Track covers are served by library ID only; an unknown track has none.
    let missing = call("GET", "/api/library/aaaaaaaaaaa/cover?v=1", "");
    assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    let invalid = call("GET", "/api/library/..%2Fetc/cover", "");
    assert!(invalid.starts_with("HTTP/1.1 400"), "{invalid}");
    let audio = call("GET", "/api/library/aaaaaaaaaaa/audio", "");
    assert!(audio.starts_with("HTTP/1.1 404"), "{audio}");

    // Cookies uploaded through the UI are stored privately and never echoed.
    let marker = "fixture_web_cookie_value_do_not_echo";
    let rejected = call(
        "PUT",
        "/api/settings/cookies",
        &format!(r#"{{"content":"{marker}"}}"#),
    );
    assert!(rejected.starts_with("HTTP/1.1 400"), "{rejected}");
    assert!(!rejected.contains(marker));
    assert!(!sandbox.cookie_file().exists());
    let export = format!(
        r##"{{"content":"# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tfixture\t{marker}\n"}}"##
    );
    let saved = call("PUT", "/api/settings/cookies", &export);
    assert!(saved.starts_with("HTTP/1.1 204"), "{saved}");
    assert!(!saved.contains(marker));
    assert_eq!(
        fs::metadata(sandbox.cookie_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(call("GET", "/api/status", "").contains(r#""cookies_configured":true"#));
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

    let missing = sandbox.run(&["library", "import", "no-such-folder", "--dry-run"]);
    assert!(!missing.status.success());
    let jobs = sandbox.ok(&["status"]);
    assert!(jobs.contains("Import stopped"), "{jobs}");
}

/// Finds a program on the test's own PATH; commands under test run with a cleared environment.
fn tool(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|directory| directory.join(name))
                .find(|path| path.is_file())
        })
        .unwrap_or_else(|| panic!("{name} is required; run the test inside nix-shell"))
}

fn generate(path: &Path, frequency: u32, seconds: u32, extra: &[&str]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let wave = format!(
        "aevalsrc=sin(2*PI*({frequency}+{half}*sin(2*PI*0.7*t))*t)|sin(2*PI*{frequency}*1.5*t)*0.3:s=44100:d={seconds}",
        half = frequency / 2
    );
    let status = Command::new(tool("ffmpeg"))
        .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", &wave])
        .args(extra)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "generate {}", path.display());
}

fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.insert(entry.path(), fs::read(entry.path()).unwrap());
            }
        }
    }
    files
}

fn count(report: &str, label: &str) -> usize {
    report
        .lines()
        .find_map(|line| {
            let rest = line.trim_start().strip_prefix(label)?.trim();
            rest.parse().ok()
        })
        .unwrap_or_else(|| panic!("{label} missing from {report}"))
}

fn tags(path: &Path) -> String {
    let output = Command::new(tool("ffprobe"))
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name:stream_tags:format_tags",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_lowercase()
}

#[test]
#[ignore = "requires FFmpeg, ffprobe and fpcalc from the development shell"]
fn importing_a_messy_folder_deduplicates_maps_playlists_and_survives_a_move() {
    const A: &str = "AAAAAAAAAA1";
    const B: &str = "BBBBBBBBBB2";
    const C: &str = "CCCCCCCCCC3";
    let sandbox = Sandbox::new();
    let media = |arguments: &[&str]| {
        sandbox
            .command(arguments)
            .env("MUSIC_SYNC_FFMPEG", tool("ffmpeg"))
            .env("MUSIC_SYNC_FFPROBE", tool("ffprobe"))
            .env("MUSIC_SYNC_FPCALC", tool("fpcalc"))
            .output()
            .unwrap()
    };
    let old = sandbox.dir.path().join("old music");
    let aac = ["-c:a", "aac", "-b:a", "96k"];
    let opus = ["-c:a", "libopus", "-b:a", "96k"];
    // One video in two folders: an AAC copy with lyrics beside it and a better Opus copy.
    let song_a = old.join(format!("Normie-Music/027 - Song A [youtube-{A}].m4a"));
    generate(
        &song_a,
        220,
        10,
        &[
            &aac[..],
            &["-metadata", "title=Song A", "-metadata", "artist=Singer"],
        ]
        .concat(),
    );
    fs::write(song_a.with_extension("lrc"), "[00:01.00]First line of A\n").unwrap();
    generate(&old.join(format!("youtube/{A}.opus")), 220, 10, &opus);
    // A second video stored deep down, plus a truncated MP3 copy of it.
    generate(
        &old.join(format!("_other/deep/nested/{B}.webm")),
        330,
        10,
        &opus,
    );
    generate(
        &old.join(format!("Daily/cut [{B}].mp3")),
        330,
        2,
        &["-c:a", "libmp3lame"],
    );
    // A recording without an ID, with a cover picture, copied into another folder.
    let cover = sandbox.dir.path().join("cover.png");
    let status = Command::new(tool("ffmpeg"))
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=32x32",
            "-frames:v",
            "1",
        ])
        .arg(&cover)
        .status()
        .unwrap();
    assert!(status.success());
    let song_c = old.join("peace/Someone - My Song.flac");
    fs::create_dir_all(song_c.parent().unwrap()).unwrap();
    let status = Command::new(tool("ffmpeg"))
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=sin(2*PI*(600+300*sin(2*PI*0.4*t))*t):s=44100:d=12",
            "-i",
        ])
        .arg(&cover)
        .args([
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "flac",
            "-c:v",
            "png",
            "-disposition:v",
            "attached_pic",
        ])
        .arg(&song_c)
        .status()
        .unwrap();
    assert!(status.success());
    let copy_c = old.join("peace/copies/My Song (copy).flac");
    fs::create_dir_all(copy_c.parent().unwrap()).unwrap();
    fs::copy(&song_c, &copy_c).unwrap();
    // Things that are not importable audio.
    fs::create_dir_all(old.join("junk")).unwrap();
    fs::write(old.join("junk/broken.mp3"), "not audio").unwrap();
    fs::write(old.join("junk/half.opus.part"), "partial").unwrap();
    fs::write(old.join("junk/notes.txt"), "ignored").unwrap();
    std::os::unix::fs::symlink(&song_a, old.join("junk/link.m4a")).unwrap();
    // Playlists: relative, foreign-machine, URL, missing and percent-encoded file entries.
    fs::create_dir_all(old.join("_playlists")).unwrap();
    let road_trip = format!(
        "#EXTM3U\n#EXTINF:10,Song A\n../Normie-Music/027 - Song A [youtube-{A}].m4a\nC:\\Music\\{B}.webm\nhttps://www.youtube.com/watch?v={C}\n/nowhere/gone.mp3\n../peace/Someone - My Song.flac\n"
    );
    fs::write(old.join("_playlists/Road Trip.m3u"), road_trip).unwrap();
    fs::write(
        old.join("_playlists/road trip.m3u8"),
        format!(
            "file://{}\n",
            copy_c
                .display()
                .to_string()
                .replace(' ', "%20")
                .replace('(', "%28")
                .replace(')', "%29")
        ),
    )
    .unwrap();
    let backup = old.join("_playlists.bak.20260615-155832/Road Trip.m3u");
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::write(&backup, format!("../youtube/{A}.opus\n")).unwrap();
    fs::File::options()
        .write(true)
        .open(&backup)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(86_400))
        .unwrap();
    let before = tree(&old);
    let folder = old.to_str().unwrap();

    let plan = media(&["library", "import", folder, "--dry-run"]);
    assert_eq!(
        plan.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    let plan = String::from_utf8(plan.stdout).unwrap();
    assert!(plan.starts_with("Import plan for"));
    let library = sandbox.dir.path().join("state/Music");
    assert!(tree(&library).is_empty(), "a dry run copies nothing");

    let done = media(&["library", "import", folder]);
    assert_eq!(
        done.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let done = String::from_utf8(done.stdout).unwrap();
    for report in [&plan, &done] {
        assert_eq!(count(report, "Audio files"), 6, "{report}");
        assert_eq!(count(report, "Recordings"), 3, "{report}");
        assert_eq!(count(report, "Imported"), 3, "{report}");
        assert_eq!(count(report, "Duplicates"), 2, "{report}");
        assert_eq!(count(report, "Without YouTube ID"), 2, "{report}");
        assert_eq!(
            count(report, "Metadata refresh at next sync"),
            2,
            "{report}"
        );
        assert!(
            report.contains("Playlist Road Trip: 4 of 5 entries matched, 1 missing"),
            "{report}"
        );
        assert!(
            report.contains("Playlist road trip: 1 of 1 entries matched, 0 missing"),
            "{report}"
        );
        for problem in [
            "broken.mp3: No readable audio stream",
            "half.opus.part: Incomplete download",
            "link.m4a: Symbolic link not followed",
            "Shorter than another copy; likely incomplete",
            "Older copy of playlist Road Trip ignored",
        ] {
            assert!(report.contains(problem), "{problem} missing from {report}");
        }
        assert!(!report.contains("notes.txt"));
    }
    assert_eq!(tree(&old), before, "the import folder stays untouched");

    let files = tree(&library);
    let names: Vec<String> = files
        .keys()
        .map(|path| {
            path.strip_prefix(&library)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    // One playlist file per local playlist, for Navidrome.
    let road_trip = fs::read_to_string(library.join("_playlists/Road Trip.m3u")).unwrap();
    assert!(
        road_trip.starts_with("#EXTM3U\n#PLAYLIST:Road Trip\n"),
        "{road_trip}"
    );
    assert!(
        road_trip.contains(&format!("\n../Tracks/AA/{A}.opus\n")),
        "{road_trip}"
    );
    assert!(library.join("_playlists/road trip.m3u").is_file());
    assert_eq!(
        fs::metadata(library.join("_playlists/Road Trip.m3u"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
    assert!(names.contains(&format!("Tracks/AA/{A}.opus")), "{names:?}");
    assert!(names.contains(&format!("Tracks/BB/{B}.opus")), "{names:?}");
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("Tracks/lo/local-") && name.ends_with(".flac")),
        "{names:?}"
    );
    let a_tags = tags(&library.join(format!("Tracks/AA/{A}.opus")));
    assert!(a_tags.contains("codec_name=opus"), "{a_tags}");
    assert!(a_tags.contains("first line of a"), "{a_tags}");
    assert!(a_tags.contains("title=song a"), "{a_tags}");
    let staging = sandbox.dir.path().join("state/.music-sync-staging");
    assert!(tree(&staging).is_empty(), "staging is cleaned up");

    let sources = sandbox.ok(&["source", "list"]);
    assert_eq!(sources.matches("Local").count(), 2, "{sources}");
    let road = sources
        .lines()
        .find(|line| line.contains("Road Trip"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .trim_start_matches('#')
        .to_owned();
    let entries = sandbox.ok(&["playlist", &road, "show"]);
    assert_eq!(entries.lines().count(), 4, "{entries}");
    for id in [A, B, C, "local-"] {
        assert!(entries.contains(id), "{id} missing from {entries}");
    }

    let again = media(&["library", "import", folder]);
    let again = String::from_utf8(again.stdout).unwrap();
    assert_eq!(count(&again, "Imported"), 0, "{again}");
    assert_eq!(count(&again, "Already in library"), 2, "{again}");
    assert_eq!(count(&again, "Duplicates"), 5, "{again}");
    assert!(
        again.contains(&format!("Updates local playlist #{road}")),
        "{again}"
    );
    assert_eq!(sandbox.ok(&["playlist", &road, "show"]), entries);
    assert_eq!(tree(&library).len(), 5);

    let moved = media(&["library", "path", "new home"]);
    let moved = success(moved);
    assert!(moved.contains("3 files moved, 0 copies left"), "{moved}");
    assert!(tree(&library).is_empty(), "the old library is emptied");
    assert!(
        !library.join("Tracks").exists(),
        "empty folders are tidied up"
    );
    let new_home = sandbox.dir.path().join("new home");
    let moved_files = tree(&new_home);
    assert_eq!(
        moved_files.values().collect::<Vec<_>>(),
        files.values().collect::<Vec<_>>(),
        "moved files are byte-identical"
    );
    let after_move =
        String::from_utf8(media(&["library", "import", folder, "--dry-run"]).stdout).unwrap();
    assert_eq!(count(&after_move, "Imported"), 0, "{after_move}");
    assert!(sandbox.ok(&["status"]).starts_with("3 tracks"));

    // Find a track's ID, read its tags, and edit its lyrics in the user's editor.
    let found = sandbox.ok(&["library", "find", "song", "A"]);
    assert!(found.starts_with(A) && found.contains("Song A"), "{found}");
    assert!(
        !sandbox
            .run(&["library", "find", "nothing"])
            .status
            .success()
    );
    let shown = sandbox.ok(&["tags", A]);
    assert!(shown.contains("Lyrics  1 line(s), synced"), "{shown}");
    let editor = sandbox.dir.path().join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\nprintf '[00:02.00]Edited line\\n[00:04.00]Second line\\n' > \"$1\"\n",
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
    let saved = success(
        sandbox
            .command(&["tags", A, "--lyrics"])
            .env("MUSIC_SYNC_FFMPEG", tool("ffmpeg"))
            .env("MUSIC_SYNC_FFPROBE", tool("ffprobe"))
            .env("MUSIC_SYNC_FPCALC", tool("fpcalc"))
            .env("VISUAL", &editor)
            .output()
            .unwrap(),
    );
    assert!(saved.contains("Lyrics saved."), "{saved}");
    let shown = sandbox.ok(&["tags", A]);
    assert!(shown.contains("Lyrics  2 line(s), synced"), "{shown}");
    assert!(shown.contains("Edited  lyrics"), "{shown}");
    let a_tags = tags(&new_home.join(format!("Tracks/AA/{A}.opus")));
    assert!(a_tags.contains("second line"), "{a_tags}");
}
