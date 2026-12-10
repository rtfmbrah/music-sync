use std::{
    fmt::{Display, Formatter},
    path::{Path, PathBuf},
};

use music_sync_core::Metadata;

use crate::model::{
    Artwork, ImportFile, ImportScan, Loudness, Recording, ReleaseInfo, RemotePlaylist, Snapshot,
    State,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Conflict,
    NotFound,
    Busy,
    CookieFile,
    Authentication,
    Verification,
    Throttled,
    BudgetExhausted(u64),
    ProviderBackoff(u64),
    ProviderThrottled(u64),
    ProviderVerification(u64),
    Unavailable,
    Timeout,
    Temporary,
    Tool,
    TooLarge,
    Storage,
    Incomplete,
    WaitingForIndex,
    NavidromeConflict,
    NavidromeChanged,
    /// The owner stopped the job.
    Stopped,
}

impl Display for Error {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        let deadline = |time: &u64| crate::clock(*time);
        match self {
            Self::BudgetExhausted(time) => write!(
                out,
                "The hourly YouTube budget is used up until {}.",
                deadline(time)
            ),
            Self::ProviderBackoff(time) => {
                write!(out, "YouTube asked to wait until {}.", deadline(time))
            }
            Self::ProviderThrottled(time) => write!(
                out,
                "YouTube is limiting requests until {}.",
                deadline(time)
            ),
            Self::ProviderVerification(time) => write!(
                out,
                "YouTube asked for bot verification. Waiting until {}.",
                deadline(time)
            ),
            Self::Invalid => out.write_str("Invalid link or input."),
            Self::Conflict => {
                out.write_str("This source already exists, or something changed meanwhile.")
            }
            Self::NotFound => out.write_str("The requested item was not found."),
            Self::Busy => out.write_str("Another job is running. Try again when it finishes."),
            Self::CookieFile => {
                out.write_str("The cookie file is unreadable or not a private Netscape export.")
            }
            Self::Authentication => out.write_str("YouTube asks to sign in. Import new cookies."),
            Self::Verification => {
                out.write_str("YouTube asked for bot verification. The sync waits.")
            }
            Self::Throttled => out.write_str("YouTube is limiting requests. The sync waits."),
            Self::Unavailable => out.write_str("The video is unavailable."),
            Self::Timeout => out.write_str("A service took too long to answer."),
            Self::Temporary => out.write_str("A connection failed. The next sync tries again."),
            Self::Tool => out.write_str("A media tool failed. The sync log names the cause."),
            Self::TooLarge => out.write_str("The audio is larger than 2 GiB."),
            Self::Storage => out.write_str("Reading or writing the library failed."),
            Self::Incomplete => out.write_str(
                "YouTube listed the playlist incompletely. The last confirmed one stays.",
            ),
            Self::WaitingForIndex => out.write_str(
                "Navidrome has not indexed every track yet. The playlist stays as it is.",
            ),
            Self::NavidromeConflict => out.write_str(
                "The Navidrome playlist changed unexpectedly. Review it before the next sync.",
            ),
            Self::NavidromeChanged => out.write_str(
                "The Navidrome playlist was edited during the sync. The next sync merges it.",
            ),
            Self::Stopped => out.write_str("Stopped."),
        }
    }
}

impl Error {
    pub fn pauses_sync(self) -> bool {
        matches!(
            self,
            Self::Throttled
                | Self::Verification
                | Self::BudgetExhausted(_)
                | Self::ProviderBackoff(_)
                | Self::ProviderThrottled(_)
                | Self::ProviderVerification(_)
        )
    }
}

impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

pub trait StateLock {}
pub trait Store: Send + Sync {
    /// Claims the stored state for one change. Waits a short while for another holder, then
    /// fails with [`Error::Busy`].
    fn lock(&self) -> Result<Box<dyn StateLock>>;
    /// Claims the right to run a long job such as a sync, an import or a library move. Only
    /// one runs at a time; another fails at once with [`Error::Busy`].
    fn job_lock(&self) -> Result<Box<dyn StateLock>>;
    fn load(&self) -> Result<State>;
    fn save(&self, state: &State) -> Result<()>;
}

