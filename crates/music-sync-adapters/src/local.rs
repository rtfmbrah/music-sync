use std::{
    fs,
    io::{IsTerminal, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::RwLock,
    time::Duration,
};

use music_sync_app::{
    model::{Artwork, ImportFile, ImportScan, Job, ListedTrack, Recording, ReleaseInfo, Snapshot},
    ports::{Acquirer, Error, Events, LibraryFiles, Result},
};
use music_sync_core::{Metadata, import::container_for, m3u::FOLDER as PLAYLIST_FOLDER, video_id};
use reqwest::{Url, blocking::Client, redirect::Policy};

use crate::youtube::{Track, Youtube, YoutubeError};

const EXTENSIONS: &[&str] = &["opus", "m4a", "mp3", "flac", "ogg", "aac", "wav"];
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

/// External programs used for media work.
pub struct Tools {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub fpcalc: PathBuf,
}

/// A plain playlist file name inside the playlist folder. `.m3u8` files written by earlier
/// versions are accepted too, so they can still be removed.
fn playlist_file(folder: &Path, file: &str) -> Result<PathBuf> {
    if file.is_empty()
        || file.starts_with('.')
        || file.contains(['/', '\\', '\0'])
        || !(file.ends_with(".m3u") || file.ends_with(".m3u8"))
    {
        return Err(Error::Invalid);
    }
    Ok(folder.join(file))
}

/// The managed library and the staging directory on the same filesystem beside it.
#[derive(Clone)]
struct Roots {
    music: PathBuf,
    staging: PathBuf,
}

impl Roots {
    /// Creates both directories. Staging defaults to `.music-sync-staging` beside the library,
    /// outside the tree a media server scans, and must share the library's filesystem.
    fn prepare(music: &Path, staging: Option<&Path>) -> Result<Self> {
        if !music.is_absolute() {
            return Err(Error::Invalid);
        }
        let staging = match staging {
            Some(path) => path.to_owned(),
            None => music
                .parent()
                .ok_or(Error::Invalid)?
                .join(".music-sync-staging"),
        };
        fs::create_dir_all(music).map_err(|_| Error::Storage)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&staging)
            .map_err(|_| Error::Storage)?;
        let music = music.canonicalize().map_err(|_| Error::Storage)?;
        let staging = staging.canonicalize().map_err(|_| Error::Storage)?;
        let device = |path: &Path| fs::metadata(path).map(|data| data.dev());
        if staging.starts_with(&music)
            || music.starts_with(&staging)
            || device(&music).map_err(|_| Error::Storage)?
                != device(&staging).map_err(|_| Error::Storage)?
        {
            return Err(Error::Invalid);
        }
        Ok(Self { music, staging })
    }
}

