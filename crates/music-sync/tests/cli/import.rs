//! Taking in a messy Incoming folder of real audio files made with FFmpeg.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use super::support::{Sandbox, success};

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

pub(super) fn tags(path: &Path) -> String {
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
fn taking_in_a_messy_incoming_folder_deduplicates_maps_playlists_and_survives_a_move() {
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
    let library = sandbox.dir.path().join("state/Music");
    let old = library.join("Incoming");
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
        old.join("_playlists/Peace Mix.m3u8"),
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
    let incoming = || {
        let done = media(&["library", "incoming"]);
        String::from_utf8(done.stdout).unwrap()
    };
    let in_library = |root: &Path| {
        tree(root)
            .into_iter()
            .filter(|(path, _)| !path.starts_with(root.join("Incoming")))
            .collect::<BTreeMap<_, _>>()
    };

    let done = media(&["library", "incoming"]);
    assert_eq!(
        done.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let done = String::from_utf8(done.stdout).unwrap();
    assert!(done.starts_with("Taken in from"), "{done}");
    assert_eq!(count(&done, "Audio files"), 6, "{done}");
    assert_eq!(count(&done, "Recordings"), 3, "{done}");
    assert_eq!(count(&done, "Added"), 3, "{done}");
    assert_eq!(count(&done, "Duplicates"), 2, "{done}");
    assert_eq!(count(&done, "Without YouTube ID"), 2, "{done}");
    assert_eq!(count(&done, "Metadata refresh at next sync"), 2, "{done}");
    assert!(
        done.contains("Playlist Road Trip: 4 of 5 entries matched, 1 missing"),
        "{done}"
    );
    assert!(
        done.contains("Playlist Peace Mix: 1 of 1 entries matched, 0 missing"),
        "{done}"
    );
    for problem in [
        "broken.mp3: No readable audio stream",
        "half.opus.part: Incomplete download",
        "link.m4a: Symbolic link not followed",
        "Shorter than another copy; likely incomplete",
        "Older copy of playlist Road Trip ignored",
    ] {
        assert!(done.contains(problem), "{problem} missing from {done}");
    }
    assert!(!done.contains("notes.txt"));
    // What the library now holds leaves the folder; what it could not take stays.
    let left: Vec<String> = tree(&old)
        .into_keys()
        .map(|path| path.strip_prefix(&old).unwrap().display().to_string())
        .collect();
    assert_eq!(
        left,
        [
            ".ndignore",
            "junk/broken.mp3",
            "junk/half.opus.part",
            "junk/notes.txt",
        ],
        "{left:?}"
    );
    assert!(!old.join("peace").exists(), "emptied folders are tidied up");

    let files = in_library(&library);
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
    assert!(library.join("_playlists/Peace Mix.m3u").is_file());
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
        names.iter().any(|name| name.starts_with("Tracks/lo/local-")
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "flac")),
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

    // A copy of a track the library holds is recognised and leaves the folder too.
    fs::create_dir_all(old.join("again")).unwrap();
    fs::copy(
        library.join(format!("Tracks/AA/{A}.opus")),
        old.join(format!("again/{A}.opus")),
    )
    .unwrap();
    let again = incoming();
    assert_eq!(count(&again, "Added"), 0, "{again}");
    assert_eq!(count(&again, "Already in library"), 1, "{again}");
    assert!(!old.join("again").exists(), "{again}");
    assert_eq!(sandbox.ok(&["playlist", &road, "show"]), entries);
    assert_eq!(in_library(&library).len(), 5);

    let moved = media(&["library", "path", "new home"]);
    let moved = success(moved);
    assert!(moved.contains("3 files moved, 0 copies left"), "{moved}");
    assert!(
        in_library(&library).is_empty(),
        "the old library keeps only its Incoming folder"
    );
    assert!(
        !library.join("Tracks").exists(),
        "empty folders are tidied up"
    );
    let new_home = sandbox.dir.path().join("new home");
    let moved_files = in_library(&new_home);
    assert_eq!(
        moved_files.values().collect::<Vec<_>>(),
        files.values().collect::<Vec<_>>(),
        "moved files are byte-identical"
    );
    let after_move = incoming();
    assert_eq!(after_move, "The Incoming folder holds no music.\n");
    assert!(new_home.join("Incoming/.ndignore").is_file());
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
