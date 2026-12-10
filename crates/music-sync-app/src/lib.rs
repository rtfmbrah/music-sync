use std::{
    sync::{Arc, Mutex, atomic::AtomicU64},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use chrono::Utc;
use uuid::Uuid;

mod added_files;
mod covers;
pub mod cron;
mod jobs;
mod library;
mod locks;
pub mod model;
mod playlist_files;
pub mod ports;
mod review;
mod sources;
mod sync;
mod tracks;

pub use covers::MAX_OWN_COVER;
pub use library::{LibraryAdoption, LibraryMove};
use model::State;
use ports::{Acquirer, Events, LibraryFiles, PlaylistTarget, Result, Store};

#[derive(Clone, Copy)]
pub struct Pacing {
    pub minimum_interval: Duration,
    pub hourly_requests: usize,
    pub cooldown: Duration,
}

#[derive(Clone)]
pub struct App {
    store: Arc<dyn Store>,
    media: Arc<dyn Acquirer>,
    files: Arc<dyn LibraryFiles>,
    target: Option<Arc<dyn PlaylistTarget>>,
    events: Arc<dyn Events>,
    pacing: Pacing,
    paced_calls: Arc<AtomicU64>,
    /// When the web API was last asked; its calls keep their own short gap.
    last_browse: Arc<Mutex<Option<Instant>>>,
}

impl App {
    pub fn new(
        store: Arc<dyn Store>,
        media: Arc<dyn Acquirer>,
        files: Arc<dyn LibraryFiles>,
        target: Option<Arc<dyn PlaylistTarget>>,
        events: Arc<dyn Events>,
        pacing: Pacing,
    ) -> Self {
        Self {
            store,
            media,
            files,
            target,
            events,
            pacing: Pacing {
                hourly_requests: pacing.hourly_requests.max(1),
                ..pacing
            },
            paced_calls: Arc::new(AtomicU64::new(0)),
            last_browse: Arc::new(Mutex::new(None)),
        }
    }

    /// The same catalog, log and request budget with new tools, publishing target and pacing,
    /// for settings the owner changed while the service runs. Jobs already running keep the
    /// parts they started with.
    #[must_use]
    pub fn reconfigured(
        &self,
        media: Arc<dyn Acquirer>,
        files: Arc<dyn LibraryFiles>,
        target: Option<Arc<dyn PlaylistTarget>>,
        pacing: Pacing,
    ) -> Self {
        Self {
            media,
            files,
            target,
            pacing: Pacing {
                hourly_requests: pacing.hourly_requests.max(1),
                ..pacing
            },
            ..self.clone()
        }
    }

    /// Where progress and warnings go, for tools built after the application.
    pub fn events(&self) -> Arc<dyn Events> {
        Arc::clone(&self.events)
    }

    pub fn snapshot(&self) -> Result<State> {
        self.store.load()
    }
}

pub(crate) fn occurrence(prefix: &str) -> String {
    format!("{prefix}:{}", Uuid::new_v4())
}
fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn stamp() -> String {
    Utc::now().to_rfc3339()
}

/// A local time of day for messages, with the day when it is not today.
pub(crate) fn clock(epoch: u64) -> String {
    let Some(time) = i64::try_from(epoch)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
    else {
        return epoch.to_string();
    };
    let time = time.with_timezone(&chrono::Local);
    if time.date_naive() == chrono::Local::now().date_naive() {
        time.format("%H:%M").to_string()
    } else {
        time.format("%-d %b %Y, %H:%M").to_string()
    }
}

/// `count` with the singular or plural noun.
pub(crate) fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The number of albums in the library, after the owner's edits.
pub fn albums(state: &State) -> usize {
    state
        .assets
        .values()
        .filter_map(|asset| {
            let mut metadata = asset.metadata.clone();
            if let Some(edit) = &asset.edits {
                edit.apply(&mut metadata);
            }
            let album = metadata.album?.to_lowercase();
            let artist = metadata
                .album_artist
                .or(metadata.artist)
                .unwrap_or_default()
                .to_lowercase();
            Some((artist, album))
        })
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}
