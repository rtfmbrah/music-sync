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

use crate::stored::{Secret, Stored};

/// Environment variables the Web UI can also set. A variable that is set wins.
pub mod var {
    pub const NAVIDROME_URL: &str = "MUSIC_SYNC_NAVIDROME_URL";
    pub const NAVIDROME_LIBRARY_PREFIX: &str = "MUSIC_SYNC_NAVIDROME_LIBRARY_PREFIX";
    pub const NAVIDROME_USER: &str = "MUSIC_SYNC_NAVIDROME_USER";
    pub const NAVIDROME_PASSWORD_FILE: &str = "MUSIC_SYNC_NAVIDROME_PASSWORD_FILE";
    pub const NAVIDROME_API_KEY_FILE: &str = "MUSIC_SYNC_NAVIDROME_API_KEY_FILE";
    pub const NAVIDROME_JELLYFIN_TOKEN_FILE: &str = "MUSIC_SYNC_NAVIDROME_JELLYFIN_TOKEN_FILE";
    pub const NAVIDROME_PUBLISH: &str = "MUSIC_SYNC_NAVIDROME_PUBLISH";
    pub const YOUTUBE_MUSIC: &str = "MUSIC_SYNC_YTMUSIC_API";
    pub const LYRICS: &str = "MUSIC_SYNC_LRCLIB";
    pub const DEEZER: &str = "MUSIC_SYNC_DEEZER";
    pub const PLAYLIST_FILES: &str = "MUSIC_SYNC_PLAYLIST_FILES";
    pub const PACE_SECONDS: &str = "MUSIC_SYNC_PACE_SECONDS";
    pub const HOURLY_BUDGET: &str = "MUSIC_SYNC_HOURLY_BUDGET";
    pub const COOLDOWN_SECONDS: &str = "MUSIC_SYNC_COOLDOWN_SECONDS";

    /// Whether the environment sets `name`, so the Web UI shows it as set there.
    pub fn set(name: &str) -> bool {
        std::env::var_os(name).is_some_and(|value| !value.is_empty())
    }
}

/// The tools for one library folder, and Navidrome when publishing is on.
type Parts = (Arc<Media>, Option<Arc<dyn PlaylistTarget>>);

/// The smallest request gap, hourly budget and cooldown the service accepts.
pub const MIN_PACE_SECONDS: u64 = 5;
pub const MIN_HOURLY_BUDGET: u64 = 1;
pub const MIN_COOLDOWN_SECONDS: u64 = 60;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch is one environment variable or stored setting"
)]
#[derive(Clone)]
pub struct Config {
    pub state: PathBuf,
    /// The configured default library. A directory chosen in Settings or the CLI overrides it.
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
    /// Push playlists to Navidrome after each sync.
    pub publish: bool,
    pub pacing: Pacing,
    /// What the Web UI stored. The fields above already include it.
    pub stored: Stored,
}