pub struct Media {
    youtube: Youtube,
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
        music: PathBuf,
        staging_override: Option<PathBuf>,
        covers: PathBuf,
        lyrics: bool,
        deezer: bool,
    ) -> Result<Self> {
        fs::create_dir_all(&covers).map_err(|_| Error::Storage)?;
        let roots = Roots::prepare(&music, staging_override.as_deref())?;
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

    /// Keeps one M3U file per playlist in the library's `_playlists` folder.
    pub fn with_playlist_files(mut self, enabled: bool) -> Self {
        self.playlist_files = enabled;
        self
    }

    fn roots(&self) -> Roots {
        self.roots
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Uses a private, existing directory for yt-dlp's player and signature cache.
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

    fn existing(&self, directory: &Path, id: &str) -> Result<Option<PathBuf>> {
        let files = EXTENSIONS
            .iter()
            .map(|ext| directory.join(format!("{id}.{ext}")))
            .filter(|path| path.exists())
            .collect::<Vec<_>>();
        match files.as_slice() {
            [] => Ok(None),
            [file] if fs::symlink_metadata(file).is_ok_and(|info| info.is_file()) => {
                Ok(Some(file.clone()))
            }
            _ => Err(Error::Storage),
        }
    }

    fn cover_path(&self, id: u64) -> PathBuf {
        self.covers.join(format!("{id}.image"))
    }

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
                Err(Error::NotFound) => continue,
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
}

impl Acquirer for Media {
    fn playlist(&self, id: &str) -> Result<Snapshot> {
        let playlist = self.youtube.playlist(id).map_err(provider)?;
        Ok(Snapshot {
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
        })
    }

    fn inspect(&self, id: &str) -> Result<Recording> {
        let mut recording = recording(self.youtube.inspect(id).map_err(provider)?);
        if recording.metadata.lyrics.is_none()
            && let Some(lookup) = &self.lyrics
        {
            // A failed lookup leaves the track to the lyrics step of a later sync.
            recording.metadata.lyrics = lookup.lookup(&recording.metadata).ok().flatten();
        }
        Ok(recording)
    }

    fn search(&self, query: &str) -> Result<Vec<Recording>> {
        Ok(self
            .youtube
            .search(query)
            .map_err(provider)?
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
            .map_err(provider)?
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
        let path = match self.existing(&directory, id)? {
            Some(path) => path,
            None => {
                let canvas = tempfile::tempdir_in(&roots.staging).map_err(|_| Error::Storage)?;
                let staged = self
                    .youtube
                    .download(id, canvas.path(), &track(id, &recording.metadata))
                    .map_err(provider)?;
                let path = directory.join(staged.file_name().ok_or(Error::Storage)?);
                fs::hard_link(&staged, &path).map_err(|_| Error::Storage)?;
                fs::File::open(&directory)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|_| Error::Storage)?;
                path
            }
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
            .map_err(provider)?;
        self.youtube.fingerprint(&path).map_err(provider)
    }

    fn retag(&self, path: &str, id: &str, metadata: &Metadata) -> Result<()> {
        self.youtube
            .retag_in(
                &self.music_path(path)?,
                &track(id, metadata),
                &self.roots().staging,
            )
            .map_err(provider)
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
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        file.persist(self.cover_path(source_id))
            .map_err(|_| Error::Storage)?;
        Ok(())
    }

    fn cover(&self, source_id: u64) -> Result<Vec<u8>> {
        fs::read(self.cover_path(source_id)).map_err(|_| Error::NotFound)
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
        self.lyrics.is_some()
    }

    fn lyrics(&self, metadata: &Metadata) -> Result<Option<String>> {
        match &self.lyrics {
            Some(lookup) => lookup.lookup(metadata),
            None => Ok(None),
        }
    }

    fn track_file(&self, id: &str) -> Result<PathBuf> {
        if !track_id(id) {
            return Err(Error::Invalid);
        }
        let directory = self.roots().music.join("Tracks").join(&id[..2]);
        self.existing(&directory, id)?.ok_or(Error::NotFound)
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
            .map_err(provider)?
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
        if !upgrade && self.youtube.cover(&file).map_err(provider)?.is_some() {
            return Ok(Artwork::Existing);
        }
        let (image, origin) = match self.find_artwork(recording)? {
            // The thumbnail already in the file is as good as it gets for now.
            Some((_, Artwork::Thumbnail)) | None if upgrade => return Ok(Artwork::Thumbnail),
            Some(found) => found,
            None => return Ok(Artwork::Missing),
        };
        let cover = self.youtube.square_cover(&image).map_err(provider)?;
        self.youtube
            .embed_cover(&file, &cover, &self.roots().staging)
            .map_err(provider)?;
        Ok(origin)
    }
}

/// A library-relative path below `root`; anything that could leave it is rejected.
fn within(root: &Path, path: &str) -> Result<PathBuf> {
    let relative = Path::new(path);
    if path.is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(Error::Invalid);
    }
    Ok(root.join(relative))
}

/// Track IDs are YouTube video IDs or generated `local-` IDs; both are safe file names.
fn track_id(id: &str) -> bool {
    video_id(id)
        || id.strip_prefix("local-").is_some_and(|rest| {
            (1..=64).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

impl LibraryFiles for Media {
    fn root(&self) -> PathBuf {
        self.roots().music
    }

    fn scan(&self, folder: &Path) -> Result<ImportScan> {
        let roots = self.roots();
        crate::scan::scan(&self.ffprobe, folder, &[roots.music, roots.staging])
    }

    fn fingerprint(&self, file: &Path) -> Result<Vec<u32>> {
        self.youtube.fingerprint(file).map_err(provider)
    }

    fn import(&self, file: &ImportFile, id: &str, metadata: &Metadata) -> Result<String> {
        if !track_id(id) {
            return Err(Error::Invalid);
        }
        let container = container_for(&file.codec).ok_or(Error::Invalid)?;
        let roots = self.roots();
        let directory = roots.music.join("Tracks").join(&id[..2]);
        fs::create_dir_all(&directory).map_err(|_| Error::Storage)?;
        let path = match self.existing(&directory, id)? {
            // A file left by an interrupted import is complete: it was renamed into place.
            Some(path) => path,
            None => {
                let canvas = tempfile::tempdir_in(&roots.staging).map_err(|_| Error::Storage)?;
                let staged = canvas.path().join(format!("tagged.{container}"));
                // Keep the folder's own cover; formats a library file cannot hold are left out.
                let cover = self
                    .youtube
                    .cover(&file.path)
                    .ok()
                    .flatten()
                    .filter(|cover| {
                        matches!(
                            crate::youtube::image_mime(cover),
                            Some("image/jpeg" | "image/png")
                        )
                    });
                self.youtube
                    .remux(
                        &file.path,
                        &staged,
                        Some(&track(id, metadata)),
                        true,
                        cover.as_deref(),
                    )
                    .map_err(provider)?;
                let path = directory.join(format!("{id}.{container}"));
                fs::rename(&staged, &path).map_err(|_| Error::Storage)?;
                fs::File::open(&directory)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|_| Error::Storage)?;
                path
            }
        };
        Ok(path
            .strip_prefix(&roots.music)
            .map_err(|_| Error::Storage)?
            .to_str()
            .ok_or(Error::Storage)?
            .to_owned())
    }

    fn prepare_root(&self, root: &Path) -> Result<PathBuf> {
        let current = self.roots().music;
        let prepared = Roots::prepare(root, self.staging_override.as_deref())?;
        if prepared.music != current
            && (prepared.music.starts_with(&current) || current.starts_with(&prepared.music))
        {
            return Err(Error::Invalid);
        }
        Ok(prepared.music)
    }

    fn copy_to(&self, root: &Path, path: &str) -> Result<()> {
        let source = self.music_path(path)?;
        let target = within(root, path)?;
        let staging = Roots::prepare(root, self.staging_override.as_deref())?.staging;
        let original = fs::metadata(&source).map_err(|_| Error::Storage)?;
        if fs::metadata(&target).is_ok_and(|copy| copy.len() == original.len()) {
            return Ok(());
        }
        let parent = target.parent().ok_or(Error::Storage)?;
        fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        let mut copy = tempfile::NamedTempFile::new_in(&staging).map_err(|_| Error::Storage)?;
        std::io::copy(
            &mut fs::File::open(&source).map_err(|_| Error::Storage)?,
            copy.as_file_mut(),
        )
        .map_err(|_| Error::Storage)?;
        copy.as_file()
            .set_permissions(fs::Permissions::from_mode(original.mode() & 0o777))
            .and_then(|_| copy.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        copy.persist(&target).map_err(|_| Error::Storage)?;
        fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| Error::Storage)
    }

    fn switch_root(&self, root: &Path) -> Result<()> {
        let roots = Roots::prepare(root, self.staging_override.as_deref())?;
        *self
            .roots
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = roots;
        Ok(())
    }

    fn writes_playlists(&self) -> bool {
        self.playlist_files
    }

    fn write_playlist(&self, file: &str, content: &str) -> Result<()> {
        let roots = self.roots();
        let folder = roots.music.join(PLAYLIST_FOLDER);
        let target = playlist_file(&folder, file)?;
        fs::create_dir_all(&folder).map_err(|_| Error::Storage)?;
        let mut staged =
            tempfile::NamedTempFile::new_in(&roots.staging).map_err(|_| Error::Storage)?;
        staged
            .write_all(content.as_bytes())
            .and_then(|_| {
                staged
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(0o644))
            })
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        staged.persist(&target).map_err(|_| Error::Storage)?;
        Ok(())
    }

    fn remove_playlist(&self, file: &str) -> Result<()> {
        let target = playlist_file(&self.roots().music.join(PLAYLIST_FOLDER), file)?;
        match fs::remove_file(target) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Error::Storage),
            _ => Ok(()),
        }
    }

    fn remove_from(&self, root: &Path, path: &str) -> Result<()> {
        let file = within(root, path)?;
        fs::remove_file(&file).map_err(|_| Error::Storage)?;
        // Empty folders the library created are tidied up; anything else stays.
        let mut folder = file.parent();
        while let Some(directory) = folder.filter(|directory| *directory != root) {
            if fs::remove_dir(directory).is_err() {
                break;
            }
            folder = directory.parent();
        }
        Ok(())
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

fn track(id: &str, metadata: &Metadata) -> Track {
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

pub struct TextLog {
    path: PathBuf,
    /// The last line written, so a progress report that changes nothing is not repeated.
    last: std::sync::Mutex<String>,
}

impl TextLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            last: std::sync::Mutex::default(),
        }
    }
}

