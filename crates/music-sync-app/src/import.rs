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
    Kind, Metadata, close_fingerprint,
    import::{codec_rank, container_for, playlist_key, title_from_name},
    playlist::{self, Overlay},
    variant_tokens,
};

use crate::{
    App,
    model::{
        Asset, ImportFile, ImportPlaylist, ImportReport, ImportScan, Job, JobKind, PlaylistImport,
        PlaylistItem, Problem, Source, State,
    },
    occurrence,
    ports::{Error, Result},
    stamp,
};

const PROBLEM_LIMIT: usize = 500;

/// Which copies of one recording to import, keep as duplicates, or reject as truncated.
#[derive(Debug, PartialEq)]
pub(crate) struct Choice<'a> {
    pub best: Option<&'a ImportFile>,
    pub duplicates: Vec<&'a ImportFile>,
    pub truncated: Vec<&'a ImportFile>,
    pub unsupported: Vec<&'a ImportFile>,
}

/// Chooses the copy to import among files of the same recording. A copy much shorter than the
/// longest one is an interrupted download. Among the rest the preferred codec wins, then the
/// higher bitrate; the path breaks ties so repeated runs choose the same file.
pub(crate) fn choose<'a>(files: &[&'a ImportFile]) -> Choice<'a> {
    let longest = files.iter().filter_map(|file| file.duration_secs).max();
    let (truncated, complete): (Vec<&ImportFile>, Vec<&ImportFile>) = files
        .iter()
        .copied()
        .partition(|file| match (file.duration_secs, longest) {
            (Some(length), Some(longest)) => longest - length > 5.max(longest / 33),
            _ => false,
        });
    let (supported, unsupported): (Vec<&ImportFile>, Vec<&ImportFile>) = complete
        .into_iter()
        .partition(|file| container_for(&file.codec).is_some());
    let best = supported.iter().copied().max_by(|a, b| {
        (codec_rank(&a.codec), a.bitrate_kbps)
            .cmp(&(codec_rank(&b.codec), b.bitrate_kbps))
            .then_with(|| b.path.cmp(&a.path))
    });
    let duplicates = supported
        .into_iter()
        .filter(|file| !best.is_some_and(|best| std::ptr::eq(best, *file)))
        .collect();
    Choice {
        best,
        duplicates,
        truncated,
        unsupported,
    }
}

/// Tags read from the file, completed from its name when they have no title.
pub(crate) fn file_metadata(file: &ImportFile) -> Metadata {
    let mut metadata = file.metadata.clone();
    if metadata.title.trim().is_empty() {
        let stem = file
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (artist, title) = title_from_name(&stem);
        metadata.title = title;
        if metadata.artist.is_none() {
            metadata.artist = artist;
        }
    }
    if metadata.duration_secs.is_none() {
        metadata.duration_secs = file.duration_secs;
    }
    metadata
}

/// The chosen copy's tags with gaps filled from the other copies: lyrics often sit beside only
/// one of them, and older downloads may carry tags the newer one lacks.
pub(crate) fn group_metadata(best: &ImportFile, files: &[&ImportFile]) -> Metadata {
    let mut merged = best.clone();
    let metadata = &mut merged.metadata;
    for other in files.iter().filter(|file| !std::ptr::eq(**file, best)) {
        let other = &other.metadata;
        if metadata.title.trim().is_empty() {
            metadata.title.clone_from(&other.title);
        }
        for (field, value) in [
            (&mut metadata.artist, &other.artist),
            (&mut metadata.album, &other.album),
            (&mut metadata.album_artist, &other.album_artist),
            (&mut metadata.genre, &other.genre),
            (&mut metadata.lyrics, &other.lyrics),
        ] {
            if field.is_none() {
                field.clone_from(value);
            }
        }
        metadata.year = metadata.year.or(other.year);
        metadata.track_number = metadata.track_number.or(other.track_number);
        metadata.disc_number = metadata.disc_number.or(other.disc_number);
    }
    file_metadata(&merged)
}

/// Fingerprints alone do not establish identity: the duration and version hints must agree too.
fn same_recording(asset: &Asset, fingerprint: &[u32], metadata: &Metadata) -> bool {
    same_length_and_version(asset, metadata) && close_fingerprint(&asset.fingerprint, fingerprint)
}

