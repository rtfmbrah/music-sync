//! Synthetic ports and fixtures shared by the library tests.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use music_sync_app::{
    App, Pacing,
    model::{
        Asset, ImportFile, ImportScan, Job, ListedTrack, Recording, Snapshot, Source, State,
        UnavailableTrack,
    },
    ports::{Acquirer, Error, Events, LibraryFiles, Result, StateLock, Store},
};
use music_sync_core::{
    Kind, Metadata,
    playlist::{Entry, Overlay},
};

pub(crate) const A: &str = "cTpvirQ-hPA";

pub(crate) const B: &str = "eOA5-AsRKC0";

pub(crate) const C: &str = "dQw4w9WgXcQ";

#[derive(Default)]
pub(crate) struct InMemory(Mutex<State>);

pub(crate) struct NoLock;

impl StateLock for NoLock {}

impl Store for InMemory {
    fn lock(&self) -> Result<Box<dyn StateLock>> {
        Ok(Box::new(NoLock))
    }
    fn job_lock(&self) -> Result<Box<dyn StateLock>> {
        Ok(Box::new(NoLock))
    }
    fn load(&self) -> Result<State> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, state: &State) -> Result<()> {
        self.0.lock().unwrap().clone_from(state);
        Ok(())
    }
}

/// The warnings the app writes to the sync log.
#[derive(Default)]
pub(crate) struct Log(pub(crate) Mutex<Vec<String>>);

impl Events for Log {
    fn progress(&self, _: &Job) {}
    fn note(&self, text: &str) {
        self.0.lock().unwrap().push(text.into());
    }
}

/// Files that exist in the managed library, shared by both fakes.
pub(crate) type Present = Arc<Mutex<BTreeSet<String>>>;

#[derive(Default)]
pub(crate) struct Media {
    pub(crate) present: Present,
    snapshots: Mutex<BTreeMap<String, Snapshot>>,
    pub(crate) inspected: Mutex<BTreeMap<String, Result<Recording>>>,
    pub(crate) inspect_calls: Mutex<Vec<String>>,
    pub(crate) playlist_calls: Mutex<Vec<String>>,
    pub(crate) downloads: Mutex<Vec<String>>,
    pub(crate) retagged: Mutex<Vec<(String, Metadata)>>,
    own_covers: Mutex<BTreeMap<u64, Vec<u8>>>,
}

impl Acquirer for Media {
    fn playlist(&self, id: &str) -> Result<Snapshot> {
        self.playlist_calls.lock().unwrap().push(id.into());
        self.snapshots
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or(Error::NotFound)
    }
    fn inspect(&self, id: &str) -> Result<Recording> {
        self.inspect_calls.lock().unwrap().push(id.into());
        self.inspected
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .unwrap_or(Err(Error::Unavailable))
    }
    fn search(&self, _: &str) -> Result<Vec<Recording>> {
        Ok(Vec::new())
    }
    fn acquire(&self, recording: &Recording) -> Result<(String, Vec<u32>)> {
        self.downloads.lock().unwrap().push(recording.id.clone());
        let path = format!("Tracks/{}.opus", recording.id);
        self.present.lock().unwrap().insert(path.clone());
        Ok((path, Vec::new()))
    }
    fn present(&self, path: &str) -> bool {
        self.present.lock().unwrap().contains(path)
    }
    fn retag(&self, path: &str, _: &str, metadata: &Metadata) -> Result<()> {
        self.retagged
            .lock()
            .unwrap()
            .push((path.into(), metadata.clone()));
        Ok(())
    }
    fn cache_cover(&self, _: u64, _: &str) -> Result<()> {
        Ok(())
    }
    fn cover(&self, _: u64) -> Result<Vec<u8>> {
        Err(Error::NotFound)
    }
    fn store_own_cover(&self, source_id: u64, image: &[u8]) -> Result<()> {
        self.own_covers
            .lock()
            .unwrap()
            .insert(source_id, image.to_vec());
        Ok(())
    }
    fn own_cover(&self, source_id: u64) -> Result<Vec<u8>> {
        self.own_covers
            .lock()
            .unwrap()
            .get(&source_id)
            .cloned()
            .ok_or(Error::NotFound)
    }
    fn remove_own_cover(&self, source_id: u64) -> Result<()> {
        self.own_covers.lock().unwrap().remove(&source_id);
        Ok(())
    }
}

