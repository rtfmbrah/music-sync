use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::Duration,
};

use music_sync_adapters::{
    local::{Media, TextLog, Tools},
    navidrome::{Credentials, Navidrome, read_credential},
    store::SqliteStore,
};
use music_sync_app::{
    App, Pacing,
    ports::{Error, Events, PlaylistTarget, Result, Store},
};
use std::sync::Arc;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch is one environment variable"
)]
pub struct Config {
    pub state: PathBuf,
    /// The configured default library; a directory chosen in Settings or the CLI overrides it.
    pub music: PathBuf,
    pub staging: Option<PathBuf>,
    pub cookie_file: PathBuf,
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub fpcalc: PathBuf,
    pub interval: Duration,
    pub navidrome: Option<String>,
    pub lyrics: bool,
    pub deezer: bool,
    /// Read playlists and track details from YouTube Music's web API before yt-dlp.
    pub youtube_music: bool,
    /// One M3U file per playlist in the library's `_playlists` folder, for Navidrome.
    pub playlist_files: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let state = var_path("MUSIC_SYNC_STATE_DIR")
            .or_else(|| var_path("XDG_STATE_HOME").map(|path| path.join("music-sync")))
            .or_else(|| var_path("HOME").map(|path| path.join(".local/state/music-sync")))
            .ok_or(Error::Invalid)?;
        let state = std::path::absolute(state).map_err(|_| Error::Invalid)?;
        let music = var_path("MUSIC_SYNC_MUSIC_DIR").unwrap_or_else(|| state.join("Music"));
        let music = std::path::absolute(music).map_err(|_| Error::Invalid)?;
        let staging = var_path("MUSIC_SYNC_STAGING_DIR")
            .map(std::path::absolute)
            .transpose()
            .map_err(|_| Error::Invalid)?;
        let cookie_file = var_path("MUSIC_SYNC_YOUTUBE_COOKIES_FILE")
            .unwrap_or_else(|| state.join("credentials/youtube-cookies.txt"));
        Ok(Self {
            state,
            music,
            staging,
            cookie_file,
            yt_dlp: var_path("MUSIC_SYNC_YT_DLP").unwrap_or_else(|| "yt-dlp".into()),
            ffmpeg: var_path("MUSIC_SYNC_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
            ffprobe: var_path("MUSIC_SYNC_FFPROBE").unwrap_or_else(|| "ffprobe".into()),
            fpcalc: var_path("MUSIC_SYNC_FPCALC").unwrap_or_else(|| "fpcalc".into()),
            interval: Duration::from_secs(integer("MUSIC_SYNC_INTERVAL_SECONDS", 21600, 60)?),
            navidrome: env::var("MUSIC_SYNC_NAVIDROME_URL")
                .ok()
                .filter(|value| !value.is_empty()),
            lyrics: env::var("MUSIC_SYNC_LRCLIB").as_deref() != Ok("0"),
            deezer: env::var("MUSIC_SYNC_DEEZER").as_deref() != Ok("0"),
            youtube_music: env::var("MUSIC_SYNC_YTMUSIC_API").as_deref() != Ok("0"),
            playlist_files: env::var("MUSIC_SYNC_PLAYLIST_FILES").as_deref() != Ok("0"),
        })
    }

    pub fn initialize(&self) -> Result<App> {
        self.open(true)
    }

    /// Opens the configured default library instead of the stored one, to record where a copied
    /// library now lives.
    pub fn initialize_at_default(&self) -> Result<App> {
        self.open(false)
    }

    fn open(&self, stored_library: bool) -> Result<App> {
        private_dir(&self.state)?;
        let store = Arc::new(SqliteStore::open(&self.state)?);
        let music = match store.load()?.library_dir {
            Some(dir) if stored_library => PathBuf::from(dir),
            _ => self.music.clone(),
        };
        let events = Arc::new(TextLog::new(self.state.join("sync.log")));
        let log = Arc::clone(&events);
        let media = Arc::new(
            self.media_at(&music)?
                .with_notes(Arc::new(move |line: &str| log.note(line))),
        );
        let navidrome = if self.publishing_enabled() {
            self.nav_client()?
                .map(|target| Arc::new(target) as Arc<dyn PlaylistTarget>)
        } else {
            None
        };
        let pacing = Pacing {
            minimum_interval: Duration::from_secs(integer("MUSIC_SYNC_PACE_SECONDS", 8, 5)?),
            hourly_requests: integer("MUSIC_SYNC_HOURLY_BUDGET", 250, 1)?
                .try_into()
                .map_err(|_| Error::Invalid)?,
            cooldown: Duration::from_secs(integer("MUSIC_SYNC_COOLDOWN_SECONDS", 1800, 60)?),
        };
        Ok(App::new(
            store,
            media.clone(),
            media,
            navidrome,
            events,
            pacing,
        ))
    }

    /// Media tools for the configured default library, for commands that need no catalog.
    pub fn media(&self) -> Result<Media> {
        self.media_at(&self.music)
    }

    fn media_at(&self, music: &Path) -> Result<Media> {
        private_dir(&self.state)?;
        let youtube_cache = self.state.join("yt-dlp-cache");
        private_dir(&youtube_cache)?;
        Media::new(
            Tools {
                yt_dlp: self.yt_dlp.clone(),
                ffmpeg: self.ffmpeg.clone(),
                ffprobe: self.ffprobe.clone(),
                fpcalc: self.fpcalc.clone(),
            },
            Some(self.cookie_file.clone()),
            music,
            self.staging.clone(),
            self.state.join("covers"),
            self.lyrics,
            self.deezer,
        )?
        .with_youtube_music(self.youtube_music)?
        .with_playlist_files(self.playlist_files)
        .with_youtube_cache(youtube_cache)
    }

    pub fn nav_client(&self) -> Result<Option<Navidrome>> {
        let Some(url) = &self.navidrome else {
            return Ok(None);
        };
        let credentials = if let Some(api_key) = var_path("MUSIC_SYNC_NAVIDROME_API_KEY_FILE") {
            Credentials::Key(read_credential(&api_key)?)
        } else {
            let user = env::var("MUSIC_SYNC_NAVIDROME_USER").map_err(|_| Error::Authentication)?;
            let path =
                var_path("MUSIC_SYNC_NAVIDROME_PASSWORD_FILE").ok_or(Error::Authentication)?;
            Credentials::Password {
                user,
                password: read_credential(&path)?,
            }
        };
        let jellyfin = var_path("MUSIC_SYNC_NAVIDROME_JELLYFIN_TOKEN_FILE")
            .map(|path| read_credential(&path))
            .transpose()?;
        let library =
            env::var("MUSIC_SYNC_NAVIDROME_LIBRARY_PREFIX").map_err(|_| Error::Invalid)?;
        Navidrome::new(url, &library, credentials, jellyfin).map(Some)
    }

    pub fn publishing_enabled(&self) -> bool {
        self.navidrome.is_some() && env::var("MUSIC_SYNC_NAVIDROME_PUBLISH").as_deref() == Ok("1")
    }
}

fn integer(name: &str, fallback: u64, min: u64) -> Result<u64> {
    match env::var(name) {
        Ok(value) => value
            .parse::<u64>()
            .ok()
            .filter(|count| *count >= min)
            .ok_or(Error::Invalid),
        Err(env::VarError::NotPresent) => Ok(fallback),
        Err(_) => Err(Error::Invalid),
    }
}

fn var_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn private_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder
        .mode(0o700)
        .recursive(true)
        .create(path)
        .map_err(|_| Error::Storage)
}
