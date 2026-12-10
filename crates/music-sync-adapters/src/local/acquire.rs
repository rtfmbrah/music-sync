//! Downloads, metadata and artwork for the sync: the `Acquirer` side of `Media`.

use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};

use music_sync_app::{
    model::{Artwork, ListedTrack, Loudness, Recording, ReleaseInfo, Snapshot},
    ports::{Acquirer, Error, Result},
};
use music_sync_core::{Metadata, video_id};
use reqwest::Url;

use super::Media;
use super::files::{existing, track_id};
use crate::youtube::{Playlist, Track};

const MAX_COVER: usize = 6 * 1024 * 1024;

/// Hosts YouTube serves playlist covers and video thumbnails from.
const YOUTUBE_IMAGE_HOSTS: &[&str] = &[
    "i.ytimg.com",
    "img.youtube.com",
    "yt3.ggpht.com",
    "yt3.googleusercontent.com",
    "lh3.googleusercontent.com",
    "lh3.google.com",
];

/// Video stills from the largest down. `hqdefault` is skipped: it letterboxes into 4:3.
const THUMBNAILS: &[&str] = &["maxresdefault", "hq720", "mqdefault"];

/// Edge of the cover previews the Web UI shows, enough for its rows on high-density screens.
const PREVIEW_SIZE: u32 = 160;

impl Media {
    /// Downloads an image from one of `hosts`. A missing image is `NotFound`, so the caller
    /// can move on to the next source; anything else may be retried later.
    fn fetch_image(&self, url: &str, hosts: &[&str]) -> Result<Vec<u8>> {
        let url = Url::parse(url).map_err(|_| Error::Invalid)?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || !url.host_str().is_some_and(|host| hosts.contains(&host))
        {
            return Err(Error::Invalid);
        }
        let response = self.images.get(url).send().map_err(|_| Error::Temporary)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(Error::NotFound);
        }
        if !response.status().is_success() {
            return Err(Error::Temporary);
        }
        let mut bytes = Vec::new();
        response
            .take((MAX_COVER + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Temporary)?;
        if bytes.len() > MAX_COVER || image_type(&bytes).is_none() {
            return Err(Error::Tool);
        }
        Ok(bytes)
    }

