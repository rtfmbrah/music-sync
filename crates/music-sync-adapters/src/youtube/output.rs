//! What yt-dlp prints: the JSON of playlists and videos, and its error messages.

use std::path::{Path, PathBuf};

use serde_json::Value;
use url::Url;

use super::tags::audio_extension;
use super::{Playlist, PlaylistEntry, Track, YoutubeError, regular_file};

pub(super) fn valid_id(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(super) fn watch_url(id: &str) -> Result<String, YoutubeError> {
    if !valid_id(id, 11, 11) {
        return Err(YoutubeError::InvalidInput);
    }
    Ok(format!("https://music.youtube.com/watch?v={id}"))
}

pub(super) fn parse_playlist(
    id: &str,
    response: &Value,
    suspicious: bool,
) -> Result<Playlist, YoutubeError> {
    if response["id"].as_str() != Some(id) {
        return Err(YoutubeError::InvalidResponse);
    }
    let raw = response["entries"]
        .as_array()
        .ok_or(YoutubeError::InvalidResponse)?;
    let total = response["playlist_count"]
        .as_u64()
        .and_then(|count| usize::try_from(count).ok());
    let mut complete = !suspicious && total.is_none_or(|count| count == raw.len());
    let entries = raw
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let ordinal = index + 1;
            if item["playlist_index"]
                .as_u64()
                .is_some_and(|position| position != ordinal as u64)
            {
                complete = false;
            }
            let video_id = item["id"]
                .as_str()
                .filter(|video| valid_id(video, 11, 11))
                .map(str::to_owned);
            let title = text(item, "title", 512);
            let placeholder = title.as_deref().is_some_and(|title| {
                matches!(
                    title.to_ascii_lowercase().as_str(),
                    "[private video]" | "[deleted video]" | "[unavailable video]"
                )
            });
            let unavailable = video_id.is_none()
                || placeholder
                || matches!(
                    item["availability"].as_str(),
                    Some("private" | "premium_only" | "subscriber_only" | "needs_auth")
                );
            let occurrence_id = item["setVideoId"]
                .as_str()
                .or_else(|| item["playlist_item_id"].as_str())
                .filter(|entry_id| valid_id(entry_id, 1, 200))
                .map(str::to_owned);
            PlaylistEntry {
                ordinal,
                video_id,
                occurrence_id,
                title,
                channel: text(item, "channel", 512).or_else(|| text(item, "uploader", 512)),
                duration_secs: item["duration"]
                    .as_f64()
                    .filter(|duration| (1.0..=86_400.0).contains(duration))
                    .and_then(crate::whole),
                unavailable,
            }
        })
        .collect();
    let thumbnail = response["thumbnails"]
        .as_array()
        .and_then(|images| {
            images
                .iter()
                .rev()
                .find_map(|image| image_url(&image["url"]))
        })
        .or_else(|| image_url(&response["thumbnail"]));
    Ok(Playlist {
        id: id.into(),
        title: text(response, "title", 512).unwrap_or_else(|| id.into()),
        thumbnail,
        entries,
        total,
        complete,
        hidden_unavailable: 0,
    })
}

pub(super) fn image_url(value: &Value) -> Option<String> {
    let raw = value.as_str().filter(|url| url.len() <= 4096)?;
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(
            url.host_str(),
            Some(
                "i.ytimg.com"
                    | "i9.ytimg.com"
                    | "yt3.ggpht.com"
                    | "lh3.googleusercontent.com"
                    | "lh4.googleusercontent.com"
                    | "lh5.googleusercontent.com"
                    | "lh6.googleusercontent.com"
            )
        )
    {
        return None;
    }
    Some(raw.into())
}

