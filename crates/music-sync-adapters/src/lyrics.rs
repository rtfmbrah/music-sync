use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use music_sync_app::ports::{Error, Result};
use music_sync_core::{Metadata, lead_artist, same_release, title_query, variant_tokens};
use reqwest::{StatusCode, blocking::Client};
use serde::{Deserialize, de::DeserializeOwned};

const ENDPOINT: &str = "https://lrclib.net/api/get";
const SEARCH: &str = "https://lrclib.net/api/search";
/// Search replies list many versions with their lyrics.
const RESPONSE_LIMIT: u64 = 2 * 1024 * 1024;
const LYRICS_LIMIT: usize = 16_384;
/// LRCLIB answers a burst of about ten requests and then only about one a second.
const REQUEST_GAP: Duration = Duration::from_millis(1100);

pub struct Lyrics {
    client: Client,
    last_request: Mutex<Option<Instant>>,
}

impl Lyrics {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .user_agent(concat!("MusicSync/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Error::Tool)?;
        Ok(Self {
            client,
            last_request: Mutex::new(None),
        })
    }

    /// Lyrics for the same recording; `None` when LRCLIB has none, an error when it could
    /// not be asked, so a later sync can try again.
    pub fn lookup(&self, metadata: &Metadata) -> Result<Option<String>> {
        let Some(track) = Signature::from_metadata(metadata) else {
            return Ok(None);
        };
        let duration = track.duration.to_string();
        if let Some(album) = track.album {
            let exact: Option<Reply> = self.get(
                ENDPOINT,
                &[
                    ("track_name", track.title),
                    ("artist_name", track.artist),
                    ("album_name", album),
                    ("duration", &duration),
                ],
            )?;
            if let Some(lyrics) = exact.and_then(|reply| reply.matched_lyrics(&track)) {
                return Ok(Some(lyrics));
            }
        }
        // The same recording on another release, or a video without an album, has the same
        // lyrics; title, artist and a duration within two seconds must still match.
        // A credit list such as "Joji, Dewain Whitmore" is searched again by its first artist.
        let title = title_query(metadata);
        for artist in [Some(track.artist), lead_artist(track.artist)]
            .into_iter()
            .flatten()
        {
            let found: Option<Vec<Reply>> =
                self.get(SEARCH, &[("track_name", &title), ("artist_name", artist)])?;
            if let Some(lyrics) = found
                .unwrap_or_default()
                .into_iter()
                .find_map(|reply| reply.same_recording(metadata, track.duration))
            {
                return Ok(Some(lyrics));
            }
        }
        Ok(None)
    }

    fn get<T: DeserializeOwned>(&self, url: &str, query: &[(&str, &str)]) -> Result<Option<T>> {
        {
            let mut last = self.last_request.lock().map_err(|_| Error::Tool)?;
            if let Some(wait) = last.and_then(|at| REQUEST_GAP.checked_sub(at.elapsed())) {
                std::thread::sleep(wait);
            }
            *last = Some(Instant::now());
        }
        let response = self
            .client
            .get(url)
            .query(query)
            .send()
            .map_err(|_| Error::Temporary)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            return Err(Error::Temporary);
        }
        // Not found, or a request LRCLIB will never answer: nothing to retry.
        if !status.is_success() {
            return Ok(None);
        }
        let mut body = Vec::new();
        response
            .take(RESPONSE_LIMIT + 1)
            .read_to_end(&mut body)
            .map_err(|_| Error::Temporary)?;
        if body.len() as u64 > RESPONSE_LIMIT {
            return Ok(None);
        }
        Ok(serde_json::from_slice(&body).ok())
    }
}

struct Signature<'a> {
    title: &'a str,
    artist: &'a str,
    album: Option<&'a str>,
    duration: u32,
}

