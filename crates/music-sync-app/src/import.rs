//! Importing an existing music folder into the managed library.
//!
//! Files that carry the same YouTube video ID are copies of one recording: the best copy is
//! imported and the rest are reported as duplicates. An ID alone does not prove a song is new:
//! the library may hold the same audio under another video, such as the replacement chosen for
//! a track that left YouTube. So every file the library does not know by its ID is compared
//! with the library by audio fingerprint, duration and version hints. A file with an ID that
//! matches becomes an alias of the library track; one without an ID is left out.
//! Imported files are copied, never moved, and the import folder is never changed.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use music_sync_core::{
    Metadata, close_fingerprint,
    import::{codec_rank, playlist_key},
};

use crate::{
    App,
    model::{Asset, ImportFile, ImportReport, ImportScan, Job, JobKind, Problem, State},
    ports::{Error, Result},
    stamp,
};

mod copies;
mod playlists;
pub(crate) use copies::file_metadata;
use copies::{choose, group_metadata, planned_asset, same_length_and_version, same_recording};
use playlists::summary;

const PROBLEM_LIMIT: usize = 500;

fn display(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn note(report: &mut ImportReport, path: &Path, reason: impl Into<String>) {
    if report.problems.len() < PROBLEM_LIMIT {
        report.problems.push(Problem {
            path: display(path),
            reason: reason.into(),
        });
    }
}

impl App {
    /// Imports `folder` and returns the report. A dry run only plans and changes nothing.
    pub fn import_library(&self, folder: &Path, dry_run: bool) -> Result<ImportReport> {
        self.run_import(folder, dry_run, &mut |_| {})
    }

    /// Starts an import in the background and returns its job ID.
    pub fn queue_import(&self, folder: PathBuf, dry_run: bool) -> Result<u64> {
        self.queue(move |app, started| app.run_import(&folder, dry_run, started).map(|_| ()))
    }

    fn run_import(
        &self,
        folder: &Path,
        dry_run: bool,
        started: &mut dyn FnMut(u64),
    ) -> Result<ImportReport> {
        if !folder.is_absolute() {
            return Err(Error::Invalid);
        }
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        self.follow_library(&state)?;
        let verb = if dry_run {
            "Planning import"
        } else {
            "Importing"
        };
        let mut job = self.begin_job(
            &mut state,
            JobKind::Import,
            None,
            "scan",
            &format!("{verb}: scanning {}", display(folder)),
            0,
        )?;
        started(job.id);
        let mut report = ImportReport {
            folder: display(folder),
            dry_run,
            ..ImportReport::default()
        };
        let outcome = self
            .files
            .scan(folder)
            .and_then(|scan| self.apply_import(&mut state, &mut job, &mut report, scan));
        job.phase = "finished".into();
        job.completed_at = Some(stamp());
        match outcome {
            Ok(()) => {
                job.status = if report.problems.is_empty() {
                    "complete"
                } else {
                    "partial"
                }
                .into();
                job.message = summary(&report);
            }
            Err(error) => {
                job.status = "failed".into();
                job.message = format!("Import stopped: {error}");
            }
        }
        state.import_report = Some(report.clone());
        self.progress(&mut state, &job)?;
        outcome.map(|()| report)
    }

    fn apply_import(
        &self,
        state: &mut State,
        job: &mut Job,
        report: &mut ImportReport,
        scan: ImportScan,
    ) -> Result<()> {
        for problem in scan.skipped {
            if report.problems.len() < PROBLEM_LIMIT {
                report.problems.push(problem);
            }
        }
        report.audio_files = scan.files.len();
        let mut groups: BTreeMap<&str, Vec<&ImportFile>> = BTreeMap::new();
        let mut unidentified = Vec::new();
        for file in &scan.files {
            match &file.video_id {
                Some(id) => groups.entry(id).or_default().push(file),
                None => unidentified.push(file),
            }
        }
        // Better copies first, so a duplicate without an ID is compared with the kept copy.
        unidentified.sort_by(|a, b| {
            (codec_rank(&b.codec), b.bitrate_kbps)
                .cmp(&(codec_rank(&a.codec), a.bitrate_kbps))
                .then_with(|| a.path.cmp(&b.path))
        });
        report.without_id = unidentified.len();
        job.phase = "import".into();
        job.total = groups.len() + unidentified.len();
        let mut mapped: HashMap<&Path, String> = HashMap::new();
        // A dry run compares later files with the ones it plans to import as well.
        let mut planned: Vec<Asset> = Vec::new();

        self.import_identified(state, job, report, &groups, &mut mapped, &mut planned)?;
        self.import_unidentified(state, job, report, unidentified, &mut mapped, &mut planned)?;

        job.phase = "playlists".into();
        let mut playlists = scan.playlists;
        // Older copies of a playlist, e.g. in a backup folder, yield to the newest one.
        playlists.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        let mut seen = BTreeMap::new();
        for list in &playlists {
            let key = playlist_key(&list.name);
            if key.is_empty() {
                note(report, &list.path, "Playlist name has no letters or digits");
                continue;
            }
            if let Some(newer) = seen.get(&key) {
                note(
                    report,
                    &list.path,
                    format!("Older copy of playlist {newer} ignored"),
                );
                continue;
            }
            seen.insert(key.clone(), list.name.clone());
            let result = Self::import_playlist(state, report.dry_run, list, &key, &mapped);
            report.playlists.push(result);
        }
        if !report.dry_run {
            self.store.save(state)?;
            self.refresh_playlist_files(state);
        }
        Ok(())
    }

    /// Imports the best copy of each video and maps every copy to it.
    fn import_identified<'a>(
        &self,
        state: &mut State,
        job: &mut Job,
        report: &mut ImportReport,
        groups: &BTreeMap<&str, Vec<&'a ImportFile>>,
        mapped: &mut HashMap<&'a Path, String>,
        planned: &mut Vec<Asset>,
    ) -> Result<()> {
        for (id, files) in groups {
            let choice = choose(files);
            for file in files {
                mapped.insert(&file.path, (*id).to_owned());
            }
            for file in &choice.truncated {
                note(
                    report,
                    &file.path,
                    "Shorter than another copy; likely incomplete",
                );
            }
            for file in &choice.unsupported {
                note(
                    report,
                    &file.path,
                    format!("Unsupported codec {}", file.codec),
                );
            }
            report.duplicates += choice.duplicates.len();
            let Some(best) = choice.best else { continue };
            report.recordings += 1;
            job.current += 1;
            job.message = format!("Importing {} of {}", job.current, job.total);
            let target = state.aliases.get(*id).map_or(*id, String::as_str);
            let present = state
                .assets
                .get(target)
                .is_some_and(|asset| self.media.present(&asset.path));
            if present {
                report.already_in_library += 1;
                report.duplicates += 1;
                continue;
            }
            let metadata = group_metadata(best, files);
            let fingerprint = self.files.fingerprint(&best.path).unwrap_or_default();
            if let Some(existing) =
                self.same_audio(state, planned, &fingerprint, &metadata, !report.dry_run)
            {
                // Another upload of a song the library holds: playlists keep this video ID,
                // and the alias plays the library's file for it, as for a replacement.
                if !report.dry_run && !existing.starts_with("planned-") {
                    state.aliases.insert((*id).to_owned(), existing);
                }
                report.already_in_library += 1;
                report.duplicates += 1;
                report.same_audio += 1;
                continue;
            }
            if report.dry_run {
                planned.push(planned_asset(
                    format!("planned-{id}"),
                    metadata,
                    fingerprint,
                ));
                report.imported += 1;
                report.metadata_refresh += 1;
                continue;
            }
            match self.import_file(state, best, metadata, id, fingerprint, true) {
                Ok(()) => {
                    report.imported += 1;
                    report.metadata_refresh += 1;
                }
                Err(Error::Storage) => return Err(Error::Storage),
                Err(error) => note(report, &best.path, error.to_string()),
            }
            self.progress(state, job)?;
        }
        Ok(())
    }

    /// Imports files without a video ID under a new local ID, unless the library or this
    /// import already holds their audio.
    fn import_unidentified<'a>(
        &self,
        state: &mut State,
        job: &mut Job,
        report: &mut ImportReport,
        files: Vec<&'a ImportFile>,
        mapped: &mut HashMap<&'a Path, String>,
        planned: &mut Vec<Asset>,
    ) -> Result<()> {
        for (index, file) in files.into_iter().enumerate() {
            job.current += 1;
            job.message = format!("Importing {} of {}", job.current, job.total);
            let fingerprint = self.files.fingerprint(&file.path).unwrap_or_default();
            let metadata = file_metadata(file);
            if let Some(existing) =
                self.same_audio(state, planned, &fingerprint, &metadata, !report.dry_run)
            {
                mapped.insert(&file.path, existing);
                report.duplicates += 1;
                continue;
            }
            if fingerprint.is_empty() {
                note(
                    report,
                    &file.path,
                    "No audio fingerprint; imported without a duplicate check",
                );
            }
            if report.dry_run {
                // Its track ID is assigned during the real run; playlists count it as matched.
                let id = format!("planned-{index}");
                mapped.insert(&file.path, id.clone());
                planned.push(planned_asset(id, metadata, fingerprint));
                report.recordings += 1;
                report.imported += 1;
                continue;
            }
            let id = format!("local-{}", uuid::Uuid::new_v4().simple());
            match self.import_file(state, file, metadata, &id, fingerprint, false) {
                Ok(()) => {
                    mapped.insert(&file.path, id);
                    report.recordings += 1;
                    report.imported += 1;
                }
                Err(Error::Storage) => return Err(Error::Storage),
                Err(error) => note(report, &file.path, error.to_string()),
            }
            self.progress(state, job)?;
        }
        Ok(())
    }

    /// The library track, or a track this dry run plans to import, with the same audio, length
    /// and version as an imported file. Library tracks downloaded before fingerprints were kept
    /// get one from their file when their length and version agree; `keep` stores it.
    pub(crate) fn same_audio(
        &self,
        state: &mut State,
        planned: &[Asset],
        fingerprint: &[u32],
        metadata: &Metadata,
        keep: bool,
    ) -> Option<String> {
        if fingerprint.is_empty() {
            return None;
        }
        let root = self.files.root();
        let alike: Vec<String> = state
            .assets
            .values()
            .filter(|asset| {
                same_length_and_version(asset, metadata) && self.media.present(&asset.path)
            })
            .map(|asset| asset.id.clone())
            .collect();
        for id in alike {
            let Some(asset) = state.assets.get_mut(&id) else {
                continue;
            };
            let stored = if asset.fingerprint.is_empty() {
                match self.files.fingerprint(&root.join(&asset.path)) {
                    Ok(found) if keep => {
                        asset.fingerprint = found;
                        asset.fingerprint.clone()
                    }
                    Ok(found) => found,
                    Err(_) => continue,
                }
            } else {
                asset.fingerprint.clone()
            };
            if close_fingerprint(&stored, fingerprint) {
                return Some(id);
            }
        }
        planned
            .iter()
            .find(|asset| same_recording(asset, fingerprint, metadata))
            .map(|asset| asset.id.clone())
    }

    pub(crate) fn import_file(
        &self,
        state: &mut State,
        file: &ImportFile,
        metadata: Metadata,
        id: &str,
        fingerprint: Vec<u32>,
        known_id: bool,
    ) -> Result<()> {
        let edits = state.assets.get(id).and_then(|asset| asset.edits.clone());
        let mut tagged = metadata.clone();
        if let Some(edit) = &edits {
            edit.apply_for_file(&mut tagged);
        }
        let path = self.files.import(file, id, &tagged)?;
        state.assets.insert(
            id.to_owned(),
            Asset {
                id: id.to_owned(),
                path,
                metadata,
                edits,
                retag_pending: false,
                fingerprint,
                refresh_pending: known_id,
                artwork: None,
                artwork_checked: None,
                release_rule: 0,
                lyrics_checked: None,
            },
        );
        Ok(())
    }
}
