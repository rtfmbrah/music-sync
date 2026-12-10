//! Tests of the YouTube adapter, with fake programs in place of yt-dlp, FFmpeg and fpcalc.

use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use serde_json::json;
use tempfile::NamedTempFile;

use super::cookies::*;
use super::output::*;
use super::process::*;
use super::tags::*;
use super::*;

#[test]
fn flat_playlist_preserves_duplicates_and_unavailable_slots() {
    let fixture = json!({
        "id": "PLsynthetic",
        "title": "Synthetic playlist",
        "playlist_count": 4,
        "entries": [
            {"id": "example0001", "setVideoId": "occurrence-one", "title": "Sinner",
             "channel": "Example Band - Topic", "duration": 162.0},
            null,
            {"id": "example0001", "setVideoId": "occurrence-two"},
            {"id": "example0002", "title": "[Private video]"}
        ],
        "thumbnails": [
            {"url": "https://i.ytimg.com/synthetic.jpg"},
            {"url": "https://i.ytimg.com.example.invalid/fake.jpg"}
        ]
    });
    let playlist = parse_playlist("PLsynthetic", &fixture, false).unwrap();
    assert!(playlist.complete);
    assert_eq!(playlist.entries.len(), 4);
    assert!(playlist.entries[1].unavailable);
    assert_eq!(playlist.entries[2].ordinal, 3);
    assert_eq!(playlist.entries[0].video_id, playlist.entries[2].video_id);
    assert_ne!(
        playlist.entries[0].occurrence_id,
        playlist.entries[2].occurrence_id
    );
    assert!(playlist.entries[3].unavailable);
    // A playlist still names the channel and length of a track that left YouTube.
    assert_eq!(
        playlist.entries[0].channel.as_deref(),
        Some("Example Band - Topic")
    );
    assert_eq!(playlist.entries[0].duration_secs, Some(162));
    assert_eq!(playlist.entries[3].channel, None);
    assert_eq!(
        playlist.thumbnail.as_deref(),
        Some("https://i.ytimg.com/synthetic.jpg")
    );
}

#[test]
fn cookie_warning_does_not_override_the_fatal_track_error() {
    assert_eq!(provider_error(b"WARNING: Your YouTube cookies are no longer valid.\nERROR: [youtube] synthetic: Video unavailable"), YoutubeError::Unavailable);
    assert_eq!(provider_error(b"WARNING: Your YouTube cookies are no longer valid.\nERROR: [youtube] synthetic: Sign in to confirm your age"), YoutubeError::Unavailable);
    assert_eq!(
        provider_error(b"ERROR: [youtube] Sign in to confirm you're not a bot."),
        YoutubeError::Verification
    );
    assert_eq!(
        provider_error(b"ERROR: This does not look like a Netscape format cookies file"),
        YoutubeError::CookieFile
    );
    assert_eq!(
        provider_error(b"ERROR: Login required for this private playlist"),
        YoutubeError::Authentication
    );
}

#[test]
fn hidden_unavailable_entries_are_counted_without_marking_the_snapshot_partial() {
    let stderr = b"WARNING: [youtube:tab] YouTube Music is not directly supported.\nWARNING: [youtube:tab] YouTube said: INFO - 4 unavailable videos are hidden\n";
    assert!(!partial_warning(stderr));
    assert_eq!(hidden_unavailable(stderr), 4);
    assert_eq!(
        hidden_unavailable(b"WARNING: YouTube said: INFO - 1 unavailable video is hidden"),
        1
    );
    assert_eq!(
        hidden_unavailable(b"WARNING: unable to download API page"),
        0
    );
    assert!(partial_warning(b"WARNING: unable to download API page"));
}

#[test]
fn partial_response_remains_distinct_from_an_empty_playlist() {
    let fixture = json!({"id":"PLsynthetic", "playlist_count": 2, "entries":[]});
    assert!(
        !parse_playlist("PLsynthetic", &fixture, false)
            .unwrap()
            .complete
    );
    let empty = json!({"id":"PLsynthetic", "playlist_count": 0, "entries":[]});
    assert!(
        parse_playlist("PLsynthetic", &empty, false)
            .unwrap()
            .complete
    );
    assert!(
        !parse_playlist("PLsynthetic", &empty, true)
            .unwrap()
            .complete
    );
    assert_eq!(
        parse_playlist("PLanother", &fixture, false),
        Err(YoutubeError::InvalidResponse)
    );
}

