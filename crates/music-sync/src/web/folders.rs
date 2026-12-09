//! Folder listing for the Web UI's folder picker. It shows the file system of the machine that
//! runs Music Sync, so the owner can choose import and library folders there.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;

/// Enough for any real music tree; a larger folder is cut off and marked as such.
const MAX_FOLDERS: usize = 1000;

#[derive(Debug, Serialize)]
pub struct Listing {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub folders: Vec<Folder>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub hidden: bool,
}

/// Lists the subfolders of `requested`, or of its nearest existing ancestor when it does not
/// exist yet (a new library folder, for example). Symbolic links are left out, as the import
/// does not follow them either.
pub fn list(requested: &Path) -> io::Result<Listing> {
    if !requested.is_absolute()
        || requested
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut path = requested.to_path_buf();
    while !fs::metadata(&path).is_ok_and(|info| info.is_dir()) {
        if !path.pop() {
            return Err(io::ErrorKind::NotFound.into());
        }
    }
    let mut folders = Vec::new();
    for entry in fs::read_dir(&path)? {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        folders.push(Folder {
            hidden: name.starts_with('.'),
            path: path.join(&name),
            name,
        });
    }
    folders.sort_by_cached_key(|folder| (folder.name.to_lowercase(), folder.name.clone()));
    let truncated = folders.len() > MAX_FOLDERS;
    folders.truncate(MAX_FOLDERS);
    Ok(Listing {
        parent: path.parent().map(Path::to_path_buf),
        path,
        folders,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(listing: &Listing) -> Vec<&str> {
        listing
            .folders
            .iter()
            .map(|folder| folder.name.as_str())
            .collect()
    }

    #[test]
    fn lists_only_real_subfolders_sorted_by_name() {
        let root = tempfile::tempdir().unwrap();
        for name in ["beta", "Alpha", ".cache", "gamma"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        fs::write(root.path().join("song.flac"), b"audio").unwrap();
        std::os::unix::fs::symlink(root.path().join("beta"), root.path().join("link")).unwrap();

        let listing = list(root.path()).unwrap();
        assert_eq!(listing.path, root.path());
        assert_eq!(listing.parent.as_deref(), root.path().parent());
        assert_eq!(names(&listing), [".cache", "Alpha", "beta", "gamma"]);
        assert!(listing.folders[0].hidden);
        assert!(!listing.folders[1].hidden);
        assert_eq!(listing.folders[1].path, root.path().join("Alpha"));
        assert!(!listing.truncated);
    }

    #[test]
    fn falls_back_to_the_nearest_existing_folder() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("music")).unwrap();
        let listing = list(&root.path().join("music/new/library")).unwrap();
        assert_eq!(listing.path, root.path().join("music"));
        assert!(listing.folders.is_empty());
    }

    #[test]
    fn rejects_relative_and_parent_paths() {
        for path in ["music", "./music", "/srv/../etc"] {
            let error = list(Path::new(path)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path}");
        }
    }

    #[test]
    fn caps_very_large_folders() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..=MAX_FOLDERS {
            fs::create_dir(root.path().join(format!("{index:05}"))).unwrap();
        }
        let listing = list(root.path()).unwrap();
        assert_eq!(listing.folders.len(), MAX_FOLDERS);
        assert!(listing.truncated);
    }
}