pub(super) fn parse_track(response: &Value) -> Result<Track, YoutubeError> {
    let id = response["id"]
        .as_str()
        .filter(|id| valid_id(id, 11, 11))
        .ok_or(YoutubeError::InvalidResponse)?;
    let video_title = text(response, "title", 512);
    let uploader = text(response, "uploader", 512).or_else(|| text(response, "channel", 512));
    let structured_artist = joined(response, "artist", "artists");
    let structured_title = text(response, "track", 512);
    let split_label = video_title
        .as_deref()
        .and_then(|title| title.split_once(" - "))
        .filter(|(artist, title)| !artist.trim().is_empty() && !title.trim().is_empty());
    let title = structured_title
        .or_else(|| {
            structured_artist
                .is_none()
                .then_some(split_label)
                .flatten()
                .map(|(_, title)| title.trim().to_owned())
        })
        .or_else(|| video_title.clone())
        .ok_or(YoutubeError::InvalidResponse)?;
    let album = text(response, "album", 512);
    let artist = structured_artist
        .or_else(|| split_label.map(|(artist, _)| artist.trim().to_owned()))
        .or_else(|| {
            uploader
                .as_deref()
                .map(|name| name.strip_suffix(" - Topic").unwrap_or(name).into())
        });
    let album_audio = album.is_some()
        && (uploader
            .as_deref()
            .is_some_and(|name| name.ends_with(" - Topic"))
            || response["description"].as_str().is_some_and(|description| {
                description.lines().any(|line| {
                    line.trim()
                        .eq_ignore_ascii_case("Auto-generated by YouTube.")
                })
            }));
    let variant_hint = video_title
        .filter(|title| is_variant(title))
        .or_else(|| is_variant(&title).then(|| title.clone()));
    Ok(Track {
        id: id.into(),
        title,
        artist,
        album,
        album_artist: joined(response, "album_artist", "album_artists"),
        genre: joined(response, "genre", "genres"),
        duration_secs: response["duration"].as_f64().and_then(crate::whole),
        year: response["release_year"]
            .as_u64()
            .and_then(|year| u16::try_from(year).ok())
            .or_else(|| {
                response["release_date"]
                    .as_str()
                    .and_then(|date| date.get(..4))
                    .and_then(|year| year.parse().ok())
            })
            .filter(|year| (1000..=9999).contains(year)),
        track_number: number(response, "track_number"),
        disc_number: number(response, "disc_number"),
        lyrics: lyrics(response, "synced_lyrics").or_else(|| lyrics(response, "lyrics")),
        variant_hint,
        album_audio,
    })
}

pub(super) fn is_variant(title: &str) -> bool {
    let title = title.to_lowercase();
    [
        "radio edit",
        "extended mix",
        "sped up",
        "slowed down",
        "live at",
        "live from",
    ]
    .iter()
    .any(|phrase| title.contains(phrase))
        || title.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "remix"
                    | "bootleg"
                    | "mashup"
                    | "live"
                    | "edit"
                    | "remaster"
                    | "instrumental"
                    | "acoustic"
                    | "slowed"
                    | "nightcore"
            )
        })
}

pub(super) fn text(value: &Value, key: &str, limit: usize) -> Option<String> {
    let string = value[key].as_str()?.trim();
    if string.is_empty() {
        return None;
    }
    Some(
        string
            .chars()
            .take(limit)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect(),
    )
}

pub(super) fn lyrics(value: &Value, key: &str) -> Option<String> {
    let string = value[key].as_str()?.trim();
    if string.is_empty() || string.len() > 16_384 {
        return None;
    }
    Some(
        string
            .chars()
            .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect(),
    )
}

fn joined(value: &Value, single: &str, multiple: &str) -> Option<String> {
    text(value, single, 512).or_else(|| {
        let names = value[multiple]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("; ");
        let names: String = names
            .chars()
            .filter(|c| !c.is_control())
            .take(512)
            .collect();
        (!names.trim().is_empty()).then_some(names)
    })
}

pub(super) fn number(value: &Value, key: &str) -> Option<u32> {
    value[key].as_u64().and_then(|num| u32::try_from(num).ok())
}

pub(crate) fn json(output: &[u8]) -> Result<Value, YoutubeError> {
    serde_json::from_slice(output).map_err(|_| YoutubeError::InvalidResponse)
}