#[test]
fn metadata_keeps_the_specific_version_and_explicit_lyrics() {
    let track = parse_track(&json!({
        "id": "example0001",
        "title": "A Tune (The Ocean Remix)",
        "track": "A Tune",
        "album": "Record",
        "artists": ["One", "Two"],
        "uploader": "One - Topic",
        "duration": 215.2,
        "release_year": 2024,
        "lyrics": "A line\nAnother line"
    }))
    .unwrap();
    assert_eq!(
        track.variant_hint.as_deref(),
        Some("A Tune (The Ocean Remix)")
    );
    assert_eq!(track.artist.as_deref(), Some("One; Two"));
    assert_eq!(track.lyrics.as_deref(), Some("A line\nAnother line"));
    assert_eq!(track.year, Some(2024));
    assert!(track.album_audio);
}

#[test]
fn downloader_errors_drop_raw_provider_output() {
    let scratch = TempDir::new().unwrap();
    let mut command = media_command(Path::new("sh"), scratch.path());
    command.args([
        "-c",
        "printf '%s' 'HTTP Error 429: synthetic=private-value' >&2; exit 1",
    ]);
    assert!(matches!(
        supervise(command, Duration::from_secs(2)),
        Err(error) if error == YoutubeError::Throttled
            && !format!("{error} {error:?}").contains("private-value")
    ));
    assert_eq!(
        provider_error(b"sign in to confirm"),
        YoutubeError::Authentication
    );
    assert_eq!(
        provider_error(b"video unavailable"),
        YoutubeError::Unavailable
    );
    assert_eq!(
        provider_error(b"connection timed out"),
        YoutubeError::Timeout
    );
}

#[test]
fn process_group_timeout_is_bounded_even_with_inherited_output() {
    let scratch = TempDir::new().unwrap();
    let mut command = media_command(Path::new("sh"), scratch.path());
    command.args(["-c", "sleep 15 & exit 0"]);
    let started = Instant::now();
    assert!(matches!(
        supervise(command, Duration::from_millis(80)),
        Err(YoutubeError::Timeout)
    ));
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn netscape_cookie_copy_is_private_and_never_used_as_a_link() {
    let scratch = TempDir::new().unwrap();
    let mut original = NamedTempFile::new_in(scratch.path()).unwrap();
    let sample = b"# Netscape HTTP Cookie File\n# synthetic test\n";
    original.write_all(sample).unwrap();
    let copy = copy_cookie(original.path(), scratch.path()).unwrap();
    assert_ne!(original.path(), copy.file.path());
    assert_eq!(
        copy.file.as_file().metadata().unwrap().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(copy.file.path()).unwrap(), sample);
    let link = scratch.path().join("link");
    std::os::unix::fs::symlink(original.path(), &link).unwrap();
    assert!(matches!(
        copy_cookie(&link, scratch.path()),
        Err(YoutubeError::CookieFile)
    ));
}

#[test]
#[ignore = "requires FFmpeg and ffprobe from the development shell"]
fn retag_changes_opus_and_m4a_metadata_without_dropping_existing_artist() {
    let scratch = TempDir::new().unwrap();
    let youtube = Youtube::new("yt-dlp".into(), "ffmpeg".into(), "fpcalc".into(), None);
    let metadata = parse_track(&json!({
        "id": "example0001",
        "title": "Corrected track",
        "lyrics": "Synthetic verse"
    }))
    .unwrap();
    for (extension, codec) in [("opus", "opus"), ("m4a", "aac")] {
        let path = scratch.path().join(format!("sample.{extension}"));
        let mut generate = media_command(Path::new("ffmpeg"), scratch.path());
        generate
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-metadata",
                "title=Old track",
                "-metadata",
                "artist=Untouched artist",
            ])
            .arg(&path);
        supervise(generate, Duration::from_secs(10)).unwrap();
        youtube.retag(&path, &metadata).unwrap();
        let mut verify = media_command(Path::new("ffprobe"), scratch.path());
        verify
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name:stream_tags=title,artist,lyrics:format_tags=title,artist,lyrics",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&path);
        let check = supervise(verify, Duration::from_secs(10)).unwrap();
        let report = String::from_utf8(check.stdout)
            .unwrap()
            .to_ascii_lowercase();
        assert!(report.contains(&format!("codec_name={codec}")));
        assert!(report.contains("title=corrected track"));
        assert!(report.contains("artist=untouched artist"));
        assert!(report.contains("lyrics=synthetic verse"));
    }
}

#[test]
fn picture_comments_use_standard_base64_and_ffmetadata_escapes() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    assert_eq!(escape_ffmetadata("a=b;c#d\\e"), "a\\=b\\;c\\#d\\\\e");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 2, 0, 0, 0, 1, 0]);
    assert_eq!(image_size(&png), Some((512, 256)));
}

