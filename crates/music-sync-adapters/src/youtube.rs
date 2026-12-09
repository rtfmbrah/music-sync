use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir};
use url::Url;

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

pub struct Youtube {
    yt_dlp: PathBuf,
    ffmpeg: PathBuf,
    fpcalc: PathBuf,
    cookie_file: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    inspected: Mutex<VecDeque<(String, Instant, Vec<u8>)>>,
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
            Self::InvalidResponse => "the media tool returned an invalid response",
            Self::TooLarge => "the audio is larger than the download limit",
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
                fs::write(&path, info).map(|_| path)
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
        self.remux(&file, &staged, Some(metadata), true, None)?;
        let final_path = directory.join(format!("{id}.{extension}"));
        // The staging directory resides on the destination filesystem. Linking publishes
        // a complete file while preserving another caller's file if its name already exists.
        fs::hard_link(&staged, &final_path).map_err(|_| YoutubeError::Temporary)?;
        sync_directory(&directory)?;
        Ok(final_path)
    }

    #[cfg(test)]
    fn retag(&self, path: &Path, metadata: &Track) -> Result<(), YoutubeError> {
        let stage = path.parent().ok_or(YoutubeError::InvalidInput)?;
        self.retag_in(path, metadata, stage)
    }

    pub fn retag_in(
        &self,
        path: &Path,
        metadata: &Track,
        stage: &Path,
    ) -> Result<(), YoutubeError> {
        // Remuxing copies only the audio stream, so the cover is carried over explicitly.
        let cover = self.cover(path)?;
        self.rewrite(path, stage, Some(metadata), cover.as_deref())
    }

    /// Embeds `cover` and keeps every tag of the file.
    pub fn embed_cover(&self, path: &Path, cover: &[u8], stage: &Path) -> Result<(), YoutubeError> {
        self.rewrite(path, stage, None, Some(cover))
    }

    /// The cover embedded in an audio file, if it has one.
    pub fn cover(&self, path: &Path) -> Result<Option<Vec<u8>>, YoutubeError> {
        regular_file(path)?;
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let target = scratch.path().join("cover.img");
        let mut command = media_command(&self.ffmpeg, scratch.path());
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-n",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:v:0?",
                "-frames:v",
                "1",
                "-c",
                "copy",
                "-f",
                "image2",
                "-update",
                "1",
            ])
            .arg(&target);
        let (status, output) = run(command, LOOKUP_TIMEOUT)?;
        if !status.success() {
            // FFmpeg refuses to write an output without streams: the file has no cover.
            return if String::from_utf8_lossy(&output.stderr)
                .contains("does not contain any stream")
            {
                Ok(None)
            } else {
                Err(YoutubeError::Temporary)
            };
        }
        let bytes = fs::read(&target).map_err(|_| YoutubeError::Temporary)?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }

    /// A `size`-pixel square JPEG of the cover embedded in `path`, written to `target`.
    /// `Ok(false)` means the file has no cover.
    pub fn cover_preview(
        &self,
        path: &Path,
        target: &Path,
        size: u32,
    ) -> Result<bool, YoutubeError> {
        regular_file(path)?;
        let scratch = target.parent().ok_or(YoutubeError::InvalidInput)?;
        let mut command = media_command(&self.ffmpeg, scratch);
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args(["-map", "0:v:0?", "-frames:v", "1", "-vf"])
            .arg(format!(
                "scale={size}:{size}:force_original_aspect_ratio=increase,crop={size}:{size}"
            ))
            .args(["-q:v", "4", "-f", "image2", "-update", "1"])
            .arg(target);
        let (status, output) = run(command, LOOKUP_TIMEOUT)?;
        if status.success() {
            return Ok(true);
        }
        if String::from_utf8_lossy(&output.stderr).contains("does not contain any stream") {
            Ok(false)
        } else {
            Err(YoutubeError::Temporary)
        }
    }

    /// A square JPEG of at most 1200 pixels: the centre of `image`. That is the album art of
    /// a YouTube Music track, whose thumbnail shows the cover between black bars.
    pub fn square_cover(&self, image: &[u8]) -> Result<Vec<u8>, YoutubeError> {
        let extension = match image_mime(image) {
            Some("image/jpeg") => "jpg",
            Some("image/png") => "png",
            Some("image/webp") => "webp",
            _ => return Err(YoutubeError::InvalidInput),
        };
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let source = scratch.path().join(format!("source.{extension}"));
        let target = scratch.path().join("cover.jpg");
        fs::write(&source, image).map_err(|_| YoutubeError::Temporary)?;
        let mut command = media_command(&self.ffmpeg, scratch.path());
        command
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-n",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(&source)
            .args([
                "-vf",
                "crop='min(iw,ih)':'min(iw,ih)',scale='min(iw,1200)':'min(ih,1200)'",
                "-frames:v",
                "1",
                "-q:v",
                "2",
                "-f",
                "image2",
                "-update",
                "1",
            ])
            .arg(&target);
        supervise(command, LOOKUP_TIMEOUT)?;
        let bytes = fs::read(&target).map_err(|_| YoutubeError::Temporary)?;
        if image_mime(&bytes) != Some("image/jpeg") {
            return Err(YoutubeError::InvalidResponse);
        }
        Ok(bytes)
    }

    fn rewrite(
        &self,
        path: &Path,
        stage: &Path,
        metadata: Option<&Track>,
        cover: Option<&[u8]>,
    ) -> Result<(), YoutubeError> {
        let source_mode = regular_file(path)?.mode() & 0o777;
        let path = path.canonicalize().map_err(|_| YoutubeError::Temporary)?;
        let extension = audio_extension(&path).ok_or(YoutubeError::InvalidInput)?;
        let directory = path.parent().ok_or(YoutubeError::InvalidInput)?;
        let scratch = TempDir::new_in(stage).map_err(|_| YoutubeError::Temporary)?;
        let tagged = scratch.path().join(format!("tagged.{extension}"));
        self.remux(&path, &tagged, metadata, false, cover)?;
        File::open(&tagged)
            .and_then(|file| {
                file.set_permissions(fs::Permissions::from_mode(source_mode))?;
                file.sync_all()
            })
            .map_err(|_| YoutubeError::Temporary)?;
        fs::rename(&tagged, &path).map_err(|_| YoutubeError::Temporary)?;
        sync_directory(directory)
    }

    pub fn fingerprint(&self, path: &Path) -> Result<Vec<u32>, YoutubeError> {
        regular_file(path)?;
        let path = path.canonicalize().map_err(|_| YoutubeError::Temporary)?;
        let scratch = TempDir::new().map_err(|_| YoutubeError::Temporary)?;
        let mut command = media_command(&self.fpcalc, scratch.path());
        command.args(["-raw", "-json", "-length", "120"]).arg(path);
        let output = supervise(command, LOOKUP_TIMEOUT)?;
        let response = json(&output.stdout)?;
        let values = response["fingerprint"]
            .as_array()
            .filter(|values| !values.is_empty() && values.len() < 65_536)
            .ok_or(YoutubeError::InvalidResponse)?;
        values
            .iter()
            .map(|value| {
                // fpcalc has emitted both signed and unsigned 32-bit words.
                value
                    .as_i64()
                    .filter(|word| (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(word))
                    .map(|word| word as u32)
                    .ok_or(YoutubeError::InvalidResponse)
            })
            .collect()
    }

    pub(crate) fn remux(
        &self,
        path: &Path,
        output: &Path,
        metadata: Option<&Track>,
        fresh: bool,
        cover: Option<&[u8]>,
    ) -> Result<(), YoutubeError> {
        let scratch = output.parent().ok_or(YoutubeError::InvalidInput)?;
        let mut command = media_command(&self.ffmpeg, scratch);
        command.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-n",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ]);
        command.arg(path);
        // Ogg files keep pictures in the METADATA_BLOCK_PICTURE comment, which FFmpeg reads
        // from a metadata file; the argument would exceed the kernel's length limit. MP4,
        // MP3 and FLAC take the picture as an attached video stream. WAV cannot hold one.
        let picture = match (cover, audio_extension(output)) {
            (Some(cover), Some("opus" | "ogg")) => {
                let file = scratch.join("cover.ffmeta");
                let comment = escape_ffmetadata(&base64(&picture_block(cover)?));
                fs::write(
                    &file,
                    format!(";FFMETADATA1\nMETADATA_BLOCK_PICTURE={comment}\n"),
                )
                .map_err(|_| YoutubeError::Temporary)?;
                command.args(["-f", "ffmetadata", "-i"]).arg(file);
                Some(false)
            }
            (Some(cover), Some("m4a" | "mp3" | "flac")) => {
                let file = scratch.join("cover.img");
                fs::write(&file, cover).map_err(|_| YoutubeError::Temporary)?;
                command.arg("-i").arg(file);
                Some(true)
            }
            _ => None,
        };
        command.args(["-map", "0:a:0", "-map_chapters", "-1", "-c:a", "copy"]);
        if picture == Some(true) {
            command.args([
                "-map",
                "1:0",
                "-c:v",
                "copy",
                "-disposition:v:0",
                "attached_pic",
            ]);
        }
        if picture == Some(false) {
            command.args(["-map_metadata:g", "1:g"]);
        } else if fresh {
            command.args(["-map_metadata", "-1"]);
        }
        if fresh {
            command.args(["-map_metadata:s:a:0", "-1"]);
        }
        if let Some(metadata) = metadata {
            write_tag_args(&mut command, output, metadata);
        }
        command.arg(output);
        supervise(command, MEDIA_TIMEOUT)?;
        regular_file(output)?;
        File::open(output)
            .and_then(|file| file.sync_all())
            .map_err(|_| YoutubeError::Temporary)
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
            return Err(provider_error(&output.stderr));
        }
        Ok(output)
    }
}

