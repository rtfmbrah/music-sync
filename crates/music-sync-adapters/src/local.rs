use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::RwLock,
    time::Duration,
};

use music_sync_app::ports::{Error, Result};
use reqwest::{blocking::Client, redirect::Policy};

use crate::youtube::{Youtube, YoutubeError, YoutubeMusic};

mod acquire;
mod files;
mod log;

pub use acquire::image_type;
use files::{Roots, within};
pub use log::TextLog;

/// External programs used for media work.
pub struct Tools {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub fpcalc: PathBuf,
}

pub struct Media {
    youtube: Youtube,
    music: Option<YoutubeMusic>,
    ffprobe: PathBuf,
    images: Client,
    roots: RwLock<Roots>,
    staging_override: Option<PathBuf>,
    covers: PathBuf,
    lyrics: Option<crate::lyrics::Lyrics>,
    deezer: Option<crate::artwork::Deezer>,
    playlist_files: bool,
}

impl Media {
    pub fn new(
        tools: Tools,
        cookies: Option<PathBuf>,
        music: &Path,
        staging_override: Option<PathBuf>,
        covers: PathBuf,
        lyrics: bool,
        deezer: bool,
    ) -> Result<Self> {
        fs::create_dir_all(&covers).map_err(|_| Error::Storage)?;
        let roots = Roots::prepare(music, staging_override.as_deref())?;
        let images = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| Error::Tool)?;
        let lyrics = if lyrics {
            Some(crate::lyrics::Lyrics::new()?)
        } else {
            None
        };
        let deezer = if deezer {
            Some(crate::artwork::Deezer::new()?)
        } else {
            None
        };
        Ok(Self {
            youtube: Youtube::new(tools.yt_dlp, tools.ffmpeg, tools.fpcalc, cookies),
            music: None,
            ffprobe: crate::youtube::resolve_tool(tools.ffprobe),
            images,
            roots: RwLock::new(roots),
            staging_override,
            covers,
            lyrics,
            deezer,
            playlist_files: false,
        })
    }

    /// Reads playlists and track details from YouTube Music's web API first.
    pub fn with_youtube_music(mut self, enabled: bool) -> Result<Self> {
        self.music = if enabled {
            Some(YoutubeMusic::new().map_err(provider)?)
        } else {
            None
        };
        Ok(self)
    }

    /// Keeps one M3U file per playlist in the library's `_playlists` folder.
    #[must_use]
    pub fn with_playlist_files(mut self, enabled: bool) -> Self {
        self.playlist_files = enabled;
        self
    }

    fn roots(&self) -> Roots {
        self.roots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Uses a private, existing directory for yt-dlp's player and signature cache.
    /// Sends a line about each media failure the app cannot explain to `notes`.
    #[must_use]
    pub fn with_notes(mut self, notes: crate::youtube::Notes) -> Self {
        self.youtube = self.youtube.with_notes(notes);
        self
    }

    pub fn with_youtube_cache(mut self, directory: PathBuf) -> Result<Self> {
        let info = fs::symlink_metadata(&directory).map_err(|_| Error::Storage)?;
        if !info.is_dir() || info.mode() & 0o077 != 0 {
            return Err(Error::Storage);
        }
        self.youtube = self.youtube.with_cache_dir(directory);
        Ok(self)
    }

    fn music_path(&self, path: &str) -> Result<PathBuf> {
        within(&self.roots().music, path)
    }

    fn cover_path(&self, id: u64) -> PathBuf {
        self.covers.join(format!("{id}.image"))
    }

    fn own_cover_path(&self, id: u64) -> PathBuf {
        self.covers.join(format!("{id}-own.jpg"))
    }

    /// Maps a media failure to the app's error. The app names only the kind of a failure, so
    /// failures it cannot explain go to the sync log with the step and the video.
    fn failed(&self, step: &str, subject: &str, error: YoutubeError) -> Error {
        if matches!(
            error,
            YoutubeError::ToolUnavailable | YoutubeError::InvalidResponse | YoutubeError::Temporary
        ) {
            self.youtube.note(&format!("{step} {subject}: {error}"));
        }
        provider(error)
    }
}

fn provider(error: YoutubeError) -> Error {
    match error {
        YoutubeError::InvalidInput => Error::Invalid,
        YoutubeError::CookieFile => Error::CookieFile,
        YoutubeError::Authentication => Error::Authentication,
        YoutubeError::Verification => Error::Verification,
        YoutubeError::Throttled => Error::Throttled,
        YoutubeError::Unavailable => Error::Unavailable,
        YoutubeError::Timeout => Error::Timeout,
        YoutubeError::Temporary => Error::Temporary,
        YoutubeError::ToolUnavailable | YoutubeError::InvalidResponse => Error::Tool,
        YoutubeError::TooLarge => Error::TooLarge,
        YoutubeError::Partial => Error::Incomplete,
    }
}