#[test]
#[ignore = "requires FFmpeg from the development shell"]
fn covers_are_squared_embedded_and_survive_a_retag() {
    let scratch = TempDir::new().unwrap();
    let youtube = Youtube::new("yt-dlp".into(), "ffmpeg".into(), "fpcalc".into(), None);
    let generate = |args: &[&str], output: &Path| {
        let mut command = media_command(Path::new("ffmpeg"), scratch.path());
        command
            .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
            .args(args)
            .arg(output);
        supervise(command, Duration::from_secs(10)).unwrap();
    };
    let still = scratch.path().join("still.png");
    generate(&["color=red:s=1280x720", "-frames:v", "1"], &still);
    let cover = youtube.square_cover(&fs::read(&still).unwrap()).unwrap();
    assert_eq!(image_size(&cover), Some((720, 720)));
    let metadata = parse_track(&json!({"id": "example0001", "title": "Corrected"})).unwrap();
    for extension in ["opus", "m4a", "mp3", "flac"] {
        let path = scratch.path().join(format!("sample.{extension}"));
        generate(
            &["sine=frequency=440:duration=1", "-metadata", "artist=Kept"],
            &path,
        );
        assert_eq!(youtube.cover(&path).unwrap(), None, "{extension}");
        let preview = scratch.path().join("preview.jpg");
        assert!(!youtube.cover_preview(&path, &preview, 160).unwrap());
        youtube.embed_cover(&path, &cover, scratch.path()).unwrap();
        assert!(youtube.cover_preview(&path, &preview, 160).unwrap());
        assert_eq!(image_size(&fs::read(&preview).unwrap()), Some((160, 160)));
        assert_eq!(
            youtube.cover(&path).unwrap().as_deref(),
            Some(&cover[..]),
            "{extension}"
        );
        youtube.retag(&path, &metadata).unwrap();
        assert_eq!(
            youtube.cover(&path).unwrap().as_deref(),
            Some(&cover[..]),
            "{extension}"
        );
        // An import starts from scratch but brings the folder's cover along.
        let imported = scratch.path().join(format!("imported.{extension}"));
        let kept = youtube.cover(&path).unwrap();
        youtube
            .remux(
                &path,
                &imported,
                Some(&metadata),
                true,
                kept.as_deref(),
                &[],
            )
            .unwrap();
        assert_eq!(
            youtube.cover(&imported).unwrap().as_deref(),
            Some(&cover[..]),
            "{extension}"
        );
        let mut probe = media_command(Path::new("ffprobe"), scratch.path());
        probe
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags:stream_tags",
                "-of",
                "flat",
            ])
            .arg(&path);
        let tags = String::from_utf8(supervise(probe, Duration::from_secs(10)).unwrap().stdout)
            .unwrap()
            .to_ascii_lowercase();
        assert!(
            tags.contains("\"kept\"") && tags.contains("\"corrected\""),
            "{extension}: {tags}"
        );
    }
}

#[test]
fn reads_the_ebur128_summary_and_treats_its_floor_as_silence() {
    let log = "[Parsed_ebur128_0] t: 1.1 M: -20.0 S: -20.0 I: -19.0 LUFS\n\
               [Parsed_ebur128_0] Summary:\n\n  Integrated loudness:\n    I:         -9.3 LUFS\n\
               Threshold: -19.4 LUFS\n\n  True peak:\n    Peak:        0.4 dBFS\n";
    assert_eq!(super::tags::parse_loudness(log), Ok(Some((-9.3, 0.4))));
    let silent = "Integrated loudness:\n I: -70.0 LUFS\n True peak:\n Peak: -inf dBFS\n";
    assert_eq!(super::tags::parse_loudness(silent), Ok(None));
    let broken = "Integrated loudness:\n I: -12.0 LUFS\n True peak:\n Peak: -inf dBFS\n";
    assert_eq!(
        super::tags::parse_loudness(broken),
        Err(YoutubeError::InvalidResponse)
    );
    assert_eq!(
        super::tags::parse_loudness("no summary"),
        Err(YoutubeError::InvalidResponse)
    );
}