    /// The largest still YouTube has for a video.
    fn thumbnail(&self, id: &str) -> Result<Option<Vec<u8>>> {
        for name in THUMBNAILS {
            match self.fetch_image(
                &format!("https://i.ytimg.com/vi/{id}/{name}.jpg"),
                YOUTUBE_IMAGE_HOSTS,
            ) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(Error::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }

    /// Picks a cover: the album art of a YouTube Music album track, then the matching
    /// release on Deezer, and the video thumbnail only when neither exists.
    fn find_artwork(&self, recording: &Recording) -> Result<Option<(Vec<u8>, Artwork)>> {
        let id = recording.id.as_str();
        if recording.album_audio
            && video_id(id)
            && let Some(image) = self.thumbnail(id)?
        {
            return Ok(Some((image, Artwork::Youtube)));
        }
        if let Some(deezer) = &self.deezer
            && let Some(url) = deezer.cover(&recording.metadata)?
        {
            match self.fetch_image(&url, crate::artwork::COVER_HOSTS) {
                Ok(image) => return Ok(Some((image, Artwork::Deezer))),
                Err(Error::NotFound | Error::Invalid | Error::Tool) => {}
                Err(error) => return Err(error),
            }
        }
        if video_id(id)
            && let Some(image) = self.thumbnail(id)?
        {
            return Ok(Some((image, Artwork::Thumbnail)));
        }
        Ok(None)
    }

    /// Looks up lyrics for a recording that came without them. A failed lookup leaves the
    /// track to the lyrics step of a later sync.
    fn with_lyrics(&self, mut recording: Recording) -> Recording {
        if recording.metadata.lyrics.is_none()
            && let Some(lookup) = &self.lyrics
        {
            recording.metadata.lyrics = lookup.lookup(&recording.metadata).ok().flatten();
        }
        recording
    }
}

impl Acquirer for Media {
    fn playlist(&self, id: &str) -> Result<Snapshot> {
        let playlist = self
            .youtube
            .playlist(id)
            .map_err(|error| self.failed("Reading playlist", id, error))?;
        Ok(snapshot(playlist))
    }

    fn inspect(&self, id: &str) -> Result<Recording> {
        let track = self
            .youtube
            .inspect(id)
            .map_err(|error| self.failed("Reading video", id, error))?;
        Ok(self.with_lyrics(recording(track)))
    }

    fn browses(&self) -> bool {
        self.music.is_some()
    }

    fn browse_playlist(&self, id: &str) -> Result<Snapshot> {
        let music = self.music.as_ref().ok_or(Error::Tool)?;
        let playlist = music
            .playlist(id)
            .map_err(|error| self.failed("Reading playlist from YouTube Music", id, error))?;
        Ok(snapshot(playlist))
    }

    fn browse_track(&self, id: &str) -> Result<Recording> {
        let music = self.music.as_ref().ok_or(Error::Tool)?;
        let track = music
            .track(id)
            .map_err(|error| self.failed("Reading video from YouTube Music", id, error))?;
        Ok(self.with_lyrics(recording(track)))
    }

    fn search(&self, query: &str) -> Result<Vec<Recording>> {
        Ok(self
            .youtube
            .search(query)
            .map_err(|error| self.failed("Searching", query, error))?
            .into_iter()
            .map(recording)
            .collect())
    }

    fn searches_songs(&self) -> bool {
        true
    }

    fn search_songs(&self, query: &str) -> Result<Vec<Recording>> {
        Ok(self
            .youtube
            .search_songs(query)
            .map_err(|error| self.failed("Searching songs", query, error))?
            .into_iter()
            .map(recording)
            .collect())
    }

    fn acquire(&self, recording: &Recording) -> Result<(String, Vec<u32>)> {
        let id = &recording.id;
        if !video_id(id) {
            return Err(Error::Invalid);
        }
        let roots = self.roots();
        let directory = roots.music.join("Tracks").join(&id[..2]);
        fs::create_dir_all(&directory).map_err(|_| Error::Storage)?;
        let path = if let Some(path) = existing(&directory, id)? {
            path
        } else {
            let canvas = tempfile::tempdir_in(&roots.staging).map_err(|_| Error::Storage)?;
            let staged = self
                .youtube
                .download(id, canvas.path(), &track(id, &recording.metadata))
                .map_err(|error| self.failed("Downloading", id, error))?;
            let path = directory.join(staged.file_name().ok_or(Error::Storage)?);
            fs::hard_link(&staged, &path).map_err(|_| Error::Storage)?;
            fs::File::open(&directory)
                .and_then(|dir| dir.sync_all())
                .map_err(|_| Error::Storage)?;
            path
        };
        let relative = path
            .strip_prefix(&roots.music)
            .map_err(|_| Error::Storage)?
            .to_str()
            .ok_or(Error::Storage)?
            .to_owned();
        let fingerprint = self.youtube.fingerprint(&path).unwrap_or_default();
        Ok((relative, fingerprint))
    }

    fn reuses_inspection(&self, id: &str) -> bool {
        self.youtube.remembers(id)
    }

    fn present(&self, path: &str) -> bool {
        self.music_path(path)
            .ok()
            .and_then(|path| fs::symlink_metadata(path).ok())
            .is_some_and(|metadata| metadata.is_file())
    }

    fn probe_fingerprint(&self, recording: &Recording) -> Result<Vec<u32>> {
        let scratch = tempfile::tempdir_in(self.roots().staging).map_err(|_| Error::Storage)?;
        let path = self
            .youtube
            .download(
                &recording.id,
                scratch.path(),
                &track(&recording.id, &recording.metadata),
            )
            .map_err(|error| self.failed("Downloading", &recording.id, error))?;
        self.youtube
            .fingerprint(&path)
            .map_err(|error| self.failed("Fingerprinting", &recording.id, error))
    }

    fn retag(&self, path: &str, id: &str, metadata: &Metadata) -> Result<()> {
        self.youtube
            .retag_in(
                &self.music_path(path)?,
                &track(id, metadata),
                &self.roots().staging,
            )
            .map_err(|error| self.failed("Tagging", id, error))
    }

    fn cache_cover(&self, source_id: u64, url: &str) -> Result<()> {
        let bytes = self
            .fetch_image(url, YOUTUBE_IMAGE_HOSTS)
            .map_err(|error| match error {
                Error::NotFound => Error::Temporary,
                other => other,
            })?;
        let mut file = tempfile::NamedTempFile::new_in(&self.covers).map_err(|_| Error::Storage)?;
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        file.persist(self.cover_path(source_id))
            .map_err(|_| Error::Storage)?;
        Ok(())
    }

    fn cover(&self, source_id: u64) -> Result<Vec<u8>> {
        fs::read(self.cover_path(source_id)).map_err(|_| Error::NotFound)
    }

    fn store_own_cover(&self, source_id: u64, image: &[u8]) -> Result<()> {
        let failed = |error| {
            self.failed(
                "Reading the chosen cover of source",
                &source_id.to_string(),
                error,
            )
        };
        let cover = self.youtube.square_cover(image).map_err(failed)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.covers).map_err(|_| Error::Storage)?;
        file.write_all(&cover)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        file.persist(self.own_cover_path(source_id))
            .map_err(|_| Error::Storage)?;
        Ok(())
    }

    fn own_cover(&self, source_id: u64) -> Result<Vec<u8>> {
        fs::read(self.own_cover_path(source_id)).map_err(|_| Error::NotFound)
    }

    fn remove_own_cover(&self, source_id: u64) -> Result<()> {
        match fs::remove_file(self.own_cover_path(source_id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Error::Storage),
            _ => Ok(()),
        }
    }

    fn embed_own_cover(&self, path: &str, image: &[u8]) -> Result<()> {
        let file = self.music_path(path)?;
        let extension = file.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        if !matches!(extension, "opus" | "ogg" | "m4a" | "mp3" | "flac") {
            return Err(Error::Invalid);
        }
        let failed = |error| self.failed("Adding the chosen cover to", path, error);
        let cover = self.youtube.square_cover(image).map_err(failed)?;
        self.youtube
            .embed_cover(&file, &cover, &self.roots().staging)
            .map_err(failed)
    }

    fn knows_releases(&self) -> bool {
        self.deezer.is_some()
    }

    fn release(&self, metadata: &Metadata) -> Result<ReleaseInfo> {
        match &self.deezer {
            Some(deezer) => deezer.release(metadata),
            None => Ok(ReleaseInfo::default()),
        }
    }

    fn finds_lyrics(&self) -> bool {
        self.lyrics.is_some() || self.music.is_some()
    }

    fn lyrics(&self, metadata: &Metadata) -> Result<Option<String>> {
        match &self.lyrics {
            Some(lookup) => lookup.lookup(metadata),
            None => Ok(None),
        }
    }

    fn video_lyrics(&self, id: &str) -> Result<Option<String>> {
        let Some(music) = &self.music else {
            return Ok(None);
        };
        music
            .lyrics(id)
            .map_err(|error| self.failed("Reading lyrics from YouTube Music", id, error))
    }

    fn measures_loudness(&self) -> bool {
        true
    }

    fn measure_loudness(&self, path: &str) -> Result<Option<Loudness>> {
        let measured = self
            .youtube
            .loudness(&self.music_path(path)?)
            .map_err(|error| self.failed("Measuring loudness of", path, error))?;
        Ok(measured.map(|(integrated, true_peak)| Loudness {
            integrated,
            true_peak,
        }))
    }

    fn write_loudness(&self, path: &str, loudness: Loudness) -> Result<bool> {
        self.youtube
            .write_gain(
                &self.music_path(path)?,
                &self.roots().staging,
                loudness.integrated,
                loudness.true_peak,
            )
            .map_err(|error| self.failed("Writing ReplayGain tags to", path, error))
    }

    fn track_file(&self, id: &str) -> Result<PathBuf> {
        if !track_id(id) {
            return Err(Error::Invalid);
        }
        let directory = self.roots().music.join("Tracks").join(&id[..2]);
        existing(&directory, id)?.ok_or(Error::NotFound)
    }

    fn track_cover(&self, id: &str) -> Result<Vec<u8>> {
        let file = self.track_file(id)?;
        let info = fs::metadata(&file).map_err(|_| Error::Storage)?;
        let modified = info
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |time| time.as_nanos());
        // Named after the file's change time and size: a rewritten file gets a new preview.
        let previews = self.covers.join("tracks");
        let prefix = format!("{id}-");
        let cached = previews.join(format!("{prefix}{modified}-{}.jpg", info.len()));
        if let Ok(bytes) = fs::read(&cached) {
            return Ok(bytes);
        }
        fs::create_dir_all(&previews).map_err(|_| Error::Storage)?;
        let scratch = tempfile::tempdir_in(&previews).map_err(|_| Error::Storage)?;
        let target = scratch.path().join("preview.jpg");
        if !self
            .youtube
            .cover_preview(&file, &target, PREVIEW_SIZE)
            .map_err(|error| self.failed("Reading the cover of", id, error))?
        {
            return Err(Error::NotFound);
        }
        let bytes = fs::read(&target).map_err(|_| Error::Storage)?;
        if let Ok(entries) = fs::read_dir(&previews) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(&prefix))
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        fs::rename(&target, &cached).map_err(|_| Error::Storage)?;
        Ok(bytes)
    }

    fn embed_artwork(&self, path: &str, recording: &Recording, upgrade: bool) -> Result<Artwork> {
        let file = self.music_path(path)?;
        let extension = file.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        if !matches!(extension, "opus" | "ogg" | "m4a" | "mp3" | "flac") {
            return Ok(Artwork::Missing);
        }
        // A cover already in the file, such as one from an imported folder, stays.
        let failed = |error| self.failed("Adding a cover to", &recording.id, error);
        if !upgrade && self.youtube.cover(&file).map_err(failed)?.is_some() {
            return Ok(Artwork::Existing);
        }
        let (image, origin) = match self.find_artwork(recording)? {
            // The thumbnail already in the file is as good as it gets for now.
            Some((_, Artwork::Thumbnail)) | None if upgrade => return Ok(Artwork::Thumbnail),
            Some(found) => found,
            None => return Ok(Artwork::Missing),
        };
        let cover = self.youtube.square_cover(&image).map_err(failed)?;
        self.youtube
            .embed_cover(&file, &cover, &self.roots().staging)
            .map_err(failed)?;
        Ok(origin)
    }
}

pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

fn snapshot(playlist: Playlist) -> Snapshot {
    Snapshot {
        title: playlist.title,
        cover: playlist.thumbnail,
        complete: playlist.complete,
        hidden_unavailable: playlist.hidden_unavailable,
        tracks: playlist
            .entries
            .into_iter()
            .map(|entry| ListedTrack {
                occurrence_id: entry.occurrence_id,
                video_id: entry.video_id,
                title: entry.title,
                channel: entry.channel,
                duration_secs: entry.duration_secs,
            })
            .collect(),
    }
}

fn recording(track: Track) -> Recording {
    Recording {
        id: track.id,
        album_audio: track.album_audio,
        metadata: Metadata {
            title: track.title,
            artist: track.artist,
            album: track.album,
            album_artist: track.album_artist,
            genre: track.genre,
            duration_secs: track.duration_secs,
            year: track.year,
            track_number: track.track_number,
            disc_number: track.disc_number,
            lyrics: track.lyrics,
            variant_hint: track.variant_hint,
        },
    }
}

pub(super) fn track(id: &str, metadata: &Metadata) -> Track {
    let m = metadata.clone();
    Track {
        id: id.into(),
        album_audio: false,
        title: m.title,
        artist: m.artist,
        album: m.album,
        album_artist: m.album_artist,
        genre: m.genre,
        duration_secs: m.duration_secs,
        year: m.year,
        track_number: m.track_number,
        disc_number: m.disc_number,
        lyrics: m.lyrics,
        variant_hint: m.variant_hint,
    }
}
