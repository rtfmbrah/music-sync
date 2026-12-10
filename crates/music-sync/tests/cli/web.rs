//! The local web API: shared state with the CLI and the origin checks.

use std::{fs, io::Write, os::unix::fs::PermissionsExt, process::Stdio};

use super::support::{Sandbox, TRACK};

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
    let bad_cron = request(
        address,
        &schedule_request(
            "PUT",
            r#"{"enabled":true,"interval_seconds":60,"cron":"61 * * * *"}"#,
        ),
    );
    assert!(bad_cron.starts_with("HTTP/1.1 400"));
    let cron = request(
        address,
        &schedule_request(
            "PUT",
            r#"{"enabled":true,"interval_seconds":60,"cron":"@daily"}"#,
        ),
    );
    assert!(cron.starts_with("HTTP/1.1 200") && cron.contains("\"cron\":\"@daily\""));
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
    let response = call(
        "PUT",
        "/api/settings/library",
        r#"{"path":"relative/library"}"#,
    );
    assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    // Folder imports are gone.
    for (method, path) in [("POST", "/api/library/incoming"), ("POST", "/api/import")] {
        let response = call(method, path, "");
        assert!(!response.starts_with("HTTP/1.1 200"), "{path}: {response}");
    }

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
    let lyrics = call("GET", "/api/library/aaaaaaaaaaa/lyrics", "");
    assert!(lyrics.starts_with("HTTP/1.1 404"), "{lyrics}");

    // A chosen cover must be an image, for a playlist or track that exists.
    let webp = "RIFF0000WEBPVP8 synthetic";
    for (method, path, body, status) in [
        ("PUT", "/api/sources/999/cover", "not an image", "400"),
        ("PUT", "/api/sources/999/cover", webp, "404"),
        ("DELETE", "/api/sources/999/cover", "", "404"),
        ("PUT", "/api/sources/999/cover/youtube", "", "404"),
        (
            "PUT",
            "/api/library/aaaaaaaaaaa/cover",
            "not an image",
            "400",
        ),
        ("PUT", "/api/library/aaaaaaaaaaa/cover", webp, "404"),
    ] {
        let response = call(method, path, body);
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status}")),
            "{method} {path}: {response}"
        );
    }

    // A new source takes its kind from the link, and a job that does not run takes no request.
    let detected = call(
        "POST",
        "/api/sources",
        r#"{"url":"https://music.youtube.com/playlist?list=PLdetected","manual_only":true}"#,
    );
    assert!(detected.starts_with("HTTP/1.1 200"), "{detected}");
    assert!(
        detected.contains(r#""kind":"playlist""#) && detected.contains(r#""manual_only":true"#)
    );
    for (method, path, body, status) in [
        (
            "POST",
            "/api/sources",
            r#"{"url":"https://example.test/watch?v=0123456789A"}"#,
            "400",
        ),
        ("POST", "/api/jobs/999", r#"{"action":"stop"}"#, "404"),
    ] {
        let response = call(method, path, body);
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status}")),
            "{method} {path}: {response}"
        );
    }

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

    // Settings the environment sets are shown as such and cannot be changed here.
    let options = call("GET", "/api/settings/options", "");
    assert!(options.starts_with("HTTP/1.1 200"), "{options}");
    assert!(
        options.contains(r#""lyrics":{"env":true,"value":false}"#),
        "{options}"
    );
    assert!(call("PUT", "/api/settings/options", r#"{"lyrics":true}"#).starts_with("HTTP/1.1 409"));
    let changed = call(
        "PUT",
        "/api/settings/options",
        r#"{"playlist_files":false,"pace_seconds":12}"#,
    );
    assert!(
        changed.contains(r#""playlist_files":{"env":false,"value":false}"#),
        "{changed}"
    );
    assert!(
        changed.contains(r#""pace_seconds":{"env":false,"value":12}"#),
        "{changed}"
    );
    assert!(
        call("PUT", "/api/settings/options", r#"{"pace_seconds":2}"#).starts_with("HTTP/1.1 400")
    );
    assert!(call("PUT", "/api/settings/options", r#"{"unknown":1}"#).starts_with("HTTP/1.1 4"));

    // Navidrome: an address the client would refuse is refused here, a password is stored
    // privately and never shown, and a new address forgets the sign-in given for the old one.
    let insecure = call(
        "PUT",
        "/api/settings/options",
        r#"{"navidrome_url":"http://navidrome.example.test"}"#,
    );
    assert!(insecure.starts_with("HTTP/1.1 400"), "{insecure}");
    let password = "fixture_navidrome_password_do_not_echo";
    let signed_in = call(
        "PUT",
        "/api/settings/options",
        &format!(
            r#"{{"navidrome_url":"https://navidrome.example.test","navidrome_user":"fixture","navidrome_password":"{password}"}}"#
        ),
    );
    assert!(signed_in.starts_with("HTTP/1.1 200"), "{signed_in}");
    assert!(!signed_in.contains(password));
    assert!(
        signed_in.contains(r#""password_stored":true"#),
        "{signed_in}"
    );
    let stored_password = sandbox
        .dir
        .path()
        .join("state/credentials/navidrome-password");
    assert_eq!(
        fs::metadata(&stored_password).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let unready = call(
        "PUT",
        "/api/settings/options",
        r#"{"navidrome_publish":true}"#,
    );
    assert!(unready.starts_with("HTTP/1.1 400"), "{unready}");
    assert!(
        call("GET", "/api/settings/options", "")
            .contains(r#""publish":{"env":false,"value":false}"#)
    );
    let moved = call(
        "PUT",
        "/api/settings/options",
        r#"{"navidrome_url":"https://music.example.test"}"#,
    );
    assert!(moved.contains(r#""password_stored":false"#), "{moved}");
    assert!(!stored_password.exists());
    let forgotten = call("DELETE", "/api/settings/navidrome", "");
    assert!(
        forgotten.contains(r#""url":{"env":false,"value":null}"#),
        "{forgotten}"
    );
    assert!(
        !fs::read_to_string(sandbox.dir.path().join("state/settings.json"))
            .unwrap()
            .contains("example.test")
    );
}