impl Events for TextLog {
    fn progress(&self, job: &Job) {
        let level = if job.status == "partial" {
            "WARN"
        } else {
            "INFO"
        };
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%:z");
        let body = format!(
            "music-sync [{}] [{}/{}] {}",
            job.id, job.current, job.total, job.message
        );
        if let Ok(mut last) = self.last.lock() {
            if *last == body {
                return;
            }
            last.clone_from(&body);
        }
        let output = std::io::stderr();
        if output.is_terminal() && std::env::var_os("NO_COLOR").is_none() {
            let color = if level == "WARN" { "33" } else { "32" };
            eprintln!("{time} \x1b[{color}m{level:<4}\x1b[0m {body}");
        } else {
            eprintln!("{time} {level:<4} {body}");
        }
        if self
            .write_line(&format!("{time} {level:<4} {body}"))
            .is_err()
        {
            eprintln!("{time} WARN music-sync: unable to write the local log file");
        }
    }
}

impl TextLog {
    fn write_line(&self, line: &str) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        if fs::metadata(&self.path).is_ok_and(|metadata| metadata.len() > 5 * 1024 * 1024) {
            for index in (1..=2).rev() {
                let archived = self.path.with_extension(format!("log.{index}"));
                if archived.exists() {
                    fs::rename(
                        archived,
                        self.path.with_extension(format!("log.{}", index + 1)),
                    )?;
                }
            }
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
        }
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&self.path)?;
        writeln!(log, "{line}")
    }
}

#[cfg(test)]
mod tests {
    use super::playlist_file;
    use std::path::Path;

    #[test]
    fn playlist_files_stay_plain_names_inside_the_playlist_folder() {
        let folder = Path::new("/library/_playlists");
        for name in ["Daily.m3u", "DJ-Mix.m3u", "night drive.m3u8"] {
            assert_eq!(playlist_file(folder, name).unwrap(), folder.join(name));
        }
        for name in [
            "",
            ".hidden.m3u",
            "../Daily.m3u",
            "a/b.m3u",
            "a\\b.m3u",
            "notes.txt",
        ] {
            assert!(playlist_file(folder, name).is_err(), "{name}");
        }
    }
}