#[test]
#[ignore = "requires FFmpeg from the development shell"]
fn replaygain_tags_follow_the_format_and_survive_a_retag() {
    let scratch = TempDir::new().unwrap();
    let youtube = Youtube::new("yt-dlp".into(), "ffmpeg".into(), "fpcalc".into(), None);
    let tags = |path: &Path| {
        let mut probe = media_command(Path::new("ffprobe"), scratch.path());
        probe
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags:stream_tags",
                "-of",
                "flat",
            ])
            .arg(path);
        String::from_utf8(supervise(probe, Duration::from_secs(10)).unwrap().stdout)
            .unwrap()
            .to_ascii_lowercase()
    };
    let metadata = parse_track(&json!({"id": "example0001", "title": "Retagged"})).unwrap();
    for (extension, expected) in [
        ("opus", "r128_track_gain"),
        ("flac", "replaygain_track_gain"),
        ("mp3", "replaygain_track_gain"),
    ] {
        let path = scratch.path().join(format!("tone.{extension}"));
        let mut command = media_command(Path::new("ffmpeg"), scratch.path());
        command
            .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
            .args(["sine=frequency=440:duration=3", "-metadata", "artist=Kept"])
            .arg(&path);
        supervise(command, Duration::from_secs(10)).unwrap();
        let (integrated, peak) = youtube.loudness(&path).unwrap().unwrap();
        // FFmpeg's sine source plays at an eighth of full scale.
        assert!(
            (-24.0..-17.0).contains(&integrated),
            "{extension}: {integrated}"
        );
        assert!((-20.0..-16.0).contains(&peak), "{extension}: {peak}");
        assert!(
            youtube
                .write_gain(&path, scratch.path(), integrated, peak)
                .unwrap()
        );
        youtube.retag(&path, &metadata).unwrap();
        let found = tags(&path);
        assert!(
            found.contains(expected) && found.contains("\"kept\""),
            "{extension}: {found}"
        );
    }
    let m4a = scratch.path().join("tone.m4a");
    assert!(
        !youtube
            .write_gain(&m4a, scratch.path(), -14.0, -1.0)
            .unwrap()
    );

    let quiet = scratch.path().join("quiet.opus");
    let mut command = media_command(Path::new("ffmpeg"), scratch.path());
    command
        .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
        .args(["anullsrc=r=48000:cl=stereo", "-t", "2"])
        .arg(&quiet);
    supervise(command, Duration::from_secs(10)).unwrap();
    assert_eq!(youtube.loudness(&quiet), Ok(None));
}

#[test]
fn malformed_identifiers_do_not_start_the_downloader() {
    let youtube = Youtube::new("missing-tool".into(), "".into(), "".into(), None);
    assert_eq!(
        youtube.inspect("--cookies=x"),
        Err(YoutubeError::InvalidInput)
    );
    assert_eq!(
        youtube.playlist("https://private.invalid/"),
        Err(YoutubeError::InvalidInput)
    );
    assert_eq!(youtube.search("x\ny"), Err(YoutubeError::InvalidInput));
}

const SYNTHETIC_JAR: &str = "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n#HttpOnly_.example.invalid\tTRUE\t/\tTRUE\t0\tROTATED\tsynthetic-old\n";
const ROTATED_JAR: &str = "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n#HttpOnly_.example.invalid\tTRUE\t/\tTRUE\t0\tROTATED\tsynthetic-new\n";

fn private_jar(directory: &Path, content: &str) -> PathBuf {
    let path = directory.join("jar.txt");
    fs::write(&path, content).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    path
}

fn rotated_copy(original: &Path, scratch: &Path, content: &str) -> CookieCopy {
    let copy = copy_cookie(original, scratch).unwrap();
    fs::write(copy.file.path(), content).unwrap();
    copy
}

#[test]
fn rotated_cookies_replace_the_private_file_only_when_safe() {
    let home = TempDir::new().unwrap();
    let scratch = TempDir::new().unwrap();
    let jar = private_jar(home.path(), SYNTHETIC_JAR);

    let copy = rotated_copy(&jar, scratch.path(), ROTATED_JAR);
    let stale = b"WARNING: [youtube] The provided YouTube account cookies are no longer valid.";
    assert_eq!(persist_rotated_cookies(&jar, &copy, stale), Ok(false));
    assert_eq!(fs::read_to_string(&jar).unwrap(), SYNTHETIC_JAR);

    let lost = rotated_copy(
        &jar,
        scratch.path(),
        "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n",
    );
    assert_eq!(persist_rotated_cookies(&jar, &lost, b""), Ok(false));
    assert_eq!(fs::read_to_string(&jar).unwrap(), SYNTHETIC_JAR);

    let raced = rotated_copy(&jar, scratch.path(), ROTATED_JAR);
    fs::write(&jar, SYNTHETIC_JAR.replace("synthetic-old", "imported")).unwrap();
    assert_eq!(persist_rotated_cookies(&jar, &raced, b""), Ok(false));
    fs::write(&jar, SYNTHETIC_JAR).unwrap();

    assert_eq!(persist_rotated_cookies(&jar, &copy, b""), Ok(true));
    assert_eq!(fs::read_to_string(&jar).unwrap(), ROTATED_JAR);
    assert_eq!(fs::metadata(&jar).unwrap().mode() & 0o777, 0o600);
    let leftovers = fs::read_dir(home.path()).unwrap().count();
    assert_eq!(leftovers, 1, "the replacement is renamed into place");
}

