use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

mod cookies;
mod music;
mod output;
mod process;
mod tags;
#[cfg(test)]
mod tests;
pub use cookies::rejection_marker;
use cookies::{copy_cookie, note_sign_in, persist_rotated_cookies};
pub use music::YoutubeMusic;
pub(crate) use output::json;
use output::{
    download_path, hidden_unavailable, parse_playlist, parse_track, partial_warning,
    provider_error, tool_reason, valid_id, watch_url,
};
use process::run;
pub(crate) use process::{ProcessOutput, media_command, resolve_tool, supervise};
use tags::audio_extension;
pub(crate) use tags::image_mime;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(120);
const MEDIA_TIMEOUT: Duration = Duration::from_secs(600);
/// The largest audio file a download keeps, as large as an upload may be. Hour-long mixes and
/// ambience tracks reach several hundred megabytes.
const DOWNLOAD_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const STDOUT_LIMIT: usize = 64 * 1024 * 1024;
const STDERR_LIMIT: usize = 256 * 1024;
const COOKIE_LIMIT: u64 = 512 * 1024;
/// Signed media URLs in an inspected info JSON stay valid for hours; reuse them only briefly.
const INFO_REUSE: Duration = Duration::from_secs(15 * 60);
const INFO_KEEP: usize = 4;
const INFO_LIMIT: usize = 16 * 1024 * 1024;

/// Receives a line about a failed tool call for the sync log.
pub type Notes = Arc<dyn Fn(&str) + Send + Sync>;

pub struct Youtube {
    yt_dlp: PathBuf,
    ffmpeg: PathBuf,
    fpcalc: PathBuf,
    cookie_file: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    inspected: Mutex<VecDeque<(String, Instant, Vec<u8>)>>,
    notes: Option<Notes>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YoutubeError {
    InvalidInput,
    CookieFile,
    Authentication,
    Verification,
    Throttled,
    Unavailable,
    Timeout,
    Temporary,
    ToolUnavailable,
    InvalidResponse,
    TooLarge,
    /// A listing came back without some of its entries.
    Partial,
}

impl fmt::Display for YoutubeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidInput => "invalid YouTube identifier or input",
            Self::CookieFile => "the configured cookie file could not be read securely",
            Self::Authentication => "YouTube authentication is required or cookies are unusable",
            Self::Verification => "YouTube requested bot verification",
            Self::Throttled => "YouTube is limiting requests",
            Self::Unavailable => "the selected YouTube resource is unavailable",
            Self::Timeout => "the media operation timed out",
            Self::Temporary => "the media operation failed and may be retried",
            Self::ToolUnavailable => "a required media tool could not be started",
            Self::InvalidResponse => "YouTube or the media tool returned an invalid response",
            Self::TooLarge => "the audio is larger than the download limit",
            Self::Partial => "the listing was incomplete",
        })
    }
}

impl std::error::Error for YoutubeError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub entries: Vec<PlaylistEntry>,
    pub total: Option<usize>,
    pub complete: bool,
    pub hidden_unavailable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub ordinal: usize,
    pub video_id: Option<String>,
    pub occurrence_id: Option<String>,
    pub title: Option<String>,
    pub channel: Option<String>,
    pub duration_secs: Option<u32>,
    pub unavailable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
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
    pub album_audio: bool,
}

impl Youtube {
    pub fn new(
        yt_dlp: PathBuf,
        ffmpeg: PathBuf,
        fpcalc: PathBuf,
        cookie_file: Option<PathBuf>,
    ) -> Self {
        Self {
            yt_dlp: resolve_tool(yt_dlp),
            ffmpeg: resolve_tool(ffmpeg),
            fpcalc: resolve_tool(fpcalc),
            cookie_file,
            cache_dir: None,
            inspected: Mutex::new(VecDeque::new()),
            notes: None,
        }
    }

    /// Sends a short line about each failed tool call to `notes`.
    pub fn with_notes(mut self, notes: Notes) -> Self {
        self.notes = Some(notes);
        self
    }

    pub(crate) fn note(&self, line: &str) {
        if let Some(notes) = &self.notes {
            notes(line);
        }
    }

    /// Lets yt-dlp keep its player and signature cache in a private directory, so each
    /// invocation does not fetch the player script again.
    pub fn with_cache_dir(mut self, directory: PathBuf) -> Self {
        self.cache_dir = Some(directory);
        self
    }

    fn remember(&self, id: &str, info: &[u8]) {
        if info.len() > INFO_LIMIT {
            return;
        }
        if let Ok(mut inspected) = self.inspected.lock() {
            inspected.retain(|(known, at, _)| known != id && at.elapsed() < INFO_REUSE);
            if inspected.len() >= INFO_KEEP {
                inspected.pop_front();
            }
            inspected.push_back((id.to_owned(), Instant::now(), info.to_vec()));
        }
    }

