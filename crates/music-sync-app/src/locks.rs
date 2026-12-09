//! A long job, such as a sync, holds the job lock throughout but the state lock only while it
//! works on the state. It lets go of the state while it waits for the network, so the owner can
//! edit other playlists and tracks meanwhile, and reloads the state afterwards.

use std::{cell::RefCell, time::Duration};

use music_sync_core::playlist;

use crate::{
    App,
    model::{Source, State},
    ports::{Result, StateLock},
};

thread_local! {
    /// The state lock held by the long job running on this thread.
    static HELD: RefCell<Option<Box<dyn StateLock>>> = const { RefCell::new(None) };
}

/// Both locks of a long job. Dropping it releases the state first, then the job.
pub(crate) struct JobLocks {
    _job: Box<dyn StateLock>,
}

impl Drop for JobLocks {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().take());
    }
}

impl App {
    pub(crate) fn lock_job(&self) -> Result<JobLocks> {
        let job = self.store.job_lock()?;
        let state = self.store.lock()?;
        HELD.with(|held| *held.borrow_mut() = Some(state));
        Ok(JobLocks { _job: job })
    }

    /// Runs `call` without the state lock when a long job on this thread holds it: saves the
    /// state first and reloads it after, with any changes the owner made meanwhile. `call`
    /// must not touch the state, and the caller must not hold copies of what the owner may
    /// change, or must merge them as [`adopt_owner_changes`] does.
    pub(crate) fn unlocked<T>(&self, state: &mut State, call: impl FnOnce() -> T) -> Result<T> {
        let Some(lock) = HELD.with(|held| held.borrow_mut().take()) else {
            return Ok(call());
        };
        if let Err(error) = self.store.save(state) {
            HELD.with(|held| *held.borrow_mut() = Some(lock));
            return Err(error);
        }
        drop(lock);
        let result = call();
        let lock = self.store.lock()?;
        HELD.with(|held| *held.borrow_mut() = Some(lock));
        *state = self.store.load()?;
        Ok(result)
    }

    /// Gives a waiting change a moment with the state between two steps of a long loop.
    pub(crate) fn let_changes_in(&self, state: &mut State) -> Result<()> {
        self.unlocked(state, || std::thread::sleep(Duration::from_millis(30)))
    }
}

/// Brings the owner's changes to `source` made while a long job worked on its own copy into
/// that copy: its name, link and edits to the order. False when the owner removed it. The sync
/// changes the overlay only while it holds the state lock and stores the source right after, so
/// the stored overlay is always the newer one.
pub(crate) fn adopt_owner_changes(state: &State, source: &mut Source) -> bool {
    let Some(current) = state.sources.get(&source.id) else {
        return false;
    };
    if current.kind != source.kind || current.provider_id != source.provider_id {
        // The owner linked another playlist: what the sync read belongs to the old one.
        source.clone_from(current);
        return true;
    }
    let sync_changed =
        source.upstream != current.upstream || source.suspect_snapshot != current.suspect_snapshot;
    source.name.clone_from(&current.name);
    source.url.clone_from(&current.url);
    source.overlay.clone_from(&current.overlay);
    if source.suspect_snapshot == current.suspect_snapshot {
        source.accept_suspect = current.accept_suspect;
    }
    source.effective = playlist::merge(&source.upstream, &source.overlay);
    source.revision = current.revision + u64::from(sync_changed);
    true
}