#[test]
fn a_file_over_the_download_limit_is_reported_as_too_large() {
    let home = TempDir::new().unwrap();
    let fake = home.path().join("fake-yt-dlp");
    fs::write(
        &fake,
        "#!/bin/sh\nfor arg; do\n  case \"$arg\" in\n    --dump-single-json) printf '%s' '{\"id\":\"example0001\",\"title\":\"Rain\",\"duration\":36000}'; exit 0 ;;\n  esac\ndone\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let youtube = Youtube::new(fake, "ffmpeg".into(), "fpcalc".into(), None);
    let track = youtube.inspect("example0001").unwrap();
    assert_eq!(
        download_timeout(track.duration_secs),
        Duration::from_secs(600 + 9000)
    );
    let target = home.path().join("music");
    fs::create_dir(&target).unwrap();
    assert_eq!(
        youtube.download("example0001", &target, &track),
        Err(YoutubeError::TooLarge)
    );
}

#[test]
fn a_rejected_sign_in_is_recorded_until_youtube_accepts_the_cookies_again() {
    let home = TempDir::new().unwrap();
    let jar = private_jar(home.path(), SYNTHETIC_JAR);
    let marker = rejection_marker(&jar);
    let warning = b"WARNING: [youtube] The provided YouTube account cookies are no longer valid.";
    note_sign_in(&jar, warning, true);
    let first = fs::read_to_string(&marker).unwrap();
    note_sign_in(&jar, warning, false);
    assert_eq!(fs::read_to_string(&marker).unwrap(), first);
    note_sign_in(&jar, b"", false);
    assert!(marker.exists(), "a failed call proves nothing");
    note_sign_in(&jar, b"", true);
    assert!(!marker.exists());
}

#[test]
fn download_reuses_the_inspected_info_and_the_private_cache() {
    let home = TempDir::new().unwrap();
    let log = home.path().join("calls.log");
    let fake = home.path().join("fake-yt-dlp");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nfor arg; do\n  case \"$arg\" in\n    --dump-single-json) printf '%s' '{{\"id\":\"example0001\",\"title\":\"Synthetic\"}}'; exit 0 ;;\n    --cookies) cookies=1 ;;\n  esac\ndone\nexit 1\n",
            log = log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let cache = home.path().join("cache");
    fs::create_dir(&cache).unwrap();
    let youtube =
        Youtube::new(fake, "ffmpeg".into(), "fpcalc".into(), None).with_cache_dir(cache.clone());

    assert!(!youtube.remembers("example0001"));
    let track = youtube.inspect("example0001").unwrap();
    assert!(youtube.remembers("example0001") && !youtube.remembers("example0002"));
    let target = home.path().join("music");
    fs::create_dir(&target).unwrap();
    assert!(youtube.download("example0001", &target, &track).is_err());
    assert!(!youtube.remembers("example0001"));
    assert!(youtube.download("example0001", &target, &track).is_err());

    let calls = fs::read_to_string(&log).unwrap();
    let calls: Vec<_> = calls.lines().collect();
    assert_eq!(calls.len(), 3);
    assert!(
        calls
            .iter()
            .all(|call| call.contains(&format!("--cache-dir {}", cache.display())))
    );
    assert!(calls[1].contains("--load-info-json") && !calls[1].contains("watch?v="));
    assert!(!calls[2].contains("--load-info-json") && calls[2].contains("watch?v=example0001"));
}

#[test]
fn an_unexplained_downloader_failure_is_noted_without_private_values() {
    let home = TempDir::new().unwrap();
    let fake = home.path().join("fake-yt-dlp");
    fs::write(
        &fake,
        "#!/bin/sh\nprintf 'WARNING: ignored\\nERROR: [youtube] example0001: Requested format is not available https://example.invalid/v?sig=private-value token=private-value\\n' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let notes = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&notes);
    let youtube = Youtube::new(fake, "ffmpeg".into(), "fpcalc".into(), None).with_notes(Arc::new(
        move |line: &str| sink.lock().unwrap().push(line.to_owned()),
    ));

    assert_eq!(
        youtube.inspect("example0001").unwrap_err(),
        YoutubeError::Temporary
    );
    assert_eq!(
        *notes.lock().unwrap(),
        vec![
            "yt-dlp: ERROR: [youtube] example0001: Requested format is not available https://example.invalid/v token=…"
        ]
    );
}