pub trait Acquirer: Send + Sync {
    fn playlist(&self, id: &str) -> Result<Snapshot>;
    fn inspect(&self, id: &str) -> Result<Recording>;
    fn search(&self, query: &str) -> Result<Vec<Recording>>;
    /// Whether `search_songs` asks a music catalogue; a replacement search skips it otherwise.
    fn searches_songs(&self) -> bool {
        false
    }
    /// Released songs matching `query`, best first. Results may carry only an ID and a title.
    fn search_songs(&self, _query: &str) -> Result<Vec<Recording>> {
        Ok(Vec::new())
    }
    /// Whether `browse_playlist` and `browse_track` read a light web API. The sync then asks
    /// it first and starts the downloader only when it fails.
    fn browses(&self) -> bool {
        false
    }
    /// The playlist as the web API lists it. Fails unless the listing is complete.
    fn browse_playlist(&self, _id: &str) -> Result<Snapshot> {
        Err(Error::Tool)
    }
    /// What the web API knows about a video.
    fn browse_track(&self, _id: &str) -> Result<Recording> {
        Err(Error::Tool)
    }
    fn acquire(&self, recording: &Recording) -> Result<(String, Vec<u32>)>;
    /// Whether acquiring `id` now reuses what `inspect` just fetched, so the download asks
    /// the provider for media only. Such a download does not count against the hourly budget.
    fn reuses_inspection(&self, _id: &str) -> bool {
        false
    }
    fn probe_fingerprint(&self, _: &Recording) -> Result<Vec<u32>> {
        Ok(Vec::new())
    }
    fn present(&self, path: &str) -> bool;
    fn retag(&self, path: &str, id: &str, metadata: &Metadata) -> Result<()>;
    /// Embeds the best available cover into the library file unless it already has one.
    /// With `upgrade`, the file holds a thumbnail this service embedded: it is replaced only
    /// by a better cover, and `Thumbnail` is returned otherwise. A temporary failure leaves
    /// the file unchanged so a later sync can try again.
    fn embed_artwork(
        &self,
        _path: &str,
        _recording: &Recording,
        _upgrade: bool,
    ) -> Result<Artwork> {
        Ok(Artwork::Missing)
    }
    /// Whether a music catalogue is asked for releases and genres.
    fn knows_releases(&self) -> bool {
        false
    }
    /// What the catalogue knows about the track's release: a better album for a single or a
    /// track without one, and the release's genre.
    fn release(&self, _metadata: &Metadata) -> Result<ReleaseInfo> {
        Ok(ReleaseInfo::default())
    }
    /// Whether a lyrics service is asked for tracks without lyrics.
    fn finds_lyrics(&self) -> bool {
        false
    }
    /// Lyrics for the same recording, `None` when the service has none.
    fn lyrics(&self, _metadata: &Metadata) -> Result<Option<String>> {
        Ok(None)
    }
    /// Lyrics YouTube Music shows for the video `id`, asked when the lyrics service had none.
    fn video_lyrics(&self, _id: &str) -> Result<Option<String>> {
        Ok(None)
    }
    /// Whether files are measured for `ReplayGain` tags.
    fn measures_loudness(&self) -> bool {
        false
    }
    /// Measures the file's loudness; `None` when it is silent.
    fn measure_loudness(&self, _path: &str) -> Result<Option<Loudness>> {
        Ok(None)
    }
    /// Writes `ReplayGain` tags for `loudness` and keeps every other tag. `false` when the
    /// file's format cannot carry them.
    fn write_loudness(&self, _path: &str, _loudness: Loudness) -> Result<bool> {
        Ok(false)
    }
    /// The audio file of a library track, for playback in the Web UI.
    fn track_file(&self, _id: &str) -> Result<std::path::PathBuf> {
        Err(Error::NotFound)
    }
    /// A small square JPEG of the cover embedded in a library track, for the Web UI.
    fn track_cover(&self, _id: &str) -> Result<Vec<u8>> {
        Err(Error::NotFound)
    }
    fn cache_cover(&self, source_id: u64, url: &str) -> Result<()>;
    fn cover(&self, source_id: u64) -> Result<Vec<u8>>;
    /// Keeps `image`, cropped to a square, as the owner's cover of a source. The cached cover
    /// from YouTube stays.
    fn store_own_cover(&self, _source_id: u64, _image: &[u8]) -> Result<()> {
        Err(Error::Storage)
    }
    /// The owner's cover of a source.
    fn own_cover(&self, _source_id: u64) -> Result<Vec<u8>> {
        Err(Error::NotFound)
    }
    /// Removes the owner's cover of a source; one already gone is no error.
    fn remove_own_cover(&self, _source_id: u64) -> Result<()> {
        Ok(())
    }
    /// Embeds `image`, cropped to a square, as the cover of a library file, replacing the
    /// cover it has.
    fn embed_own_cover(&self, _path: &str, _image: &[u8]) -> Result<()> {
        Err(Error::Storage)
    }
}