    /// Whether a download of `id` would reuse the info of a recent inspection.
    pub fn remembers(&self, id: &str) -> bool {
        self.inspected.lock().is_ok_and(|inspected| {
            inspected
                .iter()
                .any(|(known, at, _)| known == id && at.elapsed() < INFO_REUSE)
        })
    }

    fn recall(&self, id: &str) -> Option<Vec<u8>> {
        let mut inspected = self.inspected.lock().ok()?;
        let index = inspected
            .iter()
            .position(|(known, at, _)| known == id && at.elapsed() < INFO_REUSE)?;
        inspected.remove(index).map(|(_, _, info)| info)
    }

    pub fn playlist(&self, playlist_id: &str) -> Result<Playlist, YoutubeError> {
        if !valid_id(playlist_id, 2, 128) {
            return Err(YoutubeError::InvalidInput);
        }
        let output = self.yt(
            |command| {
                command
                    .args([
                        "--flat-playlist",
                        "--dump-single-json",
                        "--yes-playlist",
                        "--",
                    ])
                    .arg(format!(
                        "https://music.youtube.com/playlist?list={playlist_id}"
                    ));
            },
            LOOKUP_TIMEOUT,
        )?;
        let mut playlist = parse_playlist(
            playlist_id,
            &json(&output.stdout)?,
            partial_warning(&output.stderr),
        )?;
        playlist.hidden_unavailable = hidden_unavailable(&output.stderr);
        Ok(playlist)
    }

    pub fn inspect(&self, id: &str) -> Result<Track, YoutubeError> {
        let url = watch_url(id)?;
        let output = self.yt(
            |command| {
                command
                    .args(["--dump-single-json", "--no-playlist", "--"])
                    .arg(url);
            },
            LOOKUP_TIMEOUT,
        )?;
        let track = parse_track(&json(&output.stdout)?)?;
        if track.id != id {
            return Err(YoutubeError::InvalidResponse);
        }
        self.remember(id, &output.stdout);
        Ok(track)
    }