fn same_length_and_version(asset: &Asset, metadata: &Metadata) -> bool {
    let durations_agree = match (asset.metadata.duration_secs, metadata.duration_secs) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 3,
        _ => false,
    };
    durations_agree && variant_tokens(&asset.metadata) == variant_tokens(metadata)
}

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

        for (id, files) in &groups {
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
                self.same_audio(state, &planned, &fingerprint, &metadata, !report.dry_run)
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

        for (index, file) in unidentified.into_iter().enumerate() {
            job.current += 1;
            job.message = format!("Importing {} of {}", job.current, job.total);
            let fingerprint = self.files.fingerprint(&file.path).unwrap_or_default();
            let metadata = file_metadata(file);
            if let Some(existing) =
                self.same_audio(state, &planned, &fingerprint, &metadata, !report.dry_run)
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
            let result = self.import_playlist(state, report.dry_run, list, &key, &mapped);
            report.playlists.push(result);
        }
        if !report.dry_run {
            self.store.save(state)?;
            let _ = self.write_playlist_files(state);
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

    fn import_playlist(
        &self,
        state: &mut State,
        dry_run: bool,
        list: &ImportPlaylist,
        key: &str,
        mapped: &HashMap<&Path, String>,
    ) -> PlaylistImport {
        let mut tracks = Vec::new();
        let mut unresolved = 0;
        for item in &list.items {
            match item {
                PlaylistItem::File(path) => match mapped.get(path.as_path()) {
                    Some(id) => tracks.push(id.clone()),
                    None => unresolved += 1,
                },
                PlaylistItem::Video(id) => tracks.push(id.clone()),
                PlaylistItem::Missing(_) => unresolved += 1,
            }
        }
        let mut result = PlaylistImport {
            name: list.name.clone(),
            entries: list.items.len(),
            matched: tracks.len(),
            missing: unresolved,
            action: String::new(),
        };
        let existing = state.sources.values_mut().find(|source| {
            playlist_key(source.display_name()) == key && source.kind != Kind::Track
        });
        match existing {
            Some(source) if source.kind == Kind::Playlist => {
                result.action = format!("Matches YouTube source #{}; left unchanged", source.id);
            }
            _ if tracks.is_empty() => {
                result.action = "No tracks could be matched; skipped".into();
            }
            Some(source) => {
                result.action = format!("Updates local playlist #{}", source.id);
                if !dry_run {
                    let entries =
                        playlist::align(&source.upstream, &tracks, || occurrence("import"));
                    source.upstream = entries;
                    source.effective = playlist::merge(&source.upstream, &source.overlay);
                    source.revision += 1;
                }
            }
            None if dry_run => result.action = "Creates a local playlist".into(),
            None => {
                let id = state.allocate();
                let upstream = playlist::align(&[], &tracks, || occurrence("import"));
                state
                    .sources
                    .insert(id, local_source(id, list, key, upstream));
                result.action = format!("Created local playlist #{id}");
            }
        }
        result
    }
}

/// A track a dry run would import, kept only to compare later files with.
fn planned_asset(id: String, metadata: Metadata, fingerprint: Vec<u32>) -> Asset {
    Asset {
        id,
        path: String::new(),
        metadata,
        edits: None,
        retag_pending: false,
        fingerprint,
        refresh_pending: false,
        artwork: None,
        artwork_checked: None,
        release_rule: 0,
        lyrics_checked: None,
    }
}

fn local_source(
    id: u64,
    list: &ImportPlaylist,
    key: &str,
    upstream: Vec<playlist::Entry>,
) -> Source {
    Source {
        id,
        kind: Kind::Local,
        url: display(&list.path),
        provider_id: key.to_owned(),
        name: Some(list.name.clone()),
        upstream_title: None,
        cover_ready: false,
        cover_origin: None,
        effective: upstream.clone(),
        upstream,
        overlay: Overlay::default(),
        listed_titles: Default::default(),
        listed_details: Default::default(),
        navidrome_id: None,
        published: Vec::new(),
        pending: None,
        pending_creation: false,
        published_cover: None,
        has_snapshot: true,
        suspect_snapshot: None,
        accept_suspect: false,
        revision: 0,
        remote_conflict: false,
    }
}

fn summary(report: &ImportReport) -> String {
    let lead = if report.dry_run {
        "Import plan"
    } else {
        "Import finished"
    };
    format!(
        "{lead}: {} audio files, {} recordings, {} {}, {} already in the library, {} duplicates, {} playlists, {} problems.",
        report.audio_files,
        report.recordings,
        report.imported,
        if report.dry_run {
            "to import"
        } else {
            "imported"
        },
        report.already_in_library,
        report.duplicates,
        report.playlists.len(),
        report.problems.len(),
    )
}
