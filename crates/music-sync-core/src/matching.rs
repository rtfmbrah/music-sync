//! Heuristics that decide whether two videos carry the same song, version or release.

use std::collections::BTreeSet;

use super::Metadata;

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn variant_tokens(metadata: &Metadata) -> Vec<String> {
    let tokens = words(&format!(
        "{} {}",
        metadata.title,
        metadata.variant_hint.as_deref().unwrap_or("")
    ));
    [
        "remix",
        "mix",
        "edit",
        "live",
        "acoustic",
        "instrumental",
        "karaoke",
        "extended",
        "sped",
        "slowed",
        "nightcore",
        "bootleg",
        "cover",
    ]
    .into_iter()
    .filter(|flag| tokens.iter().any(|token| token == flag))
    .map(str::to_owned)
    .collect()
}

fn is_remaster(word: &str) -> bool {
    matches!(word, "remaster" | "remastered")
}

/// Whether a bracket or a part after " - " only notes the release: "(2013 Remaster)",
/// "- Remastered 2009", "(Single Version)" or "(Mono)" carry the same recording.
fn release_note(text: &str) -> bool {
    let words = words(text);
    words.iter().any(|word| is_remaster(word))
        || !words.is_empty()
            && words.iter().all(|word| {
                matches!(
                    word.as_str(),
                    "album" | "single" | "version" | "mono" | "stereo" | "edition" | "deluxe"
                ) || word.len() == 4 && word.bytes().all(|byte| byte.is_ascii_digit())
            })
            && words
                .iter()
                .any(|word| !word.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The title without its release notes, which name the same song.
fn without_release_notes(title: &str) -> String {
    let note = release_note;
    let mut kept = String::new();
    let mut rest = title;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest[start..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(length) = rest[start..].find(close) else {
            break;
        };
        let end = start + length + close.len_utf8();
        kept.push_str(&rest[..start]);
        if !note(&rest[start..end]) {
            kept.push_str(&rest[start..end]);
        }
        rest = &rest[end..];
    }
    kept.push_str(rest);
    let mut parts = kept.split(" - ");
    let first = parts.next().unwrap_or_default().to_owned();
    parts
        .filter(|part| !note(part))
        .fold(first, |title, part| format!("{title} - {part}"))
}

fn clean_title(title: &str) -> Vec<String> {
    let mut result = words(&without_release_notes(title));
    result.retain(|word| !is_remaster(word));
    for suffix in [
        &["official", "music", "video"][..],
        &["official", "video"],
        &["music", "video"],
        &["official", "audio"],
        &["lyric", "video"],
        &["lyrics"],
    ] {
        if result.len() > suffix.len()
            && result
                .iter()
                .rev()
                .take(suffix.len())
                .map(String::as_str)
                .eq(suffix.iter().rev().copied())
        {
            result.truncate(result.len() - suffix.len());
            break;
        }
    }
    result
}

pub fn plausible_replacement(reference: &Metadata, candidate: &Metadata) -> bool {
    if variant_tokens(reference) != variant_tokens(candidate) {
        return false;
    }
    if let (Some(a), Some(b)) = (reference.duration_secs, candidate.duration_secs)
        && a.abs_diff(b) > 18
    {
        return false;
    }
    true
}

/// Words that video titles add around a song name without changing which song it is.
const TITLE_NOISE: &[&str] = &[
    "official",
    "video",
    "audio",
    "music",
    "lyrics",
    "lyric",
    "track",
    "visualizer",
    "hd",
    "hq",
    "4k",
    "ft",
    "feat",
    "featuring",
    "topic",
    "the",
    "a",
    "and",
    "x",
    "prod",
    "by",
];

/// Words of the candidate's title that are neither in the reference title nor in the
/// candidate's artist, ignoring the usual video-title noise.
fn extra_title_words(reference: &Metadata, candidate: &Metadata) -> Option<usize> {
    let wanted: Vec<_> = clean_title(&reference.title)
        .into_iter()
        .filter(|word| !TITLE_NOISE.contains(&word.as_str()))
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let artist = words(candidate.artist.as_deref().unwrap_or(""));
    let offered = clean_title(&candidate.title);
    let available = |word: &String| offered.contains(word) || artist.contains(word);
    if !wanted.iter().all(available) {
        return None;
    }
    Some(
        offered
            .iter()
            .filter(|word| {
                !wanted.contains(word)
                    && !artist.contains(word)
                    && !TITLE_NOISE.contains(&word.as_str())
            })
            .count(),
    )
}

/// Whether a search result can be the same song as a track that left YouTube. Every word of
/// the original title must appear, the artist (when known) must be named, and the result may
/// not be a different version or a long video about the subject.
pub fn likely_same_song(reference: &Metadata, candidate: &Metadata) -> bool {
    if !plausible_replacement(reference, candidate) {
        return false;
    }
    let Some(extra) = extra_title_words(reference, candidate) else {
        return false;
    };
    if extra > 3 {
        return false;
    }
    if let Some(artist) = reference.artist.as_deref() {
        let named: Vec<_> = words(&format!(
            "{} {}",
            candidate.artist.as_deref().unwrap_or(""),
            candidate.title
        ));
        let artist: Vec<_> = words(artist)
            .into_iter()
            .filter(|word| word.chars().count() > 2 && !TITLE_NOISE.contains(&word.as_str()))
            .collect();
        if !artist.is_empty() && !artist.iter().any(|word| named.contains(word)) {
            return false;
        }
    }
    reference.duration_secs.is_some() || candidate.duration_secs.is_none_or(|secs| secs <= 900)
}

/// Orders likely replacements: closest title first, then closest duration, then YouTube
/// Music's own "Artist - Topic" uploads, which carry the released audio.
pub fn replacement_rank(reference: &Metadata, candidate: &Metadata) -> (usize, u32, bool) {
    let extra = extra_title_words(reference, candidate).unwrap_or(usize::MAX);
    let duration = match (reference.duration_secs, candidate.duration_secs) {
        (Some(a), Some(b)) => a.abs_diff(b),
        _ => u32::MAX,
    };
    let topic = candidate
        .artist
        .as_deref()
        .is_some_and(|artist| artist.ends_with(" - Topic"));
    (extra, duration, !topic)
}

pub fn verified_album(reference: &Metadata, candidate: &Metadata) -> bool {
    let (Some(reference_artist), Some(candidate_artist)) = (&reference.artist, &candidate.artist)
    else {
        return false;
    };
    let (Some(reference_duration), Some(candidate_duration)) =
        (reference.duration_secs, candidate.duration_secs)
    else {
        return false;
    };
    candidate
        .album
        .as_ref()
        .is_some_and(|album| !album.trim().is_empty())
        && variant_tokens(reference).is_empty()
        && plausible_replacement(reference, candidate)
        && reference_duration.abs_diff(candidate_duration) <= 8
        && words(reference_artist) == words(candidate_artist)
        && clean_title(&reference.title) == clean_title(&candidate.title)
}

/// Words to search another catalogue with: the song title without video-title noise. Version
/// words such as "remix" stay, so an official remix finds its own release.
pub fn title_query(metadata: &Metadata) -> String {
    clean_title(&metadata.title)
        .into_iter()
        .filter(|word| !TITLE_NOISE.contains(&word.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a catalogue entry is the same released song, so its artwork belongs to the track.
/// Stricter than [`likely_same_song`]: both titles must have the same words, apart from
/// noise and from guests the track already names as artists, and be the same version. The
/// entry's artist must be named by the track, or, for stylised names such as "`KoЯn`", the
/// entry must sit on the track's album with nearly the same length. Music videos run longer
/// than the release, so otherwise the duration only rules out other cuts of the song.
pub fn same_release(reference: &Metadata, candidate: &Metadata) -> bool {
    if variant_tokens(reference) != variant_tokens(candidate) {
        return false;
    }
    let reference_artist = words(reference.artist.as_deref().unwrap_or(""));
    let title_words = |metadata: &Metadata, skip_artist: bool| -> BTreeSet<String> {
        clean_title(&metadata.title)
            .into_iter()
            .filter(|word| {
                !TITLE_NOISE.contains(&word.as_str())
                    && (!skip_artist || !reference_artist.contains(word))
            })
            .collect()
    };
    // A song named after its artist keeps its only title words.
    let skip_artist = !title_words(reference, true).is_empty();
    let wanted = title_words(reference, skip_artist);
    if wanted.is_empty() || wanted != title_words(candidate, skip_artist) {
        return false;
    }
    let gap = match (reference.duration_secs, candidate.duration_secs) {
        (Some(a), Some(b)) => Some(a.abs_diff(b)),
        _ => None,
    };
    if gap.is_some_and(|gap| gap > 60) {
        return false;
    }
    let artist_named = names_artist(reference, candidate.artist.as_deref().unwrap_or(""));
    let same_album = match (&reference.album, &candidate.album) {
        (Some(a), Some(b)) => !words(a).is_empty() && words(a) == words(b),
        _ => false,
    };
    artist_named || (same_album && gap.is_some_and(|gap| gap <= 10))
}

/// The first artist of a credit list such as "Joji, Dewain Whitmore" or "A feat. B", for
/// catalogues that find nothing for the whole list; `None` for a single name.
pub fn lead_artist(artist: &str) -> Option<&str> {
    const SEPARATORS: &[&str] = &[
        ", ", " feat. ", " feat ", " ft. ", " x ", " vs. ", " vs ", " & ",
    ];
    // The separators are ASCII, so a match never starts inside another character.
    let cut = SEPARATORS
        .iter()
        .filter_map(|separator| {
            artist
                .as_bytes()
                .windows(separator.len())
                .position(|window| window.eq_ignore_ascii_case(separator.as_bytes()))
        })
        .min()?;
    let lead = artist.get(..cut)?.trim();
    (!lead.is_empty()).then_some(lead)
}

/// Whether every word of `artist` is named by the track's artist or title, so a release by
/// "Pierce The Veil" counts for "Pierce The Veil, Kellin Quinn" and a guest in the title.
pub fn names_artist(reference: &Metadata, artist: &str) -> bool {
    let reference_artist = words(reference.artist.as_deref().unwrap_or(""));
    let named = words(&format!(
        "{} {}",
        reference.artist.as_deref().unwrap_or(""),
        reference.title
    ));
    let artist = words(artist);
    !reference_artist.is_empty()
        && !artist.is_empty()
        && artist.iter().all(|word| named.contains(word))
}

/// The words of a release title without a trailing "Single" or "EP", so "To the Hellfire",
/// "To the Hellfire - Single" and "To the Hellfire - EP" have the same name.
pub fn release_name(title: &str) -> Vec<String> {
    let mut name = words(title);
    if name.len() > 1
        && name
            .last()
            .is_some_and(|word| word == "single" || word == "ep")
    {
        name.pop();
    }
    name
}

/// Whether a track's album is its own single, named like the song ("Title" or
/// "Title - Single"). Such a track may also belong to an EP or album with its other songs,
/// unless the album of the same name is itself an EP or album: then the song is its title track.
pub fn is_single(metadata: &Metadata) -> bool {
    let Some(album) = metadata.album.as_deref() else {
        return false;
    };
    let album = release_name(album);
    !album.is_empty() && album == words(&metadata.title)
}

pub fn close_fingerprint(reference: &[u32], candidate: &[u32]) -> bool {
    if reference.len().min(candidate.len()) < 50 || reference.len().abs_diff(candidate.len()) > 60 {
        return false;
    }
    (0..=24).any(|offset| {
        [
            (&reference[offset..], candidate),
            (reference, &candidate[offset..]),
        ]
        .into_iter()
        .any(|(a, b)| {
            let count = a.len().min(b.len());
            count >= 50
                && a.iter()
                    .zip(b)
                    .map(|(x, y)| (x ^ y).count_ones() as usize)
                    .sum::<usize>()
                    <= 3 * count
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_lead_artist_is_the_first_of_a_credit_list() {
        assert_eq!(
            lead_artist("Joji, Dewain Whitmore, Jacob Ray"),
            Some("Joji")
        );
        assert_eq!(
            lead_artist("Set It Off feat. Ash Costello"),
            Some("Set It Off")
        );
        assert_eq!(lead_artist("DJ Manian vs. Tune Up!"), Some("DJ Manian"));
        assert_eq!(lead_artist("Green Day"), None);
        assert_eq!(lead_artist(", Nobody"), None);
    }

    #[test]
    fn album_heuristic_requires_version_duration_and_artist_match() {
        let reference = Metadata {
            title: "One Song (Official Music Video)".into(),
            artist: Some("An Artist".into()),
            duration_secs: Some(212),
            ..Metadata::default()
        };
        let album = Metadata {
            title: "One Song".into(),
            album: Some("The Album".into()),
            ..reference.clone()
        };
        assert!(verified_album(&reference, &album));
        let remix = Metadata {
            title: "One Song (Club Remix)".into(),
            ..reference
        };
        assert!(!verified_album(&remix, &album));
        assert!(!plausible_replacement(&remix, &album));
    }

    fn found(title: &str, artist: &str, duration: Option<u32>) -> Metadata {
        Metadata {
            title: title.into(),
            artist: Some(artist.into()),
            duration_secs: duration,
            ..Metadata::default()
        }
    }

    #[test]
    fn replacements_need_every_title_word_and_skip_unrelated_videos() {
        // Only the playlist title survives for a track that left YouTube.
        let lost = Metadata {
            title: "Died In My Sleep".into(),
            ..Metadata::default()
        };
        let song = found("Died In My Sleep", "Demon Hunter - Topic", Some(214));
        assert!(likely_same_song(&lost, &song));
        assert!(likely_same_song(
            &lost,
            &found(
                "Demon Hunter - Died In My Sleep (Official Audio)",
                "Demon Hunter",
                Some(215)
            )
        ));
        for unrelated in [
            found("Die In My Sleep [AMV]", "Florian & AGONY", Some(200)),
            found(
                "Why Do Some People Die in Their Sleep?",
                "Hashem Al-Ghaili",
                Some(180),
            ),
            found("Pray (Official Video)", "jxdn", Some(190)),
            found("Died In My Sleep (Club Remix)", "Demon Hunter", Some(300)),
            found(
                "Died In My Sleep - full album stream 2010",
                "Fan",
                Some(2400),
            ),
        ] {
            assert!(!likely_same_song(&lost, &unrelated), "{}", unrelated.title);
        }
        let known = found("Died In My Sleep", "Demon Hunter", Some(214));
        assert!(!likely_same_song(
            &known,
            &found("Died In My Sleep", "Other Band", Some(214))
        ));
        assert!(!likely_same_song(
            &known,
            &found("Died In My Sleep", "Demon Hunter", Some(260))
        ));
    }

    #[test]
    fn replacement_rank_prefers_exact_titles_then_duration_then_topic_uploads() {
        let lost = found("Died In My Sleep", "Demon Hunter", Some(214));
        let mut results = [
            found(
                "Died In My Sleep (Lyric Video) HQ upload",
                "Fan Channel",
                Some(214),
            ),
            found("Died In My Sleep", "Demon Hunter", Some(220)),
            found("Died In My Sleep", "Demon Hunter - Topic", Some(214)),
            found("Died In My Sleep", "Demon Hunter", Some(214)),
        ];
        results.sort_by_key(|candidate| replacement_rank(&lost, candidate));
        assert_eq!(results[0].artist.as_deref(), Some("Demon Hunter - Topic"));
        assert_eq!(results[1].duration_secs, Some(214));
        assert_eq!(results[2].duration_secs, Some(220));
        assert_eq!(results[3].artist.as_deref(), Some("Fan Channel"));
    }

    #[test]
    fn artwork_comes_only_from_the_same_released_version() {
        let video = found("One More Time (Official Video)", "Daft Punk", Some(345));
        assert_eq!(title_query(&video), "one more time");
        assert!(same_release(
            &video,
            &found("One More Time", "Daft Punk", Some(320))
        ));
        // Another cut, another artist, a longer title or an unknown artist is not enough.
        assert!(!same_release(
            &video,
            &found("One More Time (Short Radio Edit)", "Daft Punk", Some(235))
        ));
        assert!(!same_release(
            &video,
            &found("One More Time", "Covers Band", Some(320))
        ));
        assert!(!same_release(
            &video,
            &found("One More Time / Aerodynamic", "Daft Punk", Some(370))
        ));
        assert!(!same_release(
            &Metadata {
                artist: None,
                ..video
            },
            &found("One More Time", "Daft Punk", Some(320))
        ));
        // A guest named as artist is not an extra title word; a stylised artist name is
        // accepted only on the same album with nearly the same length.
        let guest = Metadata {
            album: Some("I Hope I Die Here".into()),
            ..found(
                "Kill A Frat Guy (feat. Bareknuckle)",
                "No Cure, Bareknuckle",
                Some(150),
            )
        };
        assert!(same_release(
            &guest,
            &found("Kill A Frat Guy", "No Cure", Some(143))
        ));
        let album = |title: &str, artist: &str, album: &str, secs: u32| Metadata {
            album: Some(album.into()),
            ..found(title, artist, Some(secs))
        };
        let korn = album("Trash", "Korn", "Issues", 208);
        assert!(same_release(&korn, &album("Trash", "KoЯn", "Issues", 207)));
        assert!(!same_release(&korn, &album("Trash", "KoЯn", "Issues", 240)));
        assert!(!same_release(
            &korn,
            &album("Trash", "KoЯn", "Greatest Hits", 207)
        ));
        assert!(!same_release(
            &korn,
            &album("Trash", "8-Bit Arcade", "The Ultimate Korn", 207)
        ));
        // A single is named like its song; an album or a longer title is not one.
        let single = |title: &str, album: &str| Metadata {
            album: Some(album.into()),
            ..found(title, "Lorna Shore", Some(369))
        };
        assert!(is_single(&single("To the Hellfire", "To the Hellfire")));
        assert!(is_single(&single(
            "To the Hellfire",
            "To the Hellfire - Single"
        )));
        assert!(!is_single(&single(
            "To the Hellfire",
            "...And I Return To Nothingness - EP"
        )));
        assert!(!is_single(&found(
            "To the Hellfire",
            "Lorna Shore",
            Some(369)
        )));
        // A remix only takes the cover of that very remix.
        let remix = found("Nightdrive (Example Remix)", "Someone", Some(200));
        assert_eq!(title_query(&remix), "nightdrive example remix");
        assert!(!same_release(
            &remix,
            &found("Nightdrive", "Someone", Some(190))
        ));
        assert!(same_release(
            &remix,
            &found("Nightdrive (Example Remix)", "Someone", Some(201))
        ));
    }

    fn song(title: &str, artist: &str, duration: u32) -> Metadata {
        Metadata {
            title: title.into(),
            artist: Some(artist.into()),
            duration_secs: Some(duration),
            ..Metadata::default()
        }
    }

    #[test]
    fn a_remaster_note_does_not_hide_the_same_song() {
        let original = song("Hotel California (Remastered)", "Eagles", 391);
        for title in [
            "Hotel California",
            "Hotel California (2013 Remaster)",
            "Hotel California - Remastered 2013",
            "Hotel California [Remastered]",
        ] {
            assert!(
                likely_same_song(&original, &song(title, "Eagles", 391)),
                "{title}"
            );
        }
        let plain = song("Hotel California", "Eagles", 391);
        assert!(likely_same_song(
            &plain,
            &song("Hotel California (2013 Remaster)", "Eagles", 391)
        ));
        assert_eq!(
            replacement_rank(
                &original,
                &song("Hotel California (2013 Remaster)", "Eagles", 391)
            )
            .0,
            0
        );
        assert_eq!(title_query(&original), "hotel california");
        for (original, other) in [
            ("Hotel California (Single Version)", "Hotel California"),
            ("Hotel California", "Hotel California (Mono)"),
            (
                "Hotel California (Album Version)",
                "Hotel California - Single Version",
            ),
        ] {
            assert!(
                likely_same_song(&song(original, "Eagles", 391), &song(other, "Eagles", 391)),
                "{original} / {other}"
            );
        }
        // A year alone may be part of the song's name.
        assert!(!likely_same_song(
            &song("Song (1999)", "Eagles", 200),
            &song("Song", "Eagles", 200)
        ));
        // Other versions stay apart.
        assert!(!likely_same_song(
            &original,
            &song("Hotel California (Live 1977)", "Eagles", 400)
        ));
    }
}