    pub fn search(&self, query: &str) -> Result<Vec<Track>, YoutubeError> {
        let query = query.trim();
        if query.is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
            return Err(YoutubeError::InvalidInput);
        }
        let output = self.yt(
            |command| {
                command
                    .args(["--flat-playlist", "--dump-single-json", "--"])
                    .arg(format!("ytsearch10:{query}"));
            },
            LOOKUP_TIMEOUT,
        )?;
        let response = json(&output.stdout)?;
        let entries = response["entries"]
            .as_array()
            .ok_or(YoutubeError::InvalidResponse)?;
        Ok(entries
            .iter()
            .take(10)
            .filter_map(|entry| parse_track(entry).ok())
            .collect())
    }

    /// YouTube Music's song search, which lists released audio before videos about a song.
    /// Its flat results carry the video ID and the song title, but no artist or length.
    pub fn search_songs(&self, query: &str) -> Result<Vec<Track>, YoutubeError> {
        let query = query.trim();
        if query.is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
            return Err(YoutubeError::InvalidInput);
        }
        let mut url = url::Url::parse("https://music.youtube.com/search")
            .map_err(|_| YoutubeError::InvalidInput)?;
        url.query_pairs_mut().append_pair("q", query);
        url.set_fragment(Some("songs"));
        let output = self.yt(
            |command| {
                command
                    .args([
                        "--flat-playlist",
                        "--dump-single-json",
                        "--playlist-end",
                        "5",
                        "--",
                    ])
                    .arg(url.as_str());
            },
            LOOKUP_TIMEOUT,
        )?;
        let response = json(&output.stdout)?;
        let entries = response["entries"]
            .as_array()
            .ok_or(YoutubeError::InvalidResponse)?;
        Ok(entries
            .iter()
            .take(5)
            .filter_map(|entry| parse_track(entry).ok())
            .collect())
    }

    pub fn download(
        &self,
        id: &str,
        directory: &Path,
        metadata: &Track,
    ) -> Result<PathBuf, YoutubeError> {
        let url = watch_url(id)?;
        let directory = directory
            .canonicalize()
            .map_err(|_| YoutubeError::Temporary)?;
        let download_dir = TempDir::new_in(&directory).map_err(|_| YoutubeError::Temporary)?;
        // A fresh info JSON from `inspect` already carries the resolved formats. Loading it
        // skips the second watch-page and player request; it stays outside the media tree.
        let info_dir = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let info = self
            .recall(id)
            .map(|info| {
                let path = info_dir.path().join("info.json");
                fs::write(&path, info).map(|()| path)
            })
            .transpose()
            .map_err(|_| YoutubeError::Temporary)?;
        let output = self.yt(
            |command| {
                if self.ffmpeg.is_absolute() {
                    command.arg("--ffmpeg-location").arg(&self.ffmpeg);
                }
                command
                    .args([
                        "--no-playlist",
                        "--no-simulate",
                        "--no-write-info-json",
                        "--no-embed-thumbnail",
                        "--no-embed-metadata",
                        "--abort-on-unavailable-fragments",
                        "--no-mtime",
                        "--max-filesize",
                        &DOWNLOAD_LIMIT.to_string(),
                        "--format",
                        "bestaudio/best",
                        "--extract-audio",
                        "--audio-format",
                        "best",
                        "--paths",
                    ])
                    .arg(download_dir.path())
                    .args([
                        "--output",
                        "download.%(ext)s",
                        "--print",
                        "after_move:%(filepath)j",
                    ]);
                match &info {
                    Some(path) => command.arg("--load-info-json").arg(path),
                    None => command.arg("--").arg(&url),
                };
            },
            download_timeout(metadata.duration_secs),
        )?;
        // yt-dlp skips a file over `--max-filesize` without an error and without a path.
        if output.stdout.trim_ascii().is_empty() {
            return Err(YoutubeError::TooLarge);
        }
        let file = download_path(download_dir.path(), &output.stdout)?;
        let extension = audio_extension(&file).ok_or(YoutubeError::InvalidResponse)?;
        let staged = download_dir.path().join(format!("tagged.{extension}"));
        self.remux(&file, &staged, Some(metadata), true, None, &[])?;
        let final_path = directory.join(format!("{id}.{extension}"));
        // The staging directory resides on the destination filesystem. Linking publishes
        // a complete file while preserving another caller's file if its name already exists.
        fs::hard_link(&staged, &final_path).map_err(|_| YoutubeError::Temporary)?;
        sync_directory(&directory)?;
        Ok(final_path)
    }

    fn yt(
        &self,
        args: impl FnOnce(&mut Command),
        timeout: Duration,
    ) -> Result<ProcessOutput, YoutubeError> {
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let cookie_copy = self
            .cookie_file
            .as_ref()
            .filter(|path| !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound))
            .map(|path| copy_cookie(path, scratch.path()))
            .transpose()?;
        let mut command = media_command(&self.yt_dlp, scratch.path());
        match &self.cache_dir {
            Some(directory) => command.arg("--cache-dir").arg(directory),
            None => command.arg("--no-cache-dir"),
        };
        command.args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-remote-components",
            "--no-mark-watched",
            "--abort-on-error",
            "--quiet",
            "--no-progress",
            "--color",
            "never",
            "--socket-timeout",
            "20",
            "--retries",
            "1",
            "--fragment-retries",
            "1",
            "--extractor-retries",
            "0",
        ]);
        command.args(["--js-runtimes", "node"]);
        if let Some(copy) = &cookie_copy {
            command.arg("--cookies").arg(copy.file.path());
        }
        args(&mut command);
        let (status, output) = run(command, timeout)?;
        if let (Some(copy), Some(original)) = (&cookie_copy, &self.cookie_file) {
            note_sign_in(original, &output.stderr, status.success());
            // Best effort: a failed write-back leaves the previous cookie file in place.
            if status.success() {
                let _ = persist_rotated_cookies(original, copy, &output.stderr);
            }
        }
        if !status.success() {
            let error = provider_error(&output.stderr);
            // Known failures speak for themselves. For the rest, yt-dlp's own words help.
            if matches!(
                error,
                YoutubeError::Temporary | YoutubeError::ToolUnavailable
            ) && let Some(reason) = tool_reason(&output.stderr)
            {
                self.note(&format!("yt-dlp: {reason}"));
            }
            return Err(error);
        }
        Ok(output)
    }
}

/// Ten minutes, and a quarter of the track's length on top for hour-long mixes.
fn download_timeout(duration_secs: Option<u32>) -> Duration {
    MEDIA_TIMEOUT + Duration::from_secs(u64::from(duration_secs.unwrap_or(0)) / 4)
}

fn regular_file(path: &Path) -> Result<fs::Metadata, YoutubeError> {
    let data = fs::symlink_metadata(path).map_err(|_| YoutubeError::Temporary)?;
    if !data.is_file() || data.len() == 0 {
        return Err(YoutubeError::InvalidInput);
    }
    Ok(data)
}

pub(crate) fn sync_directory(path: &Path) -> Result<(), YoutubeError> {
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| YoutubeError::Temporary)
}