impl Config {
    /// The environment, then the settings stored by the Web UI, then the defaults.
    pub fn load() -> Result<Self> {
        let state = var_path("MUSIC_SYNC_STATE_DIR")
            .or_else(|| var_path("XDG_STATE_HOME").map(|path| path.join("music-sync")))
            .or_else(|| var_path("HOME").map(|path| path.join(".local/state/music-sync")))
            .ok_or(Error::Invalid)?;
        let state = std::path::absolute(state).map_err(|_| Error::Invalid)?;
        let stored = Stored::load(&state)?;
        let music = var_path("MUSIC_SYNC_MUSIC_DIR").unwrap_or_else(|| state.join("Music"));
        let music = std::path::absolute(music).map_err(|_| Error::Invalid)?;
        let staging = var_path("MUSIC_SYNC_STAGING_DIR")
            .map(std::path::absolute)
            .transpose()
            .map_err(|_| Error::Invalid)?;
        let cookie_file = var_path("MUSIC_SYNC_YOUTUBE_COOKIES_FILE")
            .unwrap_or_else(|| state.join("credentials/youtube-cookies.txt"));
        let navidrome = env::var(var::NAVIDROME_URL)
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| stored.navidrome_url.clone());
        let publish = navidrome.is_some()
            && match env::var(var::NAVIDROME_PUBLISH) {
                Ok(value) if !value.is_empty() => value == "1",
                _ => stored.navidrome_publish.unwrap_or(false),
            };
        let pacing = Pacing {
            minimum_interval: Duration::from_secs(integer(
                var::PACE_SECONDS,
                stored.pace_seconds.unwrap_or(8),
                MIN_PACE_SECONDS,
            )?),
            hourly_requests: integer(
                var::HOURLY_BUDGET,
                stored.hourly_budget.unwrap_or(250),
                MIN_HOURLY_BUDGET,
            )?
            .try_into()
            .map_err(|_| Error::Invalid)?,
            cooldown: Duration::from_secs(integer(
                var::COOLDOWN_SECONDS,
                stored.cooldown_seconds.unwrap_or(1800),
                MIN_COOLDOWN_SECONDS,
            )?),
        };
        Ok(Self {
            music,
            staging,
            cookie_file,
            yt_dlp: var_path("MUSIC_SYNC_YT_DLP").unwrap_or_else(|| "yt-dlp".into()),
            ffmpeg: var_path("MUSIC_SYNC_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
            ffprobe: var_path("MUSIC_SYNC_FFPROBE").unwrap_or_else(|| "ffprobe".into()),
            fpcalc: var_path("MUSIC_SYNC_FPCALC").unwrap_or_else(|| "fpcalc".into()),
            interval: Duration::from_secs(integer("MUSIC_SYNC_INTERVAL_SECONDS", 21600, 60)?),
            navidrome,
            lyrics: switch(var::LYRICS, stored.lyrics),
            deezer: switch(var::DEEZER, stored.deezer),
            youtube_music: switch(var::YOUTUBE_MUSIC, stored.youtube_music),
            playlist_files: switch(var::PLAYLIST_FILES, stored.playlist_files),
            publish,
            pacing,
            stored,
            state,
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
        let events: Arc<dyn Events> = Arc::new(TextLog::new(self.state.join("sync.log")));
        let (media, navidrome) = self.parts(&music, Arc::clone(&events))?;
        Ok(App::new(
            store,
            media.clone(),
            media,
            navidrome,
            events,
            self.pacing,
        ))
    }

    /// The running application with these settings: the same catalog, library folder, log and
    /// request budget, with the tools and Navidrome built anew.
    #[cfg(feature = "web")]
    pub fn reconfigure(&self, app: &App) -> Result<App> {
        let (media, navidrome) = self.parts(&app.library_dir(), app.events())?;
        Ok(app.reconfigured(media.clone(), media, navidrome, self.pacing))
    }

    fn parts(&self, music: &Path, events: Arc<dyn Events>) -> Result<Parts> {
        let media = Arc::new(
            self.media_at(music)?
                .with_notes(Arc::new(move |line: &str| events.note(line))),
        );
        let navidrome = if self.publish {
            self.nav_client()?
                .map(|target| Arc::new(target) as Arc<dyn PlaylistTarget>)
        } else {
            None
        };
        Ok((media, navidrome))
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

    /// Whether the environment names any Navidrome sign-in detail. Then the environment holds
    /// all of them and stored ones are not used.
    pub fn navidrome_sign_in_from_env() -> bool {
        [
            var::NAVIDROME_API_KEY_FILE,
            var::NAVIDROME_USER,
            var::NAVIDROME_PASSWORD_FILE,
        ]
        .into_iter()
        .any(var::set)
    }

    /// The Navidrome client, when an address is set. Sign-in details come from the environment
    /// when it names any of them, otherwise from what the Web UI stored.
    pub fn nav_client(&self) -> Result<Option<Navidrome>> {
        let Some(url) = &self.navidrome else {
            return Ok(None);
        };
        let credentials = if Self::navidrome_sign_in_from_env() {
            if let Some(api_key) = var_path(var::NAVIDROME_API_KEY_FILE) {
                Credentials::Key(read_credential(&api_key)?)
            } else {
                let user = env::var(var::NAVIDROME_USER).map_err(|_| Error::Authentication)?;
                let path = var_path(var::NAVIDROME_PASSWORD_FILE).ok_or(Error::Authentication)?;
                Credentials::Password {
                    user,
                    password: read_credential(&path)?,
                }
            }
        } else if Secret::NavidromeApiKey.stored(&self.state) {
            Credentials::Key(read_credential(&Secret::NavidromeApiKey.path(&self.state))?)
        } else {
            Credentials::Password {
                user: self
                    .stored
                    .navidrome_user
                    .clone()
                    .ok_or(Error::Authentication)?,
                password: read_credential(&Secret::NavidromePassword.path(&self.state))?,
            }
        };
        let jellyfin = var_path(var::NAVIDROME_JELLYFIN_TOKEN_FILE)
            .or_else(|| {
                Secret::JellyfinToken
                    .stored(&self.state)
                    .then(|| Secret::JellyfinToken.path(&self.state))
            })
            .map(|path| read_credential(&path))
            .transpose()?;
        let library = env::var(var::NAVIDROME_LIBRARY_PREFIX)
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| self.stored.navidrome_library_prefix.clone())
            .ok_or(Error::Invalid)?;
        Navidrome::new(url, &library, credentials, jellyfin).map(Some)
    }

    pub fn publishing_enabled(&self) -> bool {
        self.publish
    }
}

/// An on/off setting: off when the environment sets it to 0, on when it sets anything else,
/// otherwise as stored, and on by default. An empty variable counts as not set.
fn switch(name: &str, stored: Option<bool>) -> bool {
    match env::var(name) {
        Ok(value) if !value.is_empty() => value != "0",
        _ => stored.unwrap_or(true),
    }
}

fn integer(name: &str, fallback: u64, min: u64) -> Result<u64> {
    match env::var(name) {
        Ok(value) => value
            .parse::<u64>()
            .ok()
            .filter(|count| *count >= min)
            .ok_or(Error::Invalid),
        Err(env::VarError::NotPresent) => Ok(fallback.max(min)),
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
