use serde::{Deserialize, Serialize};
use url::Url;

pub mod import;
pub mod m3u;
mod matching;
pub mod playlist;

pub use matching::{
    close_fingerprint, is_single, lead_artist, likely_same_song, names_artist,
    plausible_replacement, release_name, replacement_rank, same_release, title_query,
    variant_tokens, verified_album,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Playlist,
    Track,
    /// A playlist imported from a local M3U file; it has no upstream provider.
    Local,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: Kind,
    pub id: String,
}

impl Link {
    pub fn parse(kind: Kind, input: &str) -> Option<Self> {
        if kind == Kind::Local {
            return None;
        }
        let url = Url::parse(input).ok()?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return None;
        }
        let host = url.host_str()?;
        let id = match (kind, host, url.path()) {
            (
                Kind::Playlist,
                "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com",
                "/playlist" | "/watch",
            ) => url
                .query_pairs()
                .find(|(key, _)| key == "list")?
                .1
                .into_owned(),
            (
                Kind::Track,
                "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com",
                "/watch",
            ) => url
                .query_pairs()
                .find(|(key, _)| key == "v")?
                .1
                .into_owned(),
            (Kind::Track, "youtube.com" | "www.youtube.com" | "m.youtube.com", path)
                if path.starts_with("/shorts/") =>
            {
                path[8..].to_string()
            }
            (Kind::Track, "youtu.be", path) => path.strip_prefix('/')?.to_string(),
            _ => return None,
        };
        let valid = match kind {
            Kind::Playlist => (2..=128).contains(&id.len()) && safe_id(&id),
            Kind::Track => video_id(&id),
            Kind::Local => false,
        };
        valid.then_some(Self { kind, id })
    }

    /// Reads a link without being told its kind. A playlist page is a playlist, a link that
    /// names a video is a track, even when it also names the list it was played from, and a
    /// watch link with a list alone is a playlist.
    pub fn detect(input: &str) -> Option<Self> {
        if Url::parse(input).is_ok_and(|url| url.path() == "/playlist") {
            return Self::parse(Kind::Playlist, input);
        }
        Self::parse(Kind::Track, input).or_else(|| Self::parse(Kind::Playlist, input))
    }

    pub fn url(&self) -> String {
        match self.kind {
            Kind::Playlist => format!("https://music.youtube.com/playlist?list={}", self.id),
            Kind::Track => format!("https://www.youtube.com/watch?v={}", self.id),
            Kind::Local => self.id.clone(),
        }
    }
}

fn safe_id(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub fn video_id(id: &str) -> bool {
    id.len() == 11 && safe_id(id)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub duration_secs: Option<u32>,
    pub year: Option<u16>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub lyrics: Option<String>,
    pub variant_hint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataEdit {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub lyrics: Option<String>,
}

impl MetadataEdit {
    pub fn apply(&self, metadata: &mut Metadata) {
        if let Some(title) = &self.title {
            metadata.title.clone_from(title);
        }
        apply_field(self.artist.as_deref(), &mut metadata.artist);
        apply_field(self.album.as_deref(), &mut metadata.album);
        apply_field(self.genre.as_deref(), &mut metadata.genre);
        apply_field(self.lyrics.as_deref(), &mut metadata.lyrics);
    }

    pub fn apply_for_file(&self, metadata: &mut Metadata) {
        self.apply(metadata);
        for (intent, value) in [
            (&self.artist, &mut metadata.artist),
            (&self.album, &mut metadata.album),
            (&self.genre, &mut metadata.genre),
            (&self.lyrics, &mut metadata.lyrics),
        ] {
            if intent.as_ref().is_some_and(String::is_empty) {
                *value = Some(String::new());
            }
        }
    }
}

fn apply_field(edited: Option<&str>, metadata: &mut Option<String>) {
    if let Some(value) = edited {
        *metadata = (!value.is_empty()).then(|| value.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_links_discard_tracking_and_validate_hosts() {
        let link = Link::parse(Kind::Track, "https://youtu.be/0123456789A?si=discard").unwrap();
        assert_eq!(link.url(), "https://www.youtube.com/watch?v=0123456789A");
        assert!(
            Link::parse(
                Kind::Track,
                "https://www.youtube.com.evil.test/watch?v=0123456789A"
            )
            .is_none()
        );
        assert!(Link::parse(Kind::Track, "https://u@youtu.be/0123456789A").is_none());
        assert!(Link::parse(Kind::Playlist, "file:///playlist?list=PLx").is_none());
    }

    #[test]
    fn a_link_tells_a_playlist_from_a_track() {
        let kind = |url: &str| Link::detect(url).map(|link| link.kind);
        assert_eq!(
            kind("https://music.youtube.com/playlist?list=PLabc"),
            Some(Kind::Playlist)
        );
        assert_eq!(kind("https://youtu.be/0123456789A?si=x"), Some(Kind::Track));
        assert_eq!(
            kind("https://www.youtube.com/shorts/0123456789A"),
            Some(Kind::Track)
        );
        // A track played from a list is the track.
        assert_eq!(
            kind("https://music.youtube.com/watch?v=0123456789A&list=PLabc"),
            Some(Kind::Track)
        );
        assert_eq!(
            kind("https://www.youtube.com/watch?list=PLabc"),
            Some(Kind::Playlist)
        );
        assert_eq!(
            kind("https://music.youtube.com/playlist?v=0123456789A"),
            None
        );
        assert_eq!(kind("https://example.test/watch?v=0123456789A"), None);
    }
}
