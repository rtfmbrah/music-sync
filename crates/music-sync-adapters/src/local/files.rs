//! The music folder: scanning, importing, moving the library and writing playlist files.

use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

use music_sync_app::{
    model::{ImportFile, ImportScan},
    ports::{Error, LibraryFiles, Result},
};
use music_sync_core::{Metadata, import::container_for, m3u::FOLDER as PLAYLIST_FOLDER, video_id};

use super::Media;
use super::acquire::track;

const EXTENSIONS: &[&str] = &["opus", "m4a", "mp3", "flac", "ogg", "aac", "wav"];

/// The folder in the library where the owner drops music for a sync to take in.
pub const INCOMING_FOLDER: &str = "Incoming";

/// A plain playlist file name inside the playlist folder. `.m3u8` files written by earlier
/// versions are accepted too, so they can still be removed.
pub(super) fn playlist_file(folder: &Path, file: &str) -> Result<PathBuf> {
    if file.is_empty()
        || file.starts_with('.')
        || file.contains(['/', '\\', '\0'])
        || !Path::new(file)
            .extension()
            .is_some_and(|extension| extension == "m3u" || extension == "m3u8")
    {
        return Err(Error::Invalid);
    }
    Ok(folder.join(file))
}

/// The library file of a track, in whichever audio format it was saved.
pub(super) fn existing(directory: &Path, id: &str) -> Result<Option<PathBuf>> {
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

/// The managed library and the staging directory on the same filesystem beside it.
#[derive(Clone)]
pub(super) struct Roots {
    pub(super) music: PathBuf,
    pub(super) staging: PathBuf,
}

impl Roots {
    /// Creates both directories. Staging defaults to `.music-sync-staging` beside the library,
    /// outside the tree a media server scans, and must share the library's filesystem.
    pub(super) fn prepare(music: &Path, staging: Option<&Path>) -> Result<Self> {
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

/// A library-relative path below `root`; anything that could leave it is rejected.
pub(super) fn within(root: &Path, path: &str) -> Result<PathBuf> {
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
pub(super) fn track_id(id: &str) -> bool {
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
        self.youtube.fingerprint(file).map_err(|error| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            self.failed("Fingerprinting", &name, error)
        })
    }

    fn import(&self, file: &ImportFile, id: &str, metadata: &Metadata) -> Result<String> {
        if !track_id(id) {
            return Err(Error::Invalid);
        }
        let container = container_for(&file.codec).ok_or(Error::Invalid)?;
        let roots = self.roots();
        let directory = roots.music.join("Tracks").join(&id[..2]);
        fs::create_dir_all(&directory).map_err(|_| Error::Storage)?;
        // A file left by an interrupted import is complete: it was renamed into place.
        let path = match existing(&directory, id)? {
            Some(path) => path,
            None => self.copy_in(file, id, metadata, container, &directory)?,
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
            .and_then(|()| copy.as_file().sync_all())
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
            .unwrap_or_else(std::sync::PoisonError::into_inner) = roots;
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
            .and_then(|()| {
                staged
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(0o644))
            })
            .and_then(|()| staged.as_file().sync_all())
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

    fn incoming(&self) -> Result<Option<PathBuf>> {
        let folder = self.roots().music.join(INCOMING_FOLDER);
        fs::create_dir_all(&folder).map_err(|_| Error::Storage)?;
        // Navidrome skips a folder that holds this file, so dropped music is not listed twice.
        let ignore = folder.join(".ndignore");
        if !ignore.exists() {
            fs::write(&ignore, "").map_err(|_| Error::Storage)?;
        }
        Ok(Some(folder.canonicalize().map_err(|_| Error::Storage)?))
    }

    fn remove_incoming(&self, file: &Path) -> Result<()> {
        let folder = self
            .roots()
            .music
            .join(INCOMING_FOLDER)
            .canonicalize()
            .map_err(|_| Error::NotFound)?;
        let kind = fs::symlink_metadata(file).map_err(|_| Error::NotFound)?;
        let file = file.canonicalize().map_err(|_| Error::NotFound)?;
        if !kind.is_file() || !file.starts_with(&folder) || file == folder {
            return Err(Error::Invalid);
        }
        fs::remove_file(&file).map_err(|_| Error::Storage)?;
        // Lyrics beside the audio file belong to it.
        let lyrics = file.with_extension("lrc");
        if fs::symlink_metadata(&lyrics).is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(lyrics);
        }
        let mut parent = file.parent();
        while let Some(directory) = parent.filter(|directory| *directory != folder) {
            if fs::remove_dir(directory).is_err() {
                break;
            }
            parent = directory.parent();
        }
        Ok(())
    }
}

impl Media {
    /// Copies an imported file into the library with its tags, without recoding it.
    fn copy_in(
        &self,
        file: &ImportFile,
        id: &str,
        metadata: &Metadata,
        container: &str,
        directory: &Path,
    ) -> Result<PathBuf> {
        let roots = self.roots();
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
            .map_err(|error| self.failed("Importing", id, error))?;
        let path = directory.join(format!("{id}.{container}"));
        fs::rename(&staged, &path).map_err(|_| Error::Storage)?;
        fs::File::open(directory)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| Error::Storage)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::{INCOMING_FOLDER, playlist_file};
    use crate::local::{Media, Tools};
    use music_sync_app::ports::{Error, LibraryFiles};
    use std::{fs, path::Path};

    #[test]
    fn the_incoming_folder_is_hidden_from_navidrome_and_gives_up_only_its_own_files() {
        let scratch = tempfile::tempdir().unwrap();
        let music = scratch.path().join("music");
        let tool = || "/nonexistent/tool".into();
        let tools = Tools {
            yt_dlp: tool(),
            ffmpeg: tool(),
            ffprobe: tool(),
            fpcalc: tool(),
        };
        let media = Media::new(
            tools,
            None,
            &music,
            None,
            scratch.path().join("covers"),
            false,
            false,
        )
        .unwrap();
        let folder = media.incoming().unwrap().unwrap();
        assert!(folder.ends_with(INCOMING_FOLDER));
        assert!(folder.join(".ndignore").is_file());

        let album = folder.join("Some album");
        fs::create_dir_all(&album).unwrap();
        fs::write(album.join("song.mp3"), b"audio").unwrap();
        fs::write(album.join("song.lrc"), b"[00:01.00] La").unwrap();
        fs::write(album.join("other.mp3"), b"audio").unwrap();
        media.remove_incoming(&album.join("song.mp3")).unwrap();
        assert!(!album.join("song.lrc").exists(), "its lyrics go with it");
        assert!(album.join("other.mp3").exists());
        media.remove_incoming(&album.join("other.mp3")).unwrap();
        assert!(!album.exists(), "an emptied folder is tidied up");
        assert!(folder.join(".ndignore").is_file());

        let outside = music.join("Tracks.mp3");
        fs::write(&outside, b"audio").unwrap();
        assert_eq!(media.remove_incoming(&outside), Err(Error::Invalid));
        assert_eq!(media.remove_incoming(&folder), Err(Error::Invalid));
        assert!(outside.exists());
    }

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