fn valid_id(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn watch_url(id: &str) -> Result<String, YoutubeError> {
    if !valid_id(id, 11, 11) {
        return Err(YoutubeError::InvalidInput);
    }
    Ok(format!("https://music.youtube.com/watch?v={id}"))
}

fn parse_playlist(id: &str, response: &Value, suspicious: bool) -> Result<Playlist, YoutubeError> {
    if response["id"].as_str() != Some(id) {
        return Err(YoutubeError::InvalidResponse);
    }
    let raw = response["entries"]
        .as_array()
        .ok_or(YoutubeError::InvalidResponse)?;
    let total = response["playlist_count"]
        .as_u64()
        .and_then(|count| usize::try_from(count).ok());
    let mut complete = !suspicious && total.is_none_or(|count| count == raw.len());
    let entries = raw
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let ordinal = index + 1;
            if item["playlist_index"]
                .as_u64()
                .is_some_and(|position| position != ordinal as u64)
            {
                complete = false;
            }
            let video_id = item["id"]
                .as_str()
                .filter(|video| valid_id(video, 11, 11))
                .map(str::to_owned);
            let title = text(item, "title", 512);
            let placeholder = title.as_deref().is_some_and(|title| {
                matches!(
                    title.to_ascii_lowercase().as_str(),
                    "[private video]" | "[deleted video]" | "[unavailable video]"
                )
            });
            let unavailable = video_id.is_none()
                || placeholder
                || matches!(
                    item["availability"].as_str(),
                    Some("private" | "premium_only" | "subscriber_only" | "needs_auth")
                );
            let occurrence_id = item["setVideoId"]
                .as_str()
                .or_else(|| item["playlist_item_id"].as_str())
                .filter(|entry_id| valid_id(entry_id, 1, 200))
                .map(str::to_owned);
            PlaylistEntry {
                ordinal,
                video_id,
                occurrence_id,
                title,
                channel: text(item, "channel", 512).or_else(|| text(item, "uploader", 512)),
                duration_secs: item["duration"]
                    .as_f64()
                    .filter(|duration| (1.0..=86_400.0).contains(duration))
                    .map(|duration| duration.round() as u32),
                unavailable,
            }
        })
        .collect();
    let thumbnail = response["thumbnails"]
        .as_array()
        .and_then(|images| {
            images
                .iter()
                .rev()
                .find_map(|image| image_url(&image["url"]))
        })
        .or_else(|| image_url(&response["thumbnail"]));
    Ok(Playlist {
        id: id.into(),
        title: text(response, "title", 512).unwrap_or_else(|| id.into()),
        thumbnail,
        entries,
        total,
        complete,
        hidden_unavailable: 0,
    })
}

