//! Identity evidence and naming rules for importing an existing music folder.
//!
//! Folder layouts and file names are arbitrary. A YouTube video ID is accepted only from an
//! explicit marker or URL, or from a bare token that looks machine-generated, so ordinary
//! eleven-letter words are not mistaken for IDs.

use crate::{Kind, Link, video_id};

fn id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

/// Real YouTube IDs almost always contain a digit or mix cases irregularly; words such as
/// `Celebration` or `my_old_song` do not.
fn looks_generated(id: &str) -> bool {
    let upper = id.bytes().filter(u8::is_ascii_uppercase).count();
    let lower = id.bytes().filter(u8::is_ascii_lowercase).count();
    let separator = id.bytes().any(|byte| matches!(byte, b'-' | b'_'));
    id.bytes().any(|byte| byte.is_ascii_digit())
        || (upper >= 1 && lower >= 1 && (upper >= 2 || separator))
}

/// The eleven-byte ID at `start`, if it is not part of a longer token.
fn id_at(text: &str, start: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let end = start.checked_add(11)?;
    let id = text.get(start..end)?;
    let bounded = bytes.get(end).is_none_or(|next| !id_byte(*next));
    (video_id(id) && bounded).then_some(id)
}

fn find_all<'a>(haystack: &'a str, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
    haystack
        .match_indices(needle)
        .map(move |(index, _)| index + needle.len())
}

/// The video ID in a file name without extension, e.g. `027 - Song [youtube-cTpvirQ-hPA]`,
/// `Song [cTpvirQ-hPA]`, `cTpvirQ-hPA` or `Song-cTpvirQ-hPA`.
pub fn video_id_from_name(stem: &str) -> Option<String> {
    let lower = stem.to_ascii_lowercase();
    for marker in ["youtube-", "youtube_", "youtube ", "yt-"] {
        for start in find_all(&lower, marker) {
            if let Some(id) = id_at(stem, start) {
                return Some(id.to_owned());
            }
        }
    }
    if let Some(id) = video_id_from_text(stem) {
        return Some(id);
    }
    let bracketed = stem.char_indices().filter_map(|(index, open)| {
        let close = match open {
            '[' => ']',
            '(' => ')',
            _ => return None,
        };
        let start = index + 1;
        let id = id_at(stem, start)?;
        (stem[start + 11..].starts_with(close)).then_some(id)
    });
    if let Some(id) = bracketed.into_iter().find(|id| looks_generated(id)) {
        return Some(id.to_owned());
    }
    if video_id(stem) && looks_generated(stem) {
        return Some(stem.to_owned());
    }
    let tail = stem.len().checked_sub(11)?;
    let separated = tail > 0 && matches!(stem.as_bytes()[tail - 1], b'-' | b' ' | b'.');
    stem.get(tail..)
        .filter(|id| separated && video_id(id) && looks_generated(id))
        .map(str::to_owned)
}

/// The video ID of a YouTube URL inside free text such as a comment or `purl` tag.
pub fn video_id_from_text(text: &str) -> Option<String> {
    if !text.to_ascii_lowercase().contains("youtu") {
        return None;
    }
    [
        "watch?v=",
        "&v=",
        "youtu.be/",
        "/shorts/",
        "/embed/",
        "/live/",
    ]
    .into_iter()
    .flat_map(|marker| find_all(text, marker))
    .find_map(|start| id_at(text, start))
    .map(str::to_owned)
}

/// The video ID of an M3U line that is a YouTube URL.
pub fn video_id_from_url(line: &str) -> Option<String> {
    Link::parse(Kind::Track, line.trim()).map(|link| link.id)
}

/// A readable title and optional artist from a file name, used only when tags have none.
pub fn title_from_name(stem: &str) -> (Option<String>, String) {
    let mut text = stem.to_owned();
    if let Some(id) = video_id_from_name(stem) {
        for wrapped in [
            format!("[youtube-{id}]"),
            format!("[youtube_{id}]"),
            format!("[{id}]"),
            format!("({id})"),
            format!("youtube-{id}"),
            id.clone(),
        ] {
            text = text.replace(&wrapped, " ");
        }
    }
    let trimmed = text.trim_start();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let rest = trimmed[digits..].trim_start();
    if (1..=4).contains(&digits) && rest.starts_with(['-', '.', ')', '_']) {
        text = rest[1..].to_owned();
    }
    let title = text
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c.is_whitespace())
        .to_owned();
    let title = if title.is_empty() {
        stem.trim().to_owned()
    } else {
        title
    };
    match title.split_once(" - ") {
        Some((artist, song)) if !song.contains(" - ") && !artist.is_empty() && !song.is_empty() => {
            (Some(artist.trim().to_owned()), song.trim().to_owned())
        }
        _ => (None, title),
    }
}

