//! Changing the managed library directory.
//!
//! Files are copied before the stored setting changes and removed from the old directory only
//! afterwards, so an interruption leaves either the old or the new directory complete.

use std::path::{Path, PathBuf};

use crate::{
    App,
    model::JobKind,
    ports::{Error, Result},
    stamp,
};

/// The result of a library move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryMove {
    pub root: PathBuf,
    pub moved: usize,
    pub left_behind: usize,
}

/// The result of recording a library that already lives in another directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryAdoption {
    pub root: PathBuf,
    pub found: usize,
    pub total: usize,
}

impl App {
    pub fn library_dir(&self) -> PathBuf {
        self.files.root()
    }

    /// Records that the library already lives at `root`, for example after it was copied to
    /// another machine, without copying or removing files. A directory holding none of the
    /// catalog's files is refused, since it is most likely the wrong one.
    pub fn adopt_library(&self, root: &Path) -> Result<LibraryAdoption> {
        if !root.is_absolute() {
            return Err(Error::Invalid);
        }
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        let root = self.files.prepare_root(root)?;
        let previous = self.files.root();
        self.files.switch_root(&root)?;
        let total = state.assets.len();
        let found = state
            .assets
            .values()
            .filter(|asset| self.media.present(&asset.path))
            .count();
        if total > 0 && found == 0 {
            let _ = self.files.switch_root(&previous);
            return Err(Error::NotFound);
        }
        state.library_dir = Some(root.to_string_lossy().into_owned());
        // The playlist files may not have come along; write them into this library.
        state.playlist_files.clear();
        self.store.save(&state)?;
        let _ = self.write_playlist_files(&mut state);
        Ok(LibraryAdoption { root, found, total })
    }

    pub fn move_library(&self, root: &Path) -> Result<LibraryMove> {
        self.run_move(root, &mut |_| {})
    }

    pub fn queue_library_move(&self, root: PathBuf) -> Result<u64> {
        self.queue(move |app, started| app.run_move(&root, started).map(|_| ()))
    }

    fn run_move(&self, root: &Path, started: &mut dyn FnMut(u64)) -> Result<LibraryMove> {
        if !root.is_absolute() {
            return Err(Error::Invalid);
        }
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        self.follow_library(&state)?;
        let old = self.files.root();
        let root = self.files.prepare_root(root)?;
        let paths: Vec<String> = state
            .assets
            .values()
            .filter(|asset| self.media.present(&asset.path))
            .map(|asset| asset.path.clone())
            .collect();
        let mut job = self.begin_job(
            &mut state,
            JobKind::Library,
            None,
            "library",
            &format!("Moving the library to {}", root.display()),
            paths.len(),
        )?;
        started(job.id);
        let mut result = LibraryMove {
            root: root.clone(),
            moved: 0,
            left_behind: 0,
        };
        let outcome = (|| {
            if root != old {
                for path in &paths {
                    self.files.copy_to(&root, path)?;
                    job.current += 1;
                    self.progress(&mut state, &job)?;
                }
            }
            let previous = state
                .library_dir
                .replace(root.to_string_lossy().into_owned());
            self.store.save(&state)?;
            if let Err(error) = self.files.switch_root(&root) {
                state.library_dir = previous;
                self.store.save(&state)?;
                return Err(error);
            }
            if root != old {
                // The playlist files are written anew and leave the old directory with the tracks.
                let previous: Vec<String> = state.playlist_files.keys().cloned().collect();
                state.playlist_files.clear();
                let _ = self.write_playlist_files(&mut state);
                for file in previous {
                    let _ = self
                        .files
                        .remove_from(&old, &format!("{}/{file}", music_sync_core::m3u::FOLDER));
                }
            }
            if root != old {
                for path in &paths {
                    match self.files.remove_from(&old, path) {
                        Ok(()) => result.moved += 1,
                        Err(_) => result.left_behind += 1,
                    }
                }
            }
            Ok(())
        })();
        job.phase = "finished".into();
        job.completed_at = Some(stamp());
        match outcome {
            Ok(()) => {
                job.status = if result.left_behind == 0 {
                    "complete"
                } else {
                    "partial"
                }
                .into();
                job.message = format!(
                    "Library now at {}: {} files moved, {} copies left in the old directory.",
                    root.display(),
                    result.moved,
                    result.left_behind
                );
            }
            Err(error) => {
                job.status = "failed".into();
                job.message =
                    format!("Library move stopped; the previous directory stays in use: {error}");
            }
        }
        self.progress(&mut state, &job)?;
        outcome.map(|()| result)
    }
}
