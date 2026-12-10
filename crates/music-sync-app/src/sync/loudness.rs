//! `ReplayGain` tags, so players can play tracks from different sources at one loudness.

use std::time::Instant;

use super::track_note;
use crate::{
    App,
    model::{Job, State},
    ports::{Error, Result},
};

/// Tracks measured per sync run. Measuring decodes the whole file, so a large library is
/// covered over several runs without holding up new songs.
const LOUDNESS_PER_RUN: usize = 100;

impl App {
    /// Measures tracks never measured and writes `ReplayGain` tags for them. The file is
    /// measured without the state lock and tagged with it, so edits made meanwhile stay.
    pub(super) fn add_loudness(&self, state: &mut State, job: &mut Job) -> Result<()> {
        if !self.media.measures_loudness() {
            return Ok(());
        }
        let due: Vec<_> = state
            .assets
            .values()
            .filter(|asset| !asset.loudness_checked && self.media.present(&asset.path))
            .take(LOUDNESS_PER_RUN)
            .map(|asset| (asset.id.clone(), asset.path.clone()))
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        job.phase = "loudness".into();
        job.message = format!(
            "Measuring loudness of {}",
            crate::count(due.len(), "track", "tracks")
        );
        job.begin_step("loudness", None);
        self.progress(state, job)?;
        let (mut tagged, mut failed) = (0, 0);
        let mut shown = Instant::now();
        for (id, path) in due {
            // Measuring and tagging run FFmpeg, so the state stays free meanwhile. Only a sync
            // rewrites audio files, so nothing else touches this one.
            let result = self.unlocked(state, || {
                let measured = self.media.measure_loudness(&path)?;
                let written = measured.map(|loudness| self.media.write_loudness(&path, loudness));
                Ok((measured, written))
            })?;
            // The file may have been replaced or removed meanwhile.
            let Some(asset) = state.assets.get_mut(&id).filter(|asset| asset.path == path) else {
                continue;
            };
            let (outcome, detail) = match result {
                Ok((Some(loudness), Some(Ok(true)))) => {
                    asset.loudness_checked = true;
                    asset.loudness = Some(loudness);
                    tagged += 1;
                    ("done", format!("{:+.1} dB", loudness.replaygain()))
                }
                Ok((Some(_), Some(Ok(false)))) => {
                    asset.loudness_checked = true;
                    ("none", "This format takes no ReplayGain tags".to_owned())
                }
                Ok((Some(_), _)) => {
                    failed += 1;
                    ("problem", "The tags could not be written".to_owned())
                }
                Ok((None, _)) => {
                    asset.loudness_checked = true;
                    ("none", "Silent".to_owned())
                }
                Err(Error::Storage) => return Err(Error::Storage),
                Err(_) => {
                    failed += 1;
                    ("problem", "The file could not be measured".to_owned())
                }
            };
            job.note_track(track_note(state, None, &id, outcome, &detail));
            self.progress_now_and_then(state, job, &mut shown)?;
        }
        let summary = format!("ReplayGain for {}", crate::count(tagged, "track", "tracks"));
        job.message.clone_from(&summary);
        if failed > 0 {
            job.end_step("problem", &format!("{summary}. {failed} failed."));
        } else {
            job.end_step("done", &summary);
        }
        self.progress(state, job)?;
        self.store.save(state)
    }
}
