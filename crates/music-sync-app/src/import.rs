//! Taking the music the owner drops into the library's Incoming folder into the library.
//!
//! Files that carry the same YouTube video ID are copies of one recording: the best copy is
//! imported and the rest are reported as duplicates. An ID alone does not prove a song is new:
//! the library may hold the same audio under another video, such as the replacement chosen for
//! a track that left YouTube. So every file the library does not know by its ID is compared
//! with the library by audio fingerprint, duration and version hints. A file with an ID that
//! matches becomes an alias of the library track; one without an ID is left out.
//! A file is copied into the library's own layout and tagged; the copy in Incoming is removed
//! once the library holds it, and a file that could not be taken stays there.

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
    model::{Asset, ImportFile, ImportReport, ImportScan, Job, JobKind, Problem, State, TrackNote},
    ports::{Error, Result},
    stamp,
};

mod copies;
mod playlists;
pub(crate) use copies::file_metadata;
use copies::{choose, group_metadata, same_length_and_version};
use playlists::summary;

const PROBLEM_LIMIT: usize = 500;

/// The files an import mapped to a library track, and the playlists it applied.
struct Taken {
    files: Vec<(PathBuf, String)>,
    playlists: Vec<PathBuf>,
}

fn display(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// A note for the activity view on what became of a file.
fn file_note(file: &ImportFile, metadata: &Metadata, outcome: &str, detail: &str) -> TrackNote {
    TrackNote {
        track_id: display(&file.path),
        artist: metadata.artist.clone(),
        title: Some(metadata.title.clone()).filter(|title| !title.is_empty()),
        outcome: outcome.into(),
        detail: detail.into(),
    }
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
    /// Takes what the owner dropped into the library's Incoming folder into the library, as a
    /// job of its own, and returns the report. A sync does the same before its sources.
    pub fn scan_incoming(&self) -> Result<ImportReport> {
        self.run_incoming(&mut |_| {})
    }

    /// The Incoming folder of the library in use, created when missing.
    pub fn incoming_dir(&self) -> Result<Option<PathBuf>> {
        self.files.incoming()
    }

    /// Starts [`App::scan_incoming`] in the background and returns its job ID.
    pub fn queue_incoming(&self) -> Result<u64> {
        self.queue(move |app, started| app.run_incoming(started).map(|_| ()))
    }

    fn run_incoming(&self, started: &mut dyn FnMut(u64)) -> Result<ImportReport> {
        let _locks = self.lock_job()?;
        let mut state = self.store.load()?;
        self.follow_library(&state)?;
        let mut job = self.begin_job(
            &mut state,
            JobKind::Import,
            None,
            "scan",
            "Checking the Incoming folder",
            0,
        )?;
        started(job.id);
        let outcome = self
            .take_incoming(&mut state, &mut job)
            .map(Option::unwrap_or_default);
        job.phase = "finished".into();
        job.completed_at = Some(stamp());
        match &outcome {
            Ok(report) => {
                job.status = if report.problems.is_empty() {
                    "complete"
                } else {
                    "partial"
                }
                .into();
                job.message = if report.audio_files == 0 && report.playlists.is_empty() {
                    "The Incoming folder holds no music".into()
                } else {
                    summary(report)
                };
                state.import_report = Some(report.clone());
            }
            Err(error) => {
                job.status = "failed".into();
                job.message = format!("Incoming folder: {error}");
            }
        }
        self.progress(&mut state, &job)?;
        outcome
    }

    /// Takes the music the owner dropped into the library's Incoming folder into the library,
    /// as a step of `job`. Files that are now in the library, as a new track or as a copy of
    /// one it held, leave the folder, as do playlists that were applied; the rest stay, with
    /// the reason in the report. `None` when the folder holds nothing to take.
    pub(crate) fn take_incoming(
        &self,
        state: &mut State,
        job: &mut Job,
    ) -> Result<Option<ImportReport>> {
        let Some(folder) = self.files.incoming()? else {
            return Ok(None);
        };
        let scan = self.files.scan(&folder)?;
        if scan.files.is_empty() && scan.playlists.is_empty() && scan.skipped.is_empty() {
            return Ok(None);
        }
        let mut report = ImportReport {
            folder: display(&folder),
            ..ImportReport::default()
        };
        // The step's own counters stay those of the job around it.
        let (phase, current, total) = (job.phase.clone(), job.current, job.total);
        job.begin_step("incoming", None);
        let outcome = self.apply_import(state, job, &mut report, scan);
        (job.phase, job.current, job.total) = (phase, current, total);
        let taken = match outcome {
            Ok(taken) => taken,
            Err(error) => {
                job.end_step("problem", &error.to_string());
                return Err(error);
            }
        };
        for (path, id) in &taken.files {
            if crate::sync::asset_for(state, id).is_some()
                && self.files.remove_incoming(path).is_err()
            {
                note(
                    &mut report,
                    path,
                    "In the library now, but it could not be removed from Incoming",
                );
            }
        }
        for path in &taken.playlists {
            if self.files.remove_incoming(path).is_err() {
                note(
                    &mut report,
                    path,
                    "Applied, but it could not be removed from Incoming",
                );
            }
        }
        let outcome = if report.problems.is_empty() {
            "done"
        } else {
            "problem"
        };
        job.end_step(outcome, &playlists::incoming_summary(&report));
        Ok(Some(report))
    }

    fn apply_import(
        &self,
        state: &mut State,
        job: &mut Job,
        report: &mut ImportReport,
        scan: ImportScan,
    ) -> Result<Taken> {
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
        self.import_identified(state, job, report, &groups, &mut mapped)?;
        self.import_unidentified(state, job, report, unidentified, &mut mapped)?;

        job.phase = "playlists".into();
        let mut playlists = scan.playlists;
        // Older copies of a playlist, e.g. in a backup folder, yield to the newest one.
        playlists.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        let mut seen = BTreeMap::new();
        let mut taken_playlists = Vec::new();
        for list in &playlists {
            let key = playlist_key(&list.name);
            if key.is_empty() {
                note(report, &list.path, "Playlist name has no letters or digits");
                continue;
            }
            if let Some(newer) = seen.get(&key) {
                // It leaves the folder with the newer copy, so a later pass cannot apply it.
                note(
                    report,
                    &list.path,
                    format!("Older copy of playlist {newer} ignored"),
                );
                taken_playlists.push(list.path.clone());
                continue;
            }
            seen.insert(key.clone(), list.name.clone());
            let result = Self::import_playlist(state, list, &key, &mapped);
            if !result.action.ends_with("skipped") {
                taken_playlists.push(list.path.clone());
            }
            report.playlists.push(result);
        }
        self.store.save(state)?;
        self.refresh_playlist_files(state);
        Ok(Taken {
            files: mapped
                .into_iter()
                .map(|(path, id)| (path.to_owned(), id))
                .collect(),
            playlists: taken_playlists,
        })
    }

    /// Imports the best copy of each video and maps every copy to it.
    fn import_identified<'a>(
        &self,
        state: &mut State,
        job: &mut Job,
        report: &mut ImportReport,
        groups: &BTreeMap<&str, Vec<&'a ImportFile>>,
        mapped: &mut HashMap<&'a Path, String>,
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
            let metadata = group_metadata(best, files);
            if present {
                report.already_in_library += 1;
                report.duplicates += 1;
                job.note_track(file_note(best, &metadata, "none", "Already in the library"));
                continue;
            }
            let fingerprint = self.files.fingerprint(&best.path).unwrap_or_default();
            if let Some(existing) = self.same_audio(state, &fingerprint, &metadata) {
                // Another upload of a song the library holds: playlists keep this video ID,
                // and the alias plays the library's file for it, as for a replacement.
                state.aliases.insert((*id).to_owned(), existing);
                report.already_in_library += 1;
                report.duplicates += 1;
                report.same_audio += 1;
                job.note_track(file_note(best, &metadata, "none", "Already in the library"));
                continue;
            }
            let named = file_note(best, &metadata, "done", "Added to the library");
            match self.import_file(state, best, metadata, id, fingerprint, true) {
                Ok(()) => {
                    report.imported += 1;
                    report.metadata_refresh += 1;
                    job.note_track(named);
                }
                Err(Error::Storage) => return Err(Error::Storage),
                Err(error) => {
                    job.note_track(TrackNote {
                        outcome: "problem".into(),
                        detail: error.to_string(),
                        ..named
                    });
                    note(report, &best.path, error.to_string());
                }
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
    ) -> Result<()> {
        for file in files {
            job.current += 1;
            job.message = format!("Importing {} of {}", job.current, job.total);
            let fingerprint = self.files.fingerprint(&file.path).unwrap_or_default();
            let metadata = file_metadata(file);
            if let Some(existing) = self.same_audio(state, &fingerprint, &metadata) {
                mapped.insert(&file.path, existing);
                report.duplicates += 1;
                job.note_track(file_note(file, &metadata, "none", "Already in the library"));
                continue;
            }
            if fingerprint.is_empty() {
                note(
                    report,
                    &file.path,
                    "No audio fingerprint; imported without a duplicate check",
                );
            }
            let id = format!("local-{}", uuid::Uuid::new_v4().simple());
            let named = file_note(file, &metadata, "done", "Added to the library");
            match self.import_file(state, file, metadata, &id, fingerprint, false) {
                Ok(()) => {
                    mapped.insert(&file.path, id);
                    report.recordings += 1;
                    report.imported += 1;
                    job.note_track(named);
                }
                Err(Error::Storage) => return Err(Error::Storage),
                Err(error) => {
                    job.note_track(TrackNote {
                        outcome: "problem".into(),
                        detail: error.to_string(),
                        ..named
                    });
                    note(report, &file.path, error.to_string());
                }
            }
            self.progress(state, job)?;
        }
        Ok(())
    }

    /// The library track with the same audio, length and version as a new file. Library tracks
    /// downloaded before fingerprints were kept get one from their file when their length and
    /// version agree.
    pub(crate) fn same_audio(
        &self,
        state: &mut State,
        fingerprint: &[u32],
        metadata: &Metadata,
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
                    Ok(found) => {
                        asset.fingerprint = found;
                        asset.fingerprint.clone()
                    }
                    Err(_) => continue,
                }
            } else {
                asset.fingerprint.clone()
            };
            if close_fingerprint(&stored, fingerprint) {
                return Some(id);
            }
        }
        None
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