fn image_url(value: &Value) -> Option<String> {
    let raw = value.as_str().filter(|url| url.len() <= 4096)?;
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(
            url.host_str(),
            Some(
                "i.ytimg.com"
                    | "i9.ytimg.com"
                    | "yt3.ggpht.com"
                    | "lh3.googleusercontent.com"
                    | "lh4.googleusercontent.com"
                    | "lh5.googleusercontent.com"
                    | "lh6.googleusercontent.com"
            )
        )
    {
        return None;
    }
    Some(raw.into())
}

fn parse_track(response: &Value) -> Result<Track, YoutubeError> {
    let id = response["id"]
        .as_str()
        .filter(|id| valid_id(id, 11, 11))
        .ok_or(YoutubeError::InvalidResponse)?;
    let video_title = text(response, "title", 512);
    let uploader = text(response, "uploader", 512).or_else(|| text(response, "channel", 512));
    let structured_artist = joined(response, "artist", "artists");
    let structured_title = text(response, "track", 512);
    let split_label = video_title
        .as_deref()
        .and_then(|title| title.split_once(" - "))
        .filter(|(artist, title)| !artist.trim().is_empty() && !title.trim().is_empty());
    let title = structured_title
        .or_else(|| {
            structured_artist
                .is_none()
                .then_some(split_label)
                .flatten()
                .map(|(_, title)| title.trim().to_owned())
        })
        .or_else(|| video_title.clone())
        .ok_or(YoutubeError::InvalidResponse)?;
    let album = text(response, "album", 512);
    let artist = structured_artist
        .or_else(|| split_label.map(|(artist, _)| artist.trim().to_owned()))
        .or_else(|| {
            uploader
                .as_deref()
                .map(|name| name.strip_suffix(" - Topic").unwrap_or(name).into())
        });
    let album_audio = album.is_some()
        && (uploader
            .as_deref()
            .is_some_and(|name| name.ends_with(" - Topic"))
            || response["description"].as_str().is_some_and(|description| {
                description.lines().any(|line| {
                    line.trim()
                        .eq_ignore_ascii_case("Auto-generated by YouTube.")
                })
            }));
    let variant_hint = video_title
        .filter(|title| is_variant(title))
        .or_else(|| is_variant(&title).then(|| title.clone()));
    Ok(Track {
        id: id.into(),
        title,
        artist,
        album,
        album_artist: joined(response, "album_artist", "album_artists"),
        genre: joined(response, "genre", "genres"),
        duration_secs: response["duration"].as_f64().and_then(|duration| {
            (0.0..=f64::from(u32::MAX))
                .contains(&duration)
                .then(|| duration.round() as u32)
        }),
        year: response["release_year"]
            .as_u64()
            .and_then(|year| u16::try_from(year).ok())
            .or_else(|| {
                response["release_date"]
                    .as_str()
                    .and_then(|date| date.get(..4))
                    .and_then(|year| year.parse().ok())
            })
            .filter(|year| (1000..=9999).contains(year)),
        track_number: number(response, "track_number"),
        disc_number: number(response, "disc_number"),
        lyrics: lyrics(response, "synced_lyrics").or_else(|| lyrics(response, "lyrics")),
        variant_hint,
        album_audio,
    })
}

fn is_variant(title: &str) -> bool {
    let title = title.to_lowercase();
    [
        "radio edit",
        "extended mix",
        "sped up",
        "slowed down",
        "live at",
        "live from",
    ]
    .iter()
    .any(|phrase| title.contains(phrase))
        || title.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "remix"
                    | "bootleg"
                    | "mashup"
                    | "live"
                    | "edit"
                    | "remaster"
                    | "instrumental"
                    | "acoustic"
                    | "slowed"
                    | "nightcore"
            )
        })
}

fn text(value: &Value, key: &str, limit: usize) -> Option<String> {
    let string = value[key].as_str()?.trim();
    if string.is_empty() {
        return None;
    }
    Some(
        string
            .chars()
            .take(limit)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect(),
    )
}

fn lyrics(value: &Value, key: &str) -> Option<String> {
    let string = value[key].as_str()?.trim();
    if string.is_empty() || string.len() > 16_384 {
        return None;
    }
    Some(
        string
            .chars()
            .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect(),
    )
}

fn joined(value: &Value, single: &str, multiple: &str) -> Option<String> {
    text(value, single, 512).or_else(|| {
        let names = value[multiple]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("; ");
        let names: String = names
            .chars()
            .filter(|c| !c.is_control())
            .take(512)
            .collect();
        (!names.trim().is_empty()).then_some(names)
    })
}

fn number(value: &Value, key: &str) -> Option<u32> {
    value[key].as_u64().and_then(|num| u32::try_from(num).ok())
}

fn write_tag_args(command: &mut Command, output: &Path, metadata: &Track) {
    let target = match audio_extension(output) {
        Some("opus" | "ogg") => "-metadata:s:a:0",
        _ => "-metadata",
    };
    let numeric = [
        ("date", metadata.year.map(|year| year.to_string())),
        (
            "track",
            metadata.track_number.map(|number| number.to_string()),
        ),
        (
            "disc",
            metadata.disc_number.map(|number| number.to_string()),
        ),
    ];
    let strings = [
        ("title", Some(metadata.title.as_str())),
        ("artist", metadata.artist.as_deref()),
        ("album", metadata.album.as_deref()),
        ("album_artist", metadata.album_artist.as_deref()),
        ("genre", metadata.genre.as_deref()),
        ("lyrics", metadata.lyrics.as_deref()),
    ];
    for (field, value) in strings
        .into_iter()
        .chain(numeric.iter().map(|(key, value)| (*key, value.as_deref())))
    {
        if let Some(value) = value.filter(|value| !value.contains('\0')) {
            command.arg(target).arg(format!("{field}={value}"));
        }
    }
}

fn audio_extension(path: &Path) -> Option<&str> {
    path.extension()
        .and_then(OsStr::to_str)
        .filter(|ext| matches!(*ext, "opus" | "m4a" | "mp3" | "flac" | "ogg" | "wav"))
}

pub(crate) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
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

/// Width and height from a JPEG frame header or a PNG IHDR chunk.
fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| {
        Some(u32::from(u16::from_be_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    match image_mime(bytes)? {
        "image/png" => Some((be32(16)?, be32(20)?)),
        "image/jpeg" => {
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    return Some((be16(at + 7)?, be16(at + 5)?));
                }
                at += 2 + be16(at + 2)? as usize;
            }
        }
        _ => None,
    }
}