/// Files in the managed library and in folders the owner imports from.
pub trait LibraryFiles: Send + Sync {
    /// The managed library directory in use.
    fn root(&self) -> PathBuf;
    /// Finds audio files and their lyrics below `folder`, skipping the managed library.
    fn scan(&self, folder: &Path) -> Result<ImportScan>;
    fn fingerprint(&self, file: &Path) -> Result<Vec<u32>>;
    /// Copies the audio stream of `file` without recoding into the library under `id`, tags it,
    /// and returns its library-relative path. The original file is never changed.
    fn import(&self, file: &ImportFile, id: &str, metadata: &Metadata) -> Result<String>;
    /// Creates and validates a new library directory and returns its canonical form.
    fn prepare_root(&self, root: &Path) -> Result<PathBuf>;
    fn copy_to(&self, root: &Path, path: &str) -> Result<()>;
    fn switch_root(&self, root: &Path) -> Result<()>;
    fn remove_from(&self, root: &Path, path: &str) -> Result<()>;
    /// Whether playlist files are kept in the library's `_playlists` folder for media servers.
    fn writes_playlists(&self) -> bool {
        false
    }
    /// Writes or replaces `file` in the `_playlists` folder of the library in use.
    fn write_playlist(&self, _file: &str, _content: &str) -> Result<()> {
        Ok(())
    }
    /// Removes `file` from the `_playlists` folder; a file already gone is no error.
    fn remove_playlist(&self, _file: &str) -> Result<()> {
        Ok(())
    }
    /// Writes `image` beside the playlist file `file`, under the same name, as the cover
    /// Navidrome shows for that playlist.
    fn write_playlist_cover(&self, _file: &str, _image: &[u8]) -> Result<()> {
        Ok(())
    }
    /// Removes the cover beside the playlist file `file`, so Navidrome tiles the covers of its
    /// tracks again.
    fn remove_playlist_cover(&self, _file: &str) -> Result<()> {
        Ok(())
    }
}

pub trait PlaylistTarget: Send + Sync {
    fn get(&self, playlist: &str) -> Result<RemotePlaylist>;
    fn find_created(&self, marker: &str) -> Result<Option<String>>;
    fn create(&self, name: &str, marker: &str) -> Result<String>;
    fn resolve(&self, paths: &[String]) -> Result<std::collections::BTreeMap<String, String>>;
    fn replace(&self, playlist: &str, previously_read: &[String], songs: &[String]) -> Result<()>;
    fn upload_cover(&self, playlist: &str, bytes: Vec<u8>) -> Result<()>;
}

pub trait Events: Send + Sync {
    fn progress(&self, job: &crate::model::Job);
    /// A warning that belongs in the sync log but not in a job's message.
    fn note(&self, text: &str);
}