pub(crate) struct Files {
    pub(crate) present: Present,
    pub(crate) root: Mutex<PathBuf>,
    pub(crate) scan: Mutex<ImportScan>,
    pub(crate) fingerprints: Mutex<BTreeMap<PathBuf, Vec<u32>>>,
    pub(crate) failures: Mutex<BTreeMap<PathBuf, Error>>,
    pub(crate) imported: Mutex<Vec<(PathBuf, String, Metadata)>>,
    pub(crate) copied: Mutex<Vec<(PathBuf, String)>>,
    pub(crate) removed: Mutex<Vec<(PathBuf, String)>>,
    pub(crate) fail_copy: Mutex<Option<String>>,
    pub(crate) fail_remove: Mutex<Option<String>>,
    pub(crate) fail_switch: Mutex<bool>,
    pub(crate) fail_playlists: Mutex<bool>,
    pub(crate) playlists: Mutex<BTreeMap<String, String>>,
    /// Covers beside the playlist files, by playlist file name.
    pub(crate) covers: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Files {
    fn new(present: Present) -> Self {
        Self {
            present,
            root: Mutex::new(PathBuf::from("/library")),
            scan: Mutex::default(),
            fingerprints: Mutex::default(),
            failures: Mutex::default(),
            imported: Mutex::default(),
            copied: Mutex::default(),
            removed: Mutex::default(),
            fail_copy: Mutex::default(),
            fail_remove: Mutex::default(),
            fail_switch: Mutex::new(false),
            fail_playlists: Mutex::new(false),
            playlists: Mutex::default(),
            covers: Mutex::default(),
        }
    }
}

impl LibraryFiles for Files {
    fn writes_playlists(&self) -> bool {
        true
    }
    fn write_playlist(&self, file: &str, content: &str) -> Result<()> {
        if *self.fail_playlists.lock().unwrap() {
            return Err(Error::Storage);
        }
        self.playlists
            .lock()
            .unwrap()
            .insert(file.into(), content.into());
        Ok(())
    }
    fn remove_playlist(&self, file: &str) -> Result<()> {
        self.playlists.lock().unwrap().remove(file);
        Ok(())
    }
    fn write_playlist_cover(&self, file: &str, image: &[u8]) -> Result<()> {
        self.covers
            .lock()
            .unwrap()
            .insert(file.into(), image.to_vec());
        Ok(())
    }
    fn remove_playlist_cover(&self, file: &str) -> Result<()> {
        self.covers.lock().unwrap().remove(file);
        Ok(())
    }
    fn root(&self) -> PathBuf {
        self.root.lock().unwrap().clone()
    }
    fn scan(&self, _: &Path) -> Result<ImportScan> {
        Ok(self.scan.lock().unwrap().clone())
    }
    fn fingerprint(&self, file: &Path) -> Result<Vec<u32>> {
        self.fingerprints
            .lock()
            .unwrap()
            .get(file)
            .cloned()
            .ok_or(Error::Tool)
    }
    fn import(&self, file: &ImportFile, id: &str, metadata: &Metadata) -> Result<String> {
        if let Some(error) = self.failures.lock().unwrap().get(&file.path) {
            return Err(*error);
        }
        self.imported
            .lock()
            .unwrap()
            .push((file.path.clone(), id.into(), metadata.clone()));
        let path = format!("Tracks/{id}.{}", file.codec);
        self.present.lock().unwrap().insert(path.clone());
        Ok(path)
    }
    fn prepare_root(&self, root: &Path) -> Result<PathBuf> {
        Ok(root.to_owned())
    }
    fn copy_to(&self, root: &Path, path: &str) -> Result<()> {
        if self.fail_copy.lock().unwrap().as_deref() == Some(path) {
            return Err(Error::Storage);
        }
        self.copied.lock().unwrap().push((root.into(), path.into()));
        Ok(())
    }
    fn switch_root(&self, root: &Path) -> Result<()> {
        if *self.fail_switch.lock().unwrap() {
            return Err(Error::Storage);
        }
        *self.root.lock().unwrap() = root.into();
        Ok(())
    }
    fn remove_from(&self, root: &Path, path: &str) -> Result<()> {
        if self.fail_remove.lock().unwrap().as_deref() == Some(path) {
            return Err(Error::Storage);
        }
        self.removed
            .lock()
            .unwrap()
            .push((root.into(), path.into()));
        Ok(())
    }
}

pub(crate) struct Fixture {
    pub(crate) app: App,
    pub(crate) store: Arc<InMemory>,
    pub(crate) media: Arc<Media>,
    pub(crate) files: Arc<Files>,
    pub(crate) log: Arc<Log>,
}

pub(crate) fn fixture() -> Fixture {
    let present = Present::default();
    let store = Arc::new(InMemory::default());
    let media = Arc::new(Media {
        present: present.clone(),
        ..Media::default()
    });
    let files = Arc::new(Files::new(present));
    let log = Arc::new(Log::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        files.clone(),
        None,
        log.clone(),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    Fixture {
        app,
        store,
        media,
        files,
        log,
    }
}

pub(crate) fn audio(
    path: &str,
    codec: &str,
    kbps: u32,
    seconds: u32,
    id: Option<&str>,
    title: &str,
) -> ImportFile {
    ImportFile {
        path: PathBuf::from(path),
        codec: codec.into(),
        bitrate_kbps: kbps,
        duration_secs: Some(seconds),
        video_id: id.map(str::to_owned),
        metadata: Metadata {
            title: title.into(),
            ..Metadata::default()
        },
    }
}

pub(crate) fn print(seed: u32) -> Vec<u32> {
    (0..120)
        .map(|index| seed.wrapping_mul(2_654_435_761).wrapping_add(index * 7919))
        .collect()
}

/// Puts a file straight into the library under its ID, as an earlier download or import left
/// it. A file with a video ID waits for a tag refresh from YouTube, as imported files did.
pub(crate) fn library_track(f: &Fixture, file: &ImportFile) -> String {
    let id = file
        .video_id
        .clone()
        .expect("a library track in these tests has an ID");
    let path = format!("Tracks/{id}.{}", file.codec);
    let mut metadata = file.metadata.clone();
    metadata.duration_secs = file.duration_secs;
    let mut state = f.state();
    state.assets.insert(
        id.clone(),
        Asset {
            id: id.clone(),
            path: path.clone(),
            metadata,
            edits: None,
            retag_pending: false,
            fingerprint: Vec::new(),
            refresh_pending: music_sync_core::video_id(&id),
            artwork: None,
            artwork_checked: None,
            release_rule: 0,
            lyrics_checked: None,
            loudness: None,
            loudness_checked: false,
        },
    );
    f.store.save(&state).unwrap();
    f.files.present.lock().unwrap().insert(path);
    id
}

/// A playlist kept only here, as earlier versions created from an imported M3U file.
pub(crate) fn local_playlist(f: &Fixture, name: &str, tracks: &[&str]) -> u64 {
    let mut state = f.state();
    let id = state.allocate();
    let entries: Vec<Entry> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| Entry {
            id: format!("local:{id}:{index}"),
            track_id: (*track).to_owned(),
        })
        .collect();
    state.sources.insert(
        id,
        Source {
            id,
            kind: Kind::Local,
            url: format!("/srv/music/_playlists/{name}.m3u"),
            provider_id: name.to_lowercase(),
            name: Some(name.into()),
            upstream_title: None,
            cover_ready: false,
            cover_origin: None,
            own_cover: false,
            youtube_cover: false,
            cover_version: 0,
            upstream: entries.clone(),
            effective: entries,
            overlay: Overlay::default(),
            listed_titles: BTreeMap::default(),
            listed_details: BTreeMap::default(),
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
            manual_only: false,
        },
    );
    f.store.save(&state).unwrap();
    id
}

impl Fixture {
    pub(crate) fn scan(&self, scan: ImportScan) {
        *self.files.scan.lock().unwrap() = scan;
    }
    pub(crate) fn state(&self) -> State {
        self.store.load().unwrap()
    }
}

/// A playlist entry YouTube no longer offers, waiting in the review for a replacement.
pub(crate) const GONE: &str = "18lCr6u2ry4";

pub(crate) fn missing_track(f: &Fixture) {
    let mut state = f.state();
    state
        .unavailable_tracks
        .insert(GONE.into(), UnavailableTrack::default());
    f.store.save(&state).unwrap();
}

pub(crate) fn youtube_playlist(f: &Fixture, ids: &[&str]) -> u64 {
    let source = f
        .app
        .add_source(
            Kind::Playlist,
            "https://music.youtube.com/playlist?list=PLimport",
            None,
        )
        .unwrap();
    f.media.snapshots.lock().unwrap().insert(
        "PLimport".into(),
        Snapshot {
            title: "Imported".into(),
            cover: None,
            complete: true,
            hidden_unavailable: 0,
            tracks: ids
                .iter()
                .map(|id| ListedTrack {
                    occurrence_id: None,
                    video_id: Some((*id).into()),
                    title: None,
                    channel: None,
                    duration_secs: None,
                })
                .collect(),
        },
    );
    source.id
}

pub(crate) fn provider(id: &str, title: &str, lyrics: Option<&str>) -> Recording {
    Recording {
        id: id.into(),
        album_audio: true,
        metadata: Metadata {
            title: title.into(),
            artist: Some("Provider artist".into()),
            album: Some("Provider album".into()),
            lyrics: lyrics.map(str::to_owned),
            ..Metadata::default()
        },
    }
}