/// A FLAC picture block for the front cover, as Ogg comments carry it.
fn picture_block(image: &[u8]) -> Result<Vec<u8>, YoutubeError> {
    let mime = image_mime(image).ok_or(YoutubeError::InvalidInput)?;
    let (width, height) = image_size(image).unwrap_or((0, 0));
    let length = u32::try_from(image.len()).map_err(|_| YoutubeError::InvalidInput)?;
    let mut block = Vec::with_capacity(image.len() + 64);
    for value in [3, mime.len() as u32] {
        block.extend_from_slice(&value.to_be_bytes());
    }
    block.extend_from_slice(mime.as_bytes());
    for value in [0, width, height, 24, 0, length] {
        block.extend_from_slice(&value.to_be_bytes());
    }
    block.extend_from_slice(image);
    Ok(block)
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (index, byte)| {
            value | u32::from(*byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            text.push(if index <= chunk.len() {
                ALPHABET[(value >> (18 - 6 * index) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    text
}

fn escape_ffmetadata(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 8);
    for character in value.chars() {
        if matches!(character, '=' | ';' | '#' | '\\' | '\n') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Ten minutes, and a quarter of the track's length on top for hour-long mixes.
fn download_timeout(duration_secs: Option<u32>) -> Duration {
    MEDIA_TIMEOUT + Duration::from_secs(u64::from(duration_secs.unwrap_or(0)) / 4)
}

fn download_path(directory: &Path, stdout: &[u8]) -> Result<PathBuf, YoutubeError> {
    let value = json(stdout)?;
    let reported = Path::new(value.as_str().ok_or(YoutubeError::InvalidResponse)?);
    let extension = audio_extension(reported).ok_or(YoutubeError::InvalidResponse)?;
    let expected = directory.join(format!("download.{extension}"));
    if reported != expected {
        return Err(YoutubeError::InvalidResponse);
    }
    regular_file(reported)?;
    Ok(expected)
}

pub(crate) fn json(output: &[u8]) -> Result<Value, YoutubeError> {
    serde_json::from_slice(output).map_err(|_| YoutubeError::InvalidResponse)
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

struct CookieCopy {
    file: NamedTempFile,
    original: Vec<u8>,
}

fn read_private_cookie(path: &Path) -> Result<Vec<u8>, YoutubeError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| YoutubeError::CookieFile)?;
    let stat = file.metadata().map_err(|_| YoutubeError::CookieFile)?;
    if !stat.is_file() || stat.mode() & 0o077 != 0 || stat.len() > COOKIE_LIMIT {
        return Err(YoutubeError::CookieFile);
    }
    let mut content = Vec::new();
    file.take(COOKIE_LIMIT + 1)
        .read_to_end(&mut content)
        .map_err(|_| YoutubeError::CookieFile)?;
    if content.is_empty() || content.len() as u64 > COOKIE_LIMIT {
        return Err(YoutubeError::CookieFile);
    }
    Ok(content)
}

fn copy_cookie(path: &Path, scratch: &Path) -> Result<CookieCopy, YoutubeError> {
    let original = read_private_cookie(path)?;
    let mut file = NamedTempFile::new_in(scratch).map_err(|_| YoutubeError::Temporary)?;
    file.write_all(&original)
        .and_then(|_| file.flush())
        .map_err(|_| YoutubeError::Temporary)?;
    Ok(CookieCopy { file, original })
}

/// Names of the cookies in a Netscape cookie file, by domain. Values are never retained.
fn cookie_names(content: &[u8]) -> Option<BTreeSet<(String, String)>> {
    let text = std::str::from_utf8(content).ok()?;
    if !text.starts_with("# Netscape HTTP Cookie File") && !text.starts_with("# HTTP Cookie File") {
        return None;
    }
    Some(
        text.lines()
            .filter_map(|line| {
                let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
                if line.starts_with('#') {
                    return None;
                }
                let fields: Vec<_> = line.split('\t').collect();
                (fields.len() == 7).then(|| (fields[0].to_owned(), fields[5].to_owned()))
            })
            .collect(),
    )
}

/// yt-dlp saves the cookies YouTube rotated during a run into its private copy. Keep them by
/// replacing the configured file, but only after a successful run without a stale-cookie warning,
/// when the file is unchanged since it was copied, and when no previously stored cookie is lost.
/// Where the time YouTube last turned the signed-in cookies down is kept. yt-dlp then warns
/// and goes on without signing in, so nothing fails until YouTube asks for a sign-in.
pub fn rejection_marker(cookie_file: &Path) -> PathBuf {
    cookie_file.with_extension("rejected")
}

fn cookies_rejected(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr)
        .to_ascii_lowercase()
        .contains("cookies are no longer valid")
}

/// Records a rejection, or clears it once a call with the cookies succeeds without one.
fn note_sign_in(cookie_file: &Path, stderr: &[u8], succeeded: bool) {
    let marker = rejection_marker(cookie_file);
    if cookies_rejected(stderr) {
        if !marker.exists() {
            let _ = fs::write(&marker, chrono::Utc::now().to_rfc3339());
        }
    } else if succeeded && marker.exists() {
        let _ = fs::remove_file(&marker);
    }
}

fn persist_rotated_cookies(
    original: &Path,
    copy: &CookieCopy,
    stderr: &[u8],
) -> Result<bool, YoutubeError> {
    if cookies_rejected(stderr) {
        return Ok(false);
    }
    let updated = read_private_cookie(copy.file.path())?;
    if updated == copy.original {
        return Ok(false);
    }
    let (Some(before), Some(after)) = (cookie_names(&copy.original), cookie_names(&updated)) else {
        return Ok(false);
    };
    if before.is_empty() || !before.is_subset(&after) {
        return Ok(false);
    }
    if read_private_cookie(original)? != copy.original {
        return Ok(false);
    }
    let directory = original.parent().ok_or(YoutubeError::CookieFile)?;
    // The temporary name matches the repository's ignored cookie-file pattern.
    let mut replacement = tempfile::Builder::new()
        .prefix(".music-sync-cookies-")
        .suffix(".txt")
        .permissions(fs::Permissions::from_mode(0o600))
        .tempfile_in(directory)
        .map_err(|_| YoutubeError::CookieFile)?;
    replacement
        .write_all(&updated)
        .and_then(|_| replacement.as_file().sync_all())
        .map_err(|_| YoutubeError::CookieFile)?;
    replacement
        .persist(original)
        .map_err(|_| YoutubeError::CookieFile)?;
    sync_directory(directory)?;
    Ok(true)
}

fn partial_warning(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    [
        "incomplete data",
        "failed to download api page",
        "unable to download api page",
        "unable to download webpage",
        "not all videos",
        "unable to extract playlist",
    ]
    .iter()
    .any(|warning| stderr.contains(warning))
}

/// YouTube omits unavailable entries from some playlists and reports only their count
/// ("YouTube said: INFO - 4 unavailable videos are hidden"). The listed entries remain a
/// consistent snapshot; the hidden ones are reported separately so they are never read as removals.
fn hidden_unavailable(stderr: &[u8]) -> usize {
    String::from_utf8_lossy(stderr)
        .to_ascii_lowercase()
        .lines()
        .filter_map(|line| {
            let (count, _) = line
                .split_once(" unavailable videos are hidden")
                .or_else(|| line.split_once(" unavailable video is hidden"))?;
            count
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<usize>()
                .ok()
        })
        .sum()
}

fn provider_error(stderr: &[u8]) -> YoutubeError {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    // yt-dlp can emit a stale-cookie warning before a separate fatal error.
    let errors = stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("error:"))
        .collect::<Vec<_>>();
    let mentions = |patterns: &[&str]| {
        patterns.iter().any(|phrase| {
            if errors.is_empty() {
                stderr.contains(phrase)
            } else {
                errors.iter().any(|line| line.contains(phrase))
            }
        })
    };
    if mentions(&[
        "http error 429",
        "too many requests",
        "rate-limit",
        "rate limit",
        "this content isn't available, try again later",
    ]) {
        YoutubeError::Throttled
    } else if mentions(&["not a bot", "automated queries", "unusual traffic"]) {
        YoutubeError::Verification
    } else if mentions(&[
        "private video",
        "video unavailable",
        "video has been removed",
        "not available in your country",
        "live event will begin",
        "members-only",
        "has been terminated",
        "http error 404",
        "no longer available",
        "sign in to confirm your age",
        "age-restricted",
    ]) {
        YoutubeError::Unavailable
    } else if mentions(&["does not look like a netscape"]) {
        YoutubeError::CookieFile
    } else if mentions(&[
        "sign in to confirm",
        "sign in to view",
        "sign in if",
        "cookies are no longer valid",
        "http error 401",
        "login required",
        "playlist is private",
        "private playlist",
    ]) {
        YoutubeError::Authentication
    } else if mentions(&["timed out", "timeout"]) {
        YoutubeError::Timeout
    } else if mentions(&[
        "ffmpeg not found",
        "ffprobe not found",
        "no supported javascript runtime",
    ]) {
        YoutubeError::ToolUnavailable
    } else {
        YoutubeError::Temporary
    }
}

pub(crate) fn media_command(program: &Path, scratch: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", scratch)
        .env("XDG_CACHE_HOME", scratch)
        .env("TMPDIR", scratch)
        .env("YTDLP_NO_PLUGINS", "1")
        .current_dir(scratch)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(value) = std::env::var_os("PATH") {
        let paths = std::env::split_paths(&value).filter(|path| path.is_absolute());
        if let Ok(path) = std::env::join_paths(paths) {
            command.env("PATH", path);
        }
    }
    for name in ["SSL_CERT_FILE", "SSL_CERT_DIR", "NIX_SSL_CERT_FILE"] {
        if let Some(value) = std::env::var_os(name).filter(|value| Path::new(value).is_absolute()) {
            command.env(name, value);
        }
    }
    command
}

pub(crate) fn resolve_tool(program: PathBuf) -> PathBuf {
    if program.is_absolute() {
        return program;
    }
    if program.components().count() > 1 {
        return std::path::absolute(&program).unwrap_or(program);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for path in std::env::split_paths(&paths).filter(|path| path.is_absolute()) {
            let candidate = path.join(&program);
            if candidate
                .metadata()
                .is_ok_and(|data| data.is_file() && data.mode() & 0o111 != 0)
            {
                return candidate;
            }
        }
    }
    program
}

pub(crate) struct ProcessOutput {
    pub(crate) stdout: Vec<u8>,
    stderr: Vec<u8>,
}

pub(crate) fn supervise(
    command: Command,
    timeout: Duration,
) -> Result<ProcessOutput, YoutubeError> {
    let (status, output) = run(command, timeout)?;
    if !status.success() {
        return Err(provider_error(&output.stderr));
    }
    Ok(output)
}

/// Runs a tool to completion and returns its exit status with the output, bounded in time.
fn run(
    mut command: Command,
    timeout: Duration,
) -> Result<(ExitStatus, ProcessOutput), YoutubeError> {
    // A tool written moments ago can still be open in a process another thread is forking.
    let mut attempts = 0;
    let mut child = loop {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(10));
            }
            other => break other.map_err(|_| YoutubeError::ToolUnavailable)?,
        }
    };
    let result = collect_output(&mut child, timeout);
    if result.is_err() {
        // Every tool has its own process group. Kill its FFmpeg/Deno descendants too.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
    }
    result
}

fn collect_output(
    child: &mut Child,
    timeout: Duration,
) -> Result<(ExitStatus, ProcessOutput), YoutubeError> {
    let mut stdout = child.stdout.take().ok_or(YoutubeError::Temporary)?;
    let mut stderr = child.stderr.take().ok_or(YoutubeError::Temporary)?;
    nonblocking(&stdout)?;
    nonblocking(&stderr)?;
    let deadline = Instant::now() + timeout;
    let mut output = ProcessOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let mut status = None;
    loop {
        if Instant::now() >= deadline {
            return Err(YoutubeError::Timeout);
        }
        let out_drained = drain(&mut stdout, &mut output.stdout, STDOUT_LIMIT, true)?;
        let err_drained = drain(&mut stderr, &mut output.stderr, STDERR_LIMIT, false)?;
        if status.is_none() {
            status = child.try_wait().map_err(|_| YoutubeError::Temporary)?;
        }
        if let Some(status) = status.filter(|_| out_drained && err_drained) {
            return Ok((status, output));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn nonblocking(pipe: &impl AsRawFd) -> Result<(), YoutubeError> {
    let fd = pipe.as_raw_fd();
    // Both operations use an owned, open child pipe.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(YoutubeError::Temporary);
    }
    Ok(())
}

fn drain(
    pipe: &mut impl Read,
    output: &mut Vec<u8>,
    limit: usize,
    reject_overflow: bool,
) -> Result<bool, YoutubeError> {
    let mut buffer = [0; 8192];
    for _ in 0..64 {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(read) => {
                let available = limit - output.len();
                if read > available && reject_overflow {
                    return Err(YoutubeError::InvalidResponse);
                }
                output.extend_from_slice(&buffer[..read.min(available)]);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(YoutubeError::Temporary),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flat_playlist_preserves_duplicates_and_unavailable_slots() {
        let fixture = json!({
            "id": "PLsynthetic",
            "title": "Synthetic playlist",
            "playlist_count": 4,
            "entries": [
                {"id": "example0001", "setVideoId": "occurrence-one", "title": "Sinner",
                 "channel": "Example Band - Topic", "duration": 162.0},
                null,
                {"id": "example0001", "setVideoId": "occurrence-two"},
                {"id": "example0002", "title": "[Private video]"}
            ],
            "thumbnails": [
                {"url": "https://i.ytimg.com/synthetic.jpg"},
                {"url": "https://i.ytimg.com.example.invalid/fake.jpg"}
            ]
        });
        let playlist = parse_playlist("PLsynthetic", &fixture, false).unwrap();
        assert!(playlist.complete);
        assert_eq!(playlist.entries.len(), 4);
        assert!(playlist.entries[1].unavailable);
        assert_eq!(playlist.entries[2].ordinal, 3);
        assert_eq!(playlist.entries[0].video_id, playlist.entries[2].video_id);
        assert_ne!(
            playlist.entries[0].occurrence_id,
            playlist.entries[2].occurrence_id
        );
        assert!(playlist.entries[3].unavailable);
        // A playlist still names the channel and length of a track that left YouTube.
        assert_eq!(
            playlist.entries[0].channel.as_deref(),
            Some("Example Band - Topic")
        );
        assert_eq!(playlist.entries[0].duration_secs, Some(162));
        assert_eq!(playlist.entries[3].channel, None);
        assert_eq!(
            playlist.thumbnail.as_deref(),
            Some("https://i.ytimg.com/synthetic.jpg")
        );
    }

    #[test]
    fn cookie_warning_does_not_override_the_fatal_track_error() {
        assert_eq!(provider_error(b"WARNING: Your YouTube cookies are no longer valid.\nERROR: [youtube] synthetic: Video unavailable"), YoutubeError::Unavailable);
        assert_eq!(provider_error(b"WARNING: Your YouTube cookies are no longer valid.\nERROR: [youtube] synthetic: Sign in to confirm your age"), YoutubeError::Unavailable);
        assert_eq!(
            provider_error(b"ERROR: [youtube] Sign in to confirm you're not a bot."),
            YoutubeError::Verification
        );
        assert_eq!(
            provider_error(b"ERROR: This does not look like a Netscape format cookies file"),
            YoutubeError::CookieFile
        );
        assert_eq!(
            provider_error(b"ERROR: Login required for this private playlist"),
            YoutubeError::Authentication
        );
    }

    #[test]
    fn hidden_unavailable_entries_are_counted_without_marking_the_snapshot_partial() {
        let stderr = b"WARNING: [youtube:tab] YouTube Music is not directly supported.\nWARNING: [youtube:tab] YouTube said: INFO - 4 unavailable videos are hidden\n";
        assert!(!partial_warning(stderr));
        assert_eq!(hidden_unavailable(stderr), 4);
        assert_eq!(
            hidden_unavailable(b"WARNING: YouTube said: INFO - 1 unavailable video is hidden"),
            1
        );
        assert_eq!(
            hidden_unavailable(b"WARNING: unable to download API page"),
            0
        );
        assert!(partial_warning(b"WARNING: unable to download API page"));
    }

    #[test]
    fn partial_response_remains_distinct_from_an_empty_playlist() {
        let fixture = json!({"id":"PLsynthetic", "playlist_count": 2, "entries":[]});
        assert!(
            !parse_playlist("PLsynthetic", &fixture, false)
                .unwrap()
                .complete
        );
        let empty = json!({"id":"PLsynthetic", "playlist_count": 0, "entries":[]});
        assert!(
            parse_playlist("PLsynthetic", &empty, false)
                .unwrap()
                .complete
        );
        assert!(
            !parse_playlist("PLsynthetic", &empty, true)
                .unwrap()
                .complete
        );
        assert_eq!(
            parse_playlist("PLanother", &fixture, false),
            Err(YoutubeError::InvalidResponse)
        );
    }

    #[test]
    fn metadata_keeps_the_specific_version_and_explicit_lyrics() {
        let track = parse_track(&json!({
            "id": "example0001",
            "title": "A Tune (The Ocean Remix)",
            "track": "A Tune",
            "album": "Record",
            "artists": ["One", "Two"],
            "uploader": "One - Topic",
            "duration": 215.2,
            "release_year": 2024,
            "lyrics": "A line\nAnother line"
        }))
        .unwrap();
        assert_eq!(
            track.variant_hint.as_deref(),
            Some("A Tune (The Ocean Remix)")
        );
        assert_eq!(track.artist.as_deref(), Some("One; Two"));
        assert_eq!(track.lyrics.as_deref(), Some("A line\nAnother line"));
        assert_eq!(track.year, Some(2024));
        assert!(track.album_audio);
    }

    #[test]
    fn downloader_errors_drop_raw_provider_output() {
        let scratch = TempDir::new().unwrap();
        let mut command = media_command(Path::new("sh"), scratch.path());
        command.args([
            "-c",
            "printf '%s' 'HTTP Error 429: synthetic=private-value' >&2; exit 1",
        ]);
        assert!(matches!(
            supervise(command, Duration::from_secs(2)),
            Err(error) if error == YoutubeError::Throttled
                && !format!("{error} {error:?}").contains("private-value")
        ));
        assert_eq!(
            provider_error(b"sign in to confirm"),
            YoutubeError::Authentication
        );
        assert_eq!(
            provider_error(b"video unavailable"),
            YoutubeError::Unavailable
        );
        assert_eq!(
            provider_error(b"connection timed out"),
            YoutubeError::Timeout
        );
    }

    #[test]
    fn process_group_timeout_is_bounded_even_with_inherited_output() {
        let scratch = TempDir::new().unwrap();
        let mut command = media_command(Path::new("sh"), scratch.path());
        command.args(["-c", "sleep 15 & exit 0"]);
        let started = Instant::now();
        assert!(matches!(
            supervise(command, Duration::from_millis(80)),
            Err(YoutubeError::Timeout)
        ));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn netscape_cookie_copy_is_private_and_never_used_as_a_link() {
        let scratch = TempDir::new().unwrap();
        let mut original = NamedTempFile::new_in(scratch.path()).unwrap();
        let sample = b"# Netscape HTTP Cookie File\n# synthetic test\n";
        original.write_all(sample).unwrap();
        let copy = copy_cookie(original.path(), scratch.path()).unwrap();
        assert_ne!(original.path(), copy.file.path());
        assert_eq!(
            copy.file.as_file().metadata().unwrap().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read(copy.file.path()).unwrap(), sample);
        let link = scratch.path().join("link");
        std::os::unix::fs::symlink(original.path(), &link).unwrap();
        assert!(matches!(
            copy_cookie(&link, scratch.path()),
            Err(YoutubeError::CookieFile)
        ));
    }

    #[test]
    #[ignore = "requires FFmpeg and ffprobe from the development shell"]
    fn retag_changes_opus_and_m4a_metadata_without_dropping_existing_artist() {
        let scratch = TempDir::new().unwrap();
        let youtube = Youtube::new("yt-dlp".into(), "ffmpeg".into(), "fpcalc".into(), None);
        let metadata = parse_track(&json!({
            "id": "example0001",
            "title": "Corrected track",
            "lyrics": "Synthetic verse"
        }))
        .unwrap();
        for (extension, codec) in [("opus", "opus"), ("m4a", "aac")] {
            let path = scratch.path().join(format!("sample.{extension}"));
            let mut generate = media_command(Path::new("ffmpeg"), scratch.path());
            generate
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=1",
                    "-metadata",
                    "title=Old track",
                    "-metadata",
                    "artist=Untouched artist",
                ])
                .arg(&path);
            supervise(generate, Duration::from_secs(10)).unwrap();
            youtube.retag(&path, &metadata).unwrap();
            let mut verify = media_command(Path::new("ffprobe"), scratch.path());
            verify
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_name:stream_tags=title,artist,lyrics:format_tags=title,artist,lyrics",
                    "-of",
                    "default=noprint_wrappers=1",
                ])
                .arg(&path);
            let check = supervise(verify, Duration::from_secs(10)).unwrap();
            let report = String::from_utf8(check.stdout)
                .unwrap()
                .to_ascii_lowercase();
            assert!(report.contains(&format!("codec_name={codec}")));
            assert!(report.contains("title=corrected track"));
            assert!(report.contains("artist=untouched artist"));
            assert!(report.contains("lyrics=synthetic verse"));
        }
    }

    #[test]
    fn picture_comments_use_standard_base64_and_ffmetadata_escapes() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
        assert_eq!(escape_ffmetadata("a=b;c#d\\e"), "a\\=b\\;c\\#d\\\\e");
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 2, 0, 0, 0, 1, 0]);
        assert_eq!(image_size(&png), Some((512, 256)));
    }

    #[test]
    #[ignore = "requires FFmpeg from the development shell"]
    fn covers_are_squared_embedded_and_survive_a_retag() {
        let scratch = TempDir::new().unwrap();
        let youtube = Youtube::new("yt-dlp".into(), "ffmpeg".into(), "fpcalc".into(), None);
        let generate = |args: &[&str], output: &Path| {
            let mut command = media_command(Path::new("ffmpeg"), scratch.path());
            command
                .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
                .args(args)
                .arg(output);
            supervise(command, Duration::from_secs(10)).unwrap();
        };
        let still = scratch.path().join("still.png");
        generate(&["color=red:s=1280x720", "-frames:v", "1"], &still);
        let cover = youtube.square_cover(&fs::read(&still).unwrap()).unwrap();
        assert_eq!(image_size(&cover), Some((720, 720)));
        let metadata = parse_track(&json!({"id": "example0001", "title": "Corrected"})).unwrap();
        for extension in ["opus", "m4a", "mp3", "flac"] {
            let path = scratch.path().join(format!("sample.{extension}"));
            generate(
                &["sine=frequency=440:duration=1", "-metadata", "artist=Kept"],
                &path,
            );
            assert_eq!(youtube.cover(&path).unwrap(), None, "{extension}");
            let preview = scratch.path().join("preview.jpg");
            assert!(!youtube.cover_preview(&path, &preview, 160).unwrap());
            youtube.embed_cover(&path, &cover, scratch.path()).unwrap();
            assert!(youtube.cover_preview(&path, &preview, 160).unwrap());
            assert_eq!(image_size(&fs::read(&preview).unwrap()), Some((160, 160)));
            assert_eq!(
                youtube.cover(&path).unwrap().as_deref(),
                Some(&cover[..]),
                "{extension}"
            );
            youtube.retag(&path, &metadata).unwrap();
            assert_eq!(
                youtube.cover(&path).unwrap().as_deref(),
                Some(&cover[..]),
                "{extension}"
            );
            // An import starts from scratch but brings the folder's cover along.
            let imported = scratch.path().join(format!("imported.{extension}"));
            let kept = youtube.cover(&path).unwrap();
            youtube
                .remux(&path, &imported, Some(&metadata), true, kept.as_deref())
                .unwrap();
            assert_eq!(
                youtube.cover(&imported).unwrap().as_deref(),
                Some(&cover[..]),
                "{extension}"
            );
            let mut probe = media_command(Path::new("ffprobe"), scratch.path());
            probe
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "format_tags:stream_tags",
                    "-of",
                    "flat",
                ])
                .arg(&path);
            let tags = String::from_utf8(supervise(probe, Duration::from_secs(10)).unwrap().stdout)
                .unwrap()
                .to_ascii_lowercase();
            assert!(
                tags.contains("\"kept\"") && tags.contains("\"corrected\""),
                "{extension}: {tags}"
            );
        }
    }

    #[test]
    fn malformed_identifiers_do_not_start_the_downloader() {
        let youtube = Youtube::new("missing-tool".into(), "".into(), "".into(), None);
        assert_eq!(
            youtube.inspect("--cookies=x"),
            Err(YoutubeError::InvalidInput)
        );
        assert_eq!(
            youtube.playlist("https://private.invalid/"),
            Err(YoutubeError::InvalidInput)
        );
        assert_eq!(youtube.search("x\ny"), Err(YoutubeError::InvalidInput));
    }

    const SYNTHETIC_JAR: &str = "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n#HttpOnly_.example.invalid\tTRUE\t/\tTRUE\t0\tROTATED\tsynthetic-old\n";
    const ROTATED_JAR: &str = "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n#HttpOnly_.example.invalid\tTRUE\t/\tTRUE\t0\tROTATED\tsynthetic-new\n";

    fn private_jar(directory: &Path, content: &str) -> PathBuf {
        let path = directory.join("jar.txt");
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn rotated_copy(original: &Path, scratch: &Path, content: &str) -> CookieCopy {
        let copy = copy_cookie(original, scratch).unwrap();
        fs::write(copy.file.path(), content).unwrap();
        copy
    }

    #[test]
    fn rotated_cookies_replace_the_private_file_only_when_safe() {
        let home = TempDir::new().unwrap();
        let scratch = TempDir::new().unwrap();
        let jar = private_jar(home.path(), SYNTHETIC_JAR);

        let copy = rotated_copy(&jar, scratch.path(), ROTATED_JAR);
        let stale = b"WARNING: [youtube] The provided YouTube account cookies are no longer valid.";
        assert_eq!(persist_rotated_cookies(&jar, &copy, stale), Ok(false));
        assert_eq!(fs::read_to_string(&jar).unwrap(), SYNTHETIC_JAR);

        let lost = rotated_copy(
            &jar,
            scratch.path(),
            "# Netscape HTTP Cookie File\n.example.invalid\tTRUE\t/\tTRUE\t0\tSESSION\tsynthetic-old\n",
        );
        assert_eq!(persist_rotated_cookies(&jar, &lost, b""), Ok(false));
        assert_eq!(fs::read_to_string(&jar).unwrap(), SYNTHETIC_JAR);

        let raced = rotated_copy(&jar, scratch.path(), ROTATED_JAR);
        fs::write(&jar, SYNTHETIC_JAR.replace("synthetic-old", "imported")).unwrap();
        assert_eq!(persist_rotated_cookies(&jar, &raced, b""), Ok(false));
        fs::write(&jar, SYNTHETIC_JAR).unwrap();

        assert_eq!(persist_rotated_cookies(&jar, &copy, b""), Ok(true));
        assert_eq!(fs::read_to_string(&jar).unwrap(), ROTATED_JAR);
        assert_eq!(fs::metadata(&jar).unwrap().mode() & 0o777, 0o600);
        let leftovers = fs::read_dir(home.path()).unwrap().count();
        assert_eq!(leftovers, 1, "the replacement is renamed into place");
    }

    #[test]
    fn a_file_over_the_download_limit_is_reported_as_too_large() {
        let home = TempDir::new().unwrap();
        let fake = home.path().join("fake-yt-dlp");
        fs::write(
            &fake,
            "#!/bin/sh\nfor arg; do\n  case \"$arg\" in\n    --dump-single-json) printf '%s' '{\"id\":\"example0001\",\"title\":\"Rain\",\"duration\":36000}'; exit 0 ;;\n  esac\ndone\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
        let youtube = Youtube::new(fake, "ffmpeg".into(), "fpcalc".into(), None);
        let track = youtube.inspect("example0001").unwrap();
        assert_eq!(
            download_timeout(track.duration_secs),
            Duration::from_secs(600 + 9000)
        );
        let target = home.path().join("music");
        fs::create_dir(&target).unwrap();
        assert_eq!(
            youtube.download("example0001", &target, &track),
            Err(YoutubeError::TooLarge)
        );
    }

    #[test]
    fn a_rejected_sign_in_is_recorded_until_youtube_accepts_the_cookies_again() {
        let home = TempDir::new().unwrap();
        let jar = private_jar(home.path(), SYNTHETIC_JAR);
        let marker = rejection_marker(&jar);
        let warning =
            b"WARNING: [youtube] The provided YouTube account cookies are no longer valid.";
        note_sign_in(&jar, warning, true);
        let first = fs::read_to_string(&marker).unwrap();
        note_sign_in(&jar, warning, false);
        assert_eq!(fs::read_to_string(&marker).unwrap(), first);
        note_sign_in(&jar, b"", false);
        assert!(marker.exists(), "a failed call proves nothing");
        note_sign_in(&jar, b"", true);
        assert!(!marker.exists());
    }

    #[test]
    fn download_reuses_the_inspected_info_and_the_private_cache() {
        let home = TempDir::new().unwrap();
        let log = home.path().join("calls.log");
        let fake = home.path().join("fake-yt-dlp");
        fs::write(
            &fake,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nfor arg; do\n  case \"$arg\" in\n    --dump-single-json) printf '%s' '{{\"id\":\"example0001\",\"title\":\"Synthetic\"}}'; exit 0 ;;\n    --cookies) cookies=1 ;;\n  esac\ndone\nexit 1\n",
                log = log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
        let cache = home.path().join("cache");
        fs::create_dir(&cache).unwrap();
        let youtube = Youtube::new(fake, "ffmpeg".into(), "fpcalc".into(), None)
            .with_cache_dir(cache.clone());

        let track = youtube.inspect("example0001").unwrap();
        let target = home.path().join("music");
        fs::create_dir(&target).unwrap();
        assert!(youtube.download("example0001", &target, &track).is_err());
        assert!(youtube.download("example0001", &target, &track).is_err());

        let calls = fs::read_to_string(&log).unwrap();
        let calls: Vec<_> = calls.lines().collect();
        assert_eq!(calls.len(), 3);
        assert!(
            calls
                .iter()
                .all(|call| call.contains(&format!("--cache-dir {}", cache.display())))
        );
        assert!(calls[1].contains("--load-info-json") && !calls[1].contains("watch?v="));
        assert!(!calls[2].contains("--load-info-json") && calls[2].contains("watch?v=example0001"));
    }
}