impl<'a> Signature<'a> {
    fn from_metadata(metadata: &'a Metadata) -> Option<Self> {
        if metadata.lyrics.is_some() {
            return None;
        }
        let title = signature_value(&metadata.title)?;
        let artist = signature_value(metadata.artist.as_deref()?)?;
        let album = metadata.album.as_deref().and_then(signature_value);
        let duration = metadata
            .duration_secs
            .filter(|secs| (1..=3600).contains(secs))?;
        if !variant_tokens(metadata).is_empty() {
            let exact = identity(title);
            let hinted = metadata.variant_hint.as_deref().map(identity);
            if hinted.is_some_and(|hint| !hint.contains(&exact)) {
                return None;
            }
            let title_only = Metadata {
                title: title.into(),
                ..Metadata::default()
            };
            if variant_tokens(&title_only) != variant_tokens(metadata) {
                return None;
            }
        }
        Some(Self {
            title,
            artist,
            album,
            duration,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    album_name: Option<String>,
    duration: f64,
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Reply {
    /// The lyrics of a search reply for the same released song, ignoring video-title noise
    /// and guests, with nearly the same length.
    fn same_recording(self, metadata: &Metadata, duration: u32) -> Option<String> {
        let reference = Metadata {
            album: None,
            ..metadata.clone()
        };
        let candidate = Metadata {
            title: self.track_name.clone(),
            artist: Some(self.artist_name.clone()),
            duration_secs: crate::whole(self.duration),
            ..Metadata::default()
        };
        if self.instrumental
            || !self.duration.is_finite()
            || (self.duration - f64::from(duration)).abs() > 2.0
            || !same_release(&reference, &candidate)
        {
            return None;
        }
        self.synced_lyrics
            .as_deref()
            .and_then(sanitize)
            .or_else(|| self.plain_lyrics.as_deref().and_then(sanitize))
    }

    /// The lyrics when the reply is exactly the track: title, artist, album and length.
    fn matched_lyrics(self, track: &Signature<'_>) -> Option<String> {
        if self.instrumental
            || !self.duration.is_finite()
            || (self.duration - f64::from(track.duration)).abs() > 2.0
            || identity(&self.track_name) != identity(track.title)
            || identity(&self.artist_name) != identity(track.artist)
            || track.album.map(identity) != self.album_name.as_deref().map(identity)
        {
            return None;
        }
        self.synced_lyrics
            .as_deref()
            .and_then(sanitize)
            .or_else(|| self.plain_lyrics.as_deref().and_then(sanitize))
    }
}

fn signature_value(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control))
        .then_some(value)
}

fn identity(value: &str) -> String {
    value
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > LYRICS_LIMIT
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return None;
    }
    Some(value.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata() -> Metadata {
        Metadata {
            title: "Test Song (Ocean Remix)".into(),
            artist: Some("Test Artist".into()),
            album: Some("Synthetic Album".into()),
            duration_secs: Some(212),
            variant_hint: Some("Test Artist - Test Song (Ocean Remix)".into()),
            ..Metadata::default()
        }
    }

    fn reply() -> Reply {
        serde_json::from_value(serde_json::json!({
            "trackName": "Test Song (Ocean Remix)",
            "name": "Test Song (Ocean Remix)",
            "artistName": "test Artist",
            "albumName": "Synthetic Album",
            "duration": 212.7,
            "instrumental": false,
            "plainLyrics": "Test lyrics",
            "syncedLyrics": "[00:02.03] Test lyrics"
        }))
        .unwrap()
    }

    #[test]
    fn prefers_synced_lyrics_for_an_exact_remix() {
        let metadata = metadata();
        let track = Signature::from_metadata(&metadata).unwrap();
        assert_eq!(
            reply().matched_lyrics(&track).as_deref(),
            Some("[00:02.03] Test lyrics")
        );
        let mut plain = reply();
        plain.synced_lyrics = Some("\0".into());
        assert_eq!(plain.matched_lyrics(&track).as_deref(), Some("Test lyrics"));
    }

    #[test]
    fn rejects_other_versions_artists_albums_and_durations() {
        let metadata = metadata();
        let track = Signature::from_metadata(&metadata).unwrap();
        let mut mismatch = reply();
        mismatch.track_name = "Test Song (City Remix)".into();
        assert!(mismatch.matched_lyrics(&track).is_none());
        let mut mismatch = reply();
        mismatch.artist_name = "Different Artist".into();
        assert!(mismatch.matched_lyrics(&track).is_none());
        let mut mismatch = reply();
        mismatch.album_name = Some("Different Album".into());
        assert!(mismatch.matched_lyrics(&track).is_none());
        // A search reply for the same recording on another release still matches, also for
        // a video title with noise; another remix or length does not.
        let mut elsewhere = reply();
        elsewhere.album_name = Some("Different Album".into());
        let mut video = metadata.clone();
        video.title = "Test Song (Ocean Remix) [Official Video]".into();
        video.album = None;
        assert!(elsewhere.same_recording(&video, 212).is_some());
        let mut other = reply();
        other.track_name = "Test Song (City Remix)".into();
        assert!(other.same_recording(&video, 212).is_none());
        assert!(reply().same_recording(&video, 216).is_none());
        let mut mismatch = reply();
        mismatch.duration += 3.0;
        assert!(mismatch.matched_lyrics(&track).is_none());
    }

    #[test]
    fn skips_instrumental_and_preserves_known_lyrics() {
        let mut metadata = metadata();
        let track = Signature::from_metadata(&metadata).unwrap();
        let mut instrumental = reply();
        instrumental.instrumental = true;
        assert!(instrumental.matched_lyrics(&track).is_none());
        metadata.lyrics = Some("Operator's lyrics".into());
        assert!(Signature::from_metadata(&metadata).is_none());
    }

    #[test]
    fn requires_a_complete_version_specific_signature_before_lookup() {
        let mut metadata = metadata();
        metadata.title = "Test Song".into();
        assert!(Signature::from_metadata(&metadata).is_none());
        metadata.title = "Test Song (Ocean Remix)".into();
        metadata.duration_secs = None;
        assert!(Signature::from_metadata(&metadata).is_none());
        // Without an album the lookup searches by title, artist and duration.
        metadata.duration_secs = Some(212);
        metadata.album = None;
        assert!(Signature::from_metadata(&metadata).is_some_and(|track| track.album.is_none()));
    }
}
