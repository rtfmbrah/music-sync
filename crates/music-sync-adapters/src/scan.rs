//! Reads a folder of audio files the owner added: their tags and sidecar `.lrc` lyrics.
//! Nothing in the folder is changed.

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use music_sync_app::{
    model::{ImportFile, ImportScan, Problem},
    ports::{Error, Result},
};
use music_sync_core::{
    Metadata,
    import::{video_id_from_name, video_id_from_text},
};
use serde_json::Value;
use tempfile::TempDir;

use crate::youtube::{json, media_command, supervise};

const AUDIO: &[&str] = &[
    "opus", "ogg", "oga", "m4a", "mp4", "m4b", "aac", "mp3", "flac", "wav", "webm", "weba", "mka",
    "wma", "aif", "aiff",
];
const INCOMPLETE: &[&str] = &["part", "ytdl", "temp"];
const TEXT_LIMIT: u64 = 4 * 1024 * 1024;
const LYRICS_LIMIT: usize = 64 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

fn extension(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn problem(path: &Path, reason: &str) -> Problem {
    Problem {
        path: path.to_string_lossy().into_owned(),
        reason: reason.into(),
    }
}

fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(TEXT_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// Lists the regular files below `folder` in a stable order. Symbolic links are not followed
/// and `skip` directories (the managed library and its staging area) are left out.
fn walk(folder: &Path, skip: &[PathBuf], problems: &mut Vec<Problem>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            problems.push(problem(&directory, "Folder could not be read"));
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries.into_iter().rev() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !skip.contains(&path) => pending.push(path),
                Ok(kind) if kind.is_file() => files.push(path),
                Ok(kind) if kind.is_symlink() => {
                    problems.push(problem(&path, "Symbolic link not followed"));
                }
                _ => {}
            }
        }
    }
    files.sort();
    files
}

struct Probe {
    codec: String,
    bitrate_kbps: u32,
    duration_secs: Option<u32>,
    tags: BTreeMap<String, String>,
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_str()
        .and_then(|text| text.parse().ok())
        .or_else(|| value.as_f64())
}

fn probe(ffprobe: &Path, scratch: &Path, path: &Path) -> Option<Probe> {
    let mut command = media_command(ffprobe, scratch);
    command
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path);
    let output = supervise(command, PROBE_TIMEOUT).ok()?;
    parse_probe(&json(&output.stdout).ok()?)
}

/// Maps ffprobe's JSON to the first audio stream, its duration and all tags. Cover images
/// appear as video streams and are ignored.
fn parse_probe(value: &Value) -> Option<Probe> {
    let stream = value["streams"]
        .as_array()?
        .iter()
        .find(|stream| stream["codec_type"] == "audio")?;
    let format = &value["format"];
    let mut tags = BTreeMap::new();
    for source in [&format["tags"], &stream["tags"]] {
        for (key, text) in source.as_object().into_iter().flatten() {
            if let Some(text) = text.as_str() {
                tags.insert(key.to_ascii_lowercase(), text.to_owned());
            }
        }
    }
    let duration = number(&stream["duration"])
        .or_else(|| number(&format["duration"]))
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < 1e7);
    let bitrate = number(&stream["bit_rate"]).or_else(|| number(&format["bit_rate"]));
    Some(Probe {
        codec: stream["codec_name"].as_str()?.to_owned(),
        bitrate_kbps: bitrate
            .and_then(|bits| crate::whole(bits / 1000.0))
            .unwrap_or(0),
        duration_secs: duration.and_then(crate::whole),
        tags,
    })
}

fn clean(text: &str, limit: usize) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn first_number(text: &str) -> Option<u32> {
    text.trim()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn lyrics_text(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .replace("\r\n", "\n");
    let text = text.trim();
    (!text.is_empty() && text.len() <= LYRICS_LIMIT).then(|| text.to_owned())
}

/// Tags as metadata. Sidecar lyrics win over embedded ones because players wrote them last.
fn metadata(tags: &BTreeMap<String, String>, sidecar: Option<String>) -> Metadata {
    let tag = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| tags.get(*key))
            .and_then(|t| clean(t, 512))
    };
    let embedded = tags
        .iter()
        .find(|(key, _)| key.starts_with("lyrics") || *key == "unsyncedlyrics" || *key == "©lyr")
        .and_then(|(_, text)| lyrics_text(text));
    Metadata {
        title: tag(&["title"]).unwrap_or_default(),
        artist: tag(&["artist", "artists"]),
        album: tag(&["album"]),
        album_artist: tag(&["album_artist", "albumartist", "album artist"]),
        genre: tag(&["genre"]),
        duration_secs: None,
        year: tag(&["date", "year", "originaldate"])
            .and_then(|date| date.get(..4).and_then(|year| year.parse().ok()))
            .filter(|year| (1000..=9999).contains(year)),
        track_number: tag(&["track", "tracknumber"]).and_then(|t| first_number(&t)),
        disc_number: tag(&["disc", "discnumber"]).and_then(|t| first_number(&t)),
        lyrics: sidecar.or(embedded),
        variant_hint: None,
    }
}