/// A key that matches playlist names written with different spacing, case or punctuation,
/// such as `DJ-Mix`, `DJ Mix` and `dj_mix`.
pub fn playlist_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Preference between copies of the same recording: lossless, then Opus, Vorbis, AAC, MP3.
pub fn codec_rank(codec: &str) -> u8 {
    match codec {
        "flac" | "alac" => 6,
        codec if codec.starts_with("pcm_") => 5,
        "opus" => 4,
        "vorbis" => 3,
        "aac" => 2,
        "mp3" => 1,
        _ => 0,
    }
}

/// The container a stream is copied into without recoding, or `None` if unsupported.
pub fn container_for(codec: &str) -> Option<&'static str> {
    match codec {
        "opus" => Some("opus"),
        "vorbis" => Some("ogg"),
        "aac" | "alac" => Some("m4a"),
        "mp3" => Some("mp3"),
        "flac" => Some("flac"),
        codec if codec.starts_with("pcm_") => Some("wav"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_come_from_the_naming_schemes_of_earlier_downloaders() {
        for (name, id) in [
            (
                "027 - You Don't Own Me [youtube-cTpvirQ-hPA]",
                "cTpvirQ-hPA",
            ),
            (
                "066 - Those Years Are Over [youtube-eOA5-AsRKC0]",
                "eOA5-AsRKC0",
            ),
            ("-B19u9tHnIs", "-B19u9tHnIs"),
            ("ACiqANehehs", "ACiqANehehs"),
            ("Song Title [dQw4w9WgXcQ]", "dQw4w9WgXcQ"),
            ("Song Title (dQw4w9WgXcQ)", "dQw4w9WgXcQ"),
            ("Song Title-dQw4w9WgXcQ", "dQw4w9WgXcQ"),
            ("Song Title youtube_dQw4w9WgXcQ extra", "dQw4w9WgXcQ"),
            (
                "Best of lofi hip hop 2021 ✨ [beats to relax⧸study to] [youtube-n61ULEU7CO0]",
                "n61ULEU7CO0",
            ),
            ("lowercaseid [youtube-abcdefghijk]", "abcdefghijk"),
            ("Song https://youtu.be/dQw4w9WgXcQ", "dQw4w9WgXcQ"),
        ] {
            assert_eq!(video_id_from_name(name).as_deref(), Some(id), "{name}");
        }
    }

    #[test]
    fn ordinary_words_and_longer_tokens_are_not_ids() {
        for name in [
            "Celebration",
            "Celebration [Celebration]",
            "my_old_song",
            "Song [my_old_song]",
            "THUNDERSTRK",
            "01 - Song (Instrumental)",
            "Song [youtube-dQw4w9WgXcQx]",
            "Song [dQw4w9WgXcQx]",
            "Track 12",
            "",
        ] {
            assert_eq!(video_id_from_name(name), None, "{name}");
        }
    }

    #[test]
    fn ids_in_tags_need_a_youtube_url() {
        assert_eq!(
            video_id_from_text("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=x").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            video_id_from_text(
                "Source: https://music.youtube.com/watch?feature=share&v=dQw4w9WgXcQ"
            )
            .as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            video_id_from_text("watch?v=dQw4w9WgXcQ on example.test"),
            None
        );
        assert_eq!(video_id_from_text("Recorded live 2021"), None);
        assert_eq!(
            video_id_from_url(" https://youtu.be/dQw4w9WgXcQ ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            video_id_from_url("https://example.test/watch?v=dQw4w9WgXcQ"),
            None
        );
    }

    #[test]
    fn titles_from_names_drop_numbers_and_ids() {
        assert_eq!(
            title_from_name("027 - You Don't Own Me [youtube-cTpvirQ-hPA]"),
            (None, "You Don't Own Me".into())
        );
        assert_eq!(
            title_from_name("03. Some Artist - A Song"),
            (Some("Some Artist".into()), "A Song".into())
        );
        assert_eq!(title_from_name("A - B - C"), (None, "A - B - C".into()));
        assert_eq!(title_from_name("1999"), (None, "1999".into()));
        assert_eq!(title_from_name("dQw4w9WgXcQ"), (None, "dQw4w9WgXcQ".into()));
        assert_eq!(title_from_name("my_old_song"), (None, "my old song".into()));
    }

    #[test]
    fn playlist_keys_ignore_spacing_case_and_punctuation() {
        assert_eq!(playlist_key("DJ-Mix"), playlist_key("DJ Mix"));
        assert_eq!(playlist_key("nightdrive"), playlist_key("night drive"));
        assert_eq!(playlist_key("peace"), playlist_key("p e a c e"));
        assert_ne!(playlist_key("Daily"), playlist_key("Daily 2"));
    }

    #[test]
    fn codec_preference_and_containers_avoid_recoding() {
        assert!(codec_rank("opus") > codec_rank("aac"));
        assert!(codec_rank("flac") > codec_rank("opus"));
        assert!(codec_rank("aac") > codec_rank("mp3"));
        assert_eq!(codec_rank("wmav2"), 0);
        assert_eq!(container_for("opus"), Some("opus"));
        assert_eq!(container_for("aac"), Some("m4a"));
        assert_eq!(container_for("pcm_s16le"), Some("wav"));
        assert_eq!(container_for("wmav2"), None);
    }
}