pub(super) fn download_path(directory: &Path, stdout: &[u8]) -> Result<PathBuf, YoutubeError> {
    let value = json(stdout)?;
    let reported = Path::new(value.as_str().ok_or(YoutubeError::InvalidResponse)?);
    let extension = audio_extension(reported).ok_or(YoutubeError::InvalidResponse)?;
    let expected = directory.join(format!("download.{extension}"));
    if reported != expected {
        return Err(YoutubeError::InvalidResponse);
    }
    regular_file(reported)?;
    Ok(expected)
}

pub(super) fn partial_warning(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    [
        "incomplete data",
        "failed to download api page",
        "unable to download api page",
        "unable to download webpage",
        "not all videos",
        "unable to extract playlist",
    ]
    .iter()
    .any(|warning| stderr.contains(warning))
}

/// YouTube omits unavailable entries from some playlists and reports only their count
/// ("YouTube said: INFO - 4 unavailable videos are hidden"). The listed entries remain a
/// consistent snapshot; the hidden ones are reported separately so they are never read as removals.
pub(super) fn hidden_unavailable(stderr: &[u8]) -> usize {
    String::from_utf8_lossy(stderr)
        .to_ascii_lowercase()
        .lines()
        .filter_map(|line| {
            let (count, _) = line
                .split_once(" unavailable videos are hidden")
                .or_else(|| line.split_once(" unavailable video is hidden"))?;
            count
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<usize>()
                .ok()
        })
        .sum()
}

/// yt-dlp's last error line, short and without values that could be private: query
/// strings, `name=value` pairs and control characters are dropped.
pub(super) fn tool_reason(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .rev()
        .find(|line| line.starts_with("ERROR:"))
        .or_else(|| text.lines().rev().find(|line| !line.trim().is_empty()))?;
    let words: Vec<String> = line
        .split_whitespace()
        .map(|word| {
            let word = word.split_once('?').map_or(word, |(path, _)| path);
            match word.split_once('=') {
                Some((name, _)) => format!("{name}=…"),
                None => word.to_owned(),
            }
        })
        .collect();
    let reason: String = words
        .join(" ")
        .chars()
        .filter(|character| !character.is_control())
        .take(200)
        .collect();
    (!reason.is_empty()).then_some(reason)
}

pub(super) fn provider_error(stderr: &[u8]) -> YoutubeError {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    // yt-dlp can emit a stale-cookie warning before a separate fatal error.
    let errors = stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("error:"))
        .collect::<Vec<_>>();
    let mentions = |patterns: &[&str]| {
        patterns.iter().any(|phrase| {
            if errors.is_empty() {
                stderr.contains(phrase)
            } else {
                errors.iter().any(|line| line.contains(phrase))
            }
        })
    };
    if mentions(&[
        "http error 429",
        "too many requests",
        "rate-limit",
        "rate limit",
        "this content isn't available, try again later",
    ]) {
        YoutubeError::Throttled
    } else if mentions(&["not a bot", "automated queries", "unusual traffic"]) {
        YoutubeError::Verification
    } else if mentions(&[
        "private video",
        "video unavailable",
        "video has been removed",
        "not available in your country",
        "live event will begin",
        "members-only",
        "has been terminated",
        "http error 404",
        "no longer available",
        "sign in to confirm your age",
        "age-restricted",
    ]) {
        YoutubeError::Unavailable
    } else if mentions(&["does not look like a netscape"]) {
        YoutubeError::CookieFile
    } else if mentions(&[
        "sign in to confirm",
        "sign in to view",
        "sign in if",
        "cookies are no longer valid",
        "http error 401",
        "login required",
        "playlist is private",
        "private playlist",
    ]) {
        YoutubeError::Authentication
    } else if mentions(&["timed out", "timeout"]) {
        YoutubeError::Timeout
    } else if mentions(&[
        "ffmpeg not found",
        "ffprobe not found",
        "no supported javascript runtime",
    ]) {
        YoutubeError::ToolUnavailable
    } else {
        YoutubeError::Temporary
    }
}