fn audio_file(path: PathBuf, probe: Probe) -> ImportFile {
    let sidecar = read_text(&path.with_extension("lrc")).and_then(|text| lyrics_text(&text));
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let video_id = [
        "purl",
        "comment",
        "description",
        "synopsis",
        "url",
        "website",
    ]
    .iter()
    .filter_map(|key| probe.tags.get(*key))
    .find_map(|text| video_id_from_text(text))
    .or_else(|| video_id_from_name(&stem));
    ImportFile {
        metadata: metadata(&probe.tags, sidecar),
        codec: probe.codec,
        bitrate_kbps: probe.bitrate_kbps,
        duration_secs: probe.duration_secs,
        video_id,
        path,
    }
}

pub(crate) fn scan(ffprobe: &Path, folder: &Path, skip: &[PathBuf]) -> Result<ImportScan> {
    let folder = folder.canonicalize().map_err(|_| Error::NotFound)?;
    if !folder.is_dir() {
        return Err(Error::Invalid);
    }
    let scratch = TempDir::new().map_err(|_| Error::Storage)?;
    let mut result = ImportScan::default();
    for path in walk(&folder, skip, &mut result.skipped) {
        let kind = extension(&path);
        if AUDIO.contains(&kind.as_str()) {
            match probe(ffprobe, scratch.path(), &path) {
                Some(probe) => result.files.push(audio_file(path, probe)),
                None => result
                    .skipped
                    .push(problem(&path, "No readable audio stream")),
            }
        } else if INCOMPLETE.contains(&kind.as_str()) {
            result.skipped.push(problem(&path, "Incomplete download"));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn probe_json_uses_the_audio_stream_and_merges_tags() {
        let value = json!({
            "streams": [
                {"codec_type": "video", "codec_name": "mjpeg"},
                {"codec_type": "audio", "codec_name": "opus", "duration": "201.4",
                 "tags": {"TITLE": "Song", "LYRICS": "[00:01.00]line"}}
            ],
            "format": {"bit_rate": "160123", "tags": {"artist": "Artist", "DATE": "2019-04-01",
                       "track": "3/12", "comment": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}}
        });
        let probe = parse_probe(&value).unwrap();
        assert_eq!(probe.codec, "opus");
        assert_eq!(probe.bitrate_kbps, 160);
        assert_eq!(probe.duration_secs, Some(201));
        let file = audio_file(PathBuf::from("/nonexistent/whatever.opus"), probe);
        assert_eq!(file.video_id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(file.metadata.title, "Song");
        assert_eq!(file.metadata.artist.as_deref(), Some("Artist"));
        assert_eq!(file.metadata.year, Some(2019));
        assert_eq!(file.metadata.track_number, Some(3));
        assert_eq!(file.metadata.lyrics.as_deref(), Some("[00:01.00]line"));
        assert!(parse_probe(&json!({"streams": [{"codec_type": "video"}]})).is_none());
    }

    #[test]
    fn the_walk_skips_the_library_links_and_unknown_files_in_a_stable_order() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for path in [
            "b/2.opus",
            "a/1.opus",
            "library/Tracks/x.opus",
            "a/cover.jpg",
            "a/x.part",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        std::os::unix::fs::symlink(root.join("a"), root.join("loop")).unwrap();
        let mut problems = Vec::new();
        let files = walk(&root, &[root.join("library")], &mut problems);
        let names: Vec<_> = files
            .iter()
            .map(|path| {
                path.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["a/1.opus", "a/cover.jpg", "a/x.part", "b/2.opus"]);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].reason.contains("Symbolic link"));
    }

    #[test]
    fn lyrics_and_numbers_are_cleaned() {
        assert_eq!(lyrics_text("\u{0}a\r\nb\n"), Some("a\nb".into()));
        assert_eq!(lyrics_text("   "), None);
        assert_eq!(first_number("07/10"), Some(7));
        let tags = BTreeMap::from([("unsyncedlyrics".to_owned(), "embedded".to_owned())]);
        assert_eq!(metadata(&tags, None).lyrics.as_deref(), Some("embedded"));
        assert_eq!(
            metadata(&tags, Some("sidecar".into())).lyrics.as_deref(),
            Some("sidecar")
        );
    }
}
