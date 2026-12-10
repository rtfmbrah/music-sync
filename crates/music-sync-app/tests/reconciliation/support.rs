//! Synthetic ports and fixtures shared by the sync tests.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use music_sync_app::{
    App, Pacing,
    model::{
        Artwork, ImportFile, ImportScan, ListedTrack, Loudness, Recording, ReleaseInfo,
        RemotePlaylist, RemoteSong, Snapshot, State,
    },
    ports::{Acquirer, Error, Events, LibraryFiles, PlaylistTarget, Result, StateLock, Store},
};
use music_sync_core::{Kind, Metadata};

pub(crate) const A: &str = "aaaaaaaaaaa";

pub(crate) const B: &str = "bbbbbbbbbbb";

pub(crate) const C: &str = "ccccccccccc";

pub(crate) const D: &str = "ddddddddddd";

#[derive(Default)]
pub(crate) struct InMemory(pub(crate) Mutex<State>);

pub(crate) struct SingleThreaded;

impl StateLock for SingleThreaded {}

impl Store for InMemory {
    fn lock(&self) -> Result<Box<dyn StateLock>> {
        Ok(Box::new(SingleThreaded))
    }

    fn job_lock(&self) -> Result<Box<dyn StateLock>> {
        Ok(Box::new(SingleThreaded))
    }

    fn load(&self) -> Result<State> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, state: &State) -> Result<()> {
        self.0.lock().unwrap().clone_from(state);
        Ok(())
    }
}

/// Reconciliation never touches import folders or moves the library.
pub(crate) struct NoFiles;

impl LibraryFiles for NoFiles {
    fn root(&self) -> PathBuf {
        PathBuf::from("/fixture-library")
    }
    fn scan(&self, _: &Path) -> Result<ImportScan> {
        unreachable!("reconciliation does not import")
    }
    fn fingerprint(&self, _: &Path) -> Result<Vec<u32>> {
        unreachable!("reconciliation does not import")
    }
    fn import(&self, _: &ImportFile, _: &str, _: &Metadata) -> Result<String> {
        unreachable!("reconciliation does not import")
    }
    fn prepare_root(&self, _: &Path) -> Result<PathBuf> {
        unreachable!("reconciliation does not move the library")
    }
    fn copy_to(&self, _: &Path, _: &str) -> Result<()> {
        unreachable!("reconciliation does not move the library")
    }
    fn switch_root(&self, _: &Path) -> Result<()> {
        unreachable!("reconciliation does not move the library")
    }
    fn remove_from(&self, _: &Path, path: &str) -> Result<()> {
        // Only a download whose audio the library already held is removed.
        REMOVED.lock().unwrap().push(path.into());
        Ok(())
    }
}

pub(crate) static REMOVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) struct IgnoreEvents;

impl Events for IgnoreEvents {
    fn progress(&self, _: &music_sync_app::model::Job) {}
    fn note(&self, _: &str) {}
}

#[derive(Default)]
pub(crate) struct Library {
    pub(super) snapshots: Mutex<BTreeMap<String, Snapshot>>,
    pub(super) inspected: Mutex<BTreeMap<String, Result<Recording>>>,
    pub(super) downloaded: Mutex<Vec<String>>,
    pub(super) download_failures: Mutex<BTreeMap<String, Error>>,
    pub(super) artwork_calls: Mutex<Vec<(String, bool, bool)>>,
    pub(super) thumbnail_only: Mutex<BTreeSet<String>>,
    pub(super) artwork_failures: Mutex<BTreeSet<String>>,
    pub(super) collection_calls: Mutex<Vec<String>>,
    pub(super) collection_down: Mutex<bool>,
    pub(super) title_tracks: Mutex<BTreeSet<String>>,
    pub(super) lyrics_calls: Mutex<Vec<String>>,
    pub(super) lyrics_down: Mutex<bool>,
    pub(super) retagged: Mutex<Vec<(String, Option<String>)>>,
    /// Song search results; without them the fake has no song search, like Deezer-less setups.
    pub(super) songs: Mutex<Option<Vec<Recording>>>,
    pub(super) video_searches: Mutex<Vec<String>>,
    /// The audio fingerprint a download of each video yields; none by default.
    pub(super) prints: Mutex<BTreeMap<String, Vec<u32>>>,
    /// Whether playlists and videos are read from a web API first, and what it was asked.
    pub(super) browses: Mutex<bool>,
    pub(super) browse_calls: Mutex<Vec<String>>,
    pub(super) browse_failures: Mutex<BTreeMap<String, Error>>,
    pub(super) inspect_calls: Mutex<Vec<String>>,
    /// Whether a download reuses the inspection before it, as the yt-dlp adapter's does.
    pub(super) reuses_inspection: Mutex<bool>,
    /// What the owner does while the next download runs.
    pub(super) during_download: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Covers the owner chose for sources, and the images embedded in library files.
    pub(super) own_covers: Mutex<BTreeMap<u64, Vec<u8>>>,
    /// Playlist covers cached from YouTube, by source, with the address they came from.
    pub(super) youtube_covers: Mutex<BTreeMap<u64, String>>,
    pub(super) embedded: Mutex<Vec<(String, Vec<u8>)>>,
    /// Lyrics YouTube Music has per video, and the videos it was asked for.
    pub(super) video_lyrics: Mutex<BTreeMap<String, Result<Option<String>>>>,
    pub(super) video_lyrics_calls: Mutex<Vec<String>>,
    /// Whether files are measured, each file's loudness, the files whose format takes no
    /// tags, and the files tagged.
    pub(super) measures: Mutex<bool>,
    pub(super) loudness: Mutex<BTreeMap<String, Result<Option<Loudness>>>>,
    pub(super) untaggable: Mutex<BTreeSet<String>>,
    pub(super) gain_written: Mutex<Vec<String>>,
}

impl Library {
    pub(crate) fn set_playlist(&self, id: &str, members: &[&str], complete: bool) {
        let tracks = members
            .iter()
            .map(|track| ListedTrack {
                occurrence_id: None,
                video_id: Some((*track).to_owned()),
                title: Some(format!("Track {track}")),
                channel: None,
                duration_secs: None,
            })
            .collect();
        self.snapshots.lock().unwrap().insert(
            id.into(),
            Snapshot {
                title: "Synthetic playlist".into(),
                cover: None,
                complete,
                hidden_unavailable: 0,
                tracks,
            },
        );
    }
}

impl Library {
    /// Gives a playlist on YouTube a cover image at `url`.
    pub(crate) fn set_playlist_cover(&self, id: &str, url: &str) {
        self.snapshots.lock().unwrap().get_mut(id).unwrap().cover = Some(url.into());
    }

    pub(crate) fn hide_unavailable(&self, id: &str, hidden: usize) {
        self.snapshots
            .lock()
            .unwrap()
            .get_mut(id)
            .unwrap()
            .hidden_unavailable = hidden;
    }
}

impl Acquirer for Library {
    fn playlist(&self, id: &str) -> Result<Snapshot> {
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
            .unwrap_or_else(|| Ok(released(id, id)))
    }

    fn searches_songs(&self) -> bool {
        self.songs.lock().unwrap().is_some()
    }

    fn search_songs(&self, _: &str) -> Result<Vec<Recording>> {
        Ok(self.songs.lock().unwrap().clone().unwrap_or_default())
    }

    fn search(&self, query: &str) -> Result<Vec<Recording>> {
        self.video_searches
            .lock()
            .unwrap()
            .push(query.trim().into());
        // Like a real search, a hit carries the searched title; the "example song" fixture
        // keeps a plain and a remix version side by side.
        if query.contains("An example song") {
            return Ok(vec![
                released(B, "An example song"),
                released(C, "An example song (Test Remix)"),
            ]);
        }
        Ok(vec![released(B, query.trim())])
    }

    fn browses(&self) -> bool {
        *self.browses.lock().unwrap()
    }

    fn browse_playlist(&self, id: &str) -> Result<Snapshot> {
        self.browse_calls.lock().unwrap().push(id.into());
        if let Some(error) = self.browse_failures.lock().unwrap().get(id) {
            return Err(*error);
        }
        self.playlist(id)
    }

    fn browse_track(&self, id: &str) -> Result<Recording> {
        self.browse_calls.lock().unwrap().push(id.into());
        if let Some(error) = self.browse_failures.lock().unwrap().get(id) {
            return Err(*error);
        }
        Ok(released(id, id))
    }

    fn reuses_inspection(&self, _: &str) -> bool {
        *self.reuses_inspection.lock().unwrap()
    }

    fn acquire(&self, recording: &Recording) -> Result<(String, Vec<u32>)> {
        if let Some(error) = self.download_failures.lock().unwrap().get(&recording.id) {
            return Err(*error);
        }
        self.downloaded.lock().unwrap().push(recording.id.clone());
        let owner = self.during_download.lock().unwrap().take();
        if let Some(owner) = owner {
            owner();
        }
        let print = self
            .prints
            .lock()
            .unwrap()
            .get(&recording.id)
            .cloned()
            .unwrap_or_default();
        Ok((path_for(&recording.id), print))
    }

    fn present(&self, path: &str) -> bool {
        self.downloaded
            .lock()
            .unwrap()
            .iter()
            .any(|id| path_for(id) == path)
    }

    fn retag(&self, path: &str, _: &str, metadata: &Metadata) -> Result<()> {
        self.retagged
            .lock()
            .unwrap()
            .push((path.into(), metadata.album.clone()));
        Ok(())
    }
    fn knows_releases(&self) -> bool {
        true
    }
    fn release(&self, metadata: &Metadata) -> Result<ReleaseInfo> {
        self.collection_calls
            .lock()
            .unwrap()
            .push(metadata.title.clone());
        if *self.collection_down.lock().unwrap() {
            return Err(Error::Temporary);
        }
        let title_track = self.title_tracks.lock().unwrap().contains(&metadata.title);
        Ok(match metadata.title.as_str() {
            "To the Hellfire" if !title_track => ReleaseInfo {
                album: Some("...And I Return To Nothingness - EP".into()),
                genre: Some("Metal".into()),
            },
            "Loose video" => ReleaseInfo {
                album: Some("Found album".into()),
                genre: Some("Electro".into()),
            },
            _ => ReleaseInfo::default(),
        })
    }
    fn finds_lyrics(&self) -> bool {
        true
    }
    fn lyrics(&self, metadata: &Metadata) -> Result<Option<String>> {
        self.lyrics_calls
            .lock()
            .unwrap()
            .push(metadata.title.clone());
        if *self.lyrics_down.lock().unwrap() {
            return Err(Error::Temporary);
        }
        Ok((metadata.title == "Sung song").then(|| "[00:01.00] La la".to_owned()))
    }
    fn video_lyrics(&self, id: &str) -> Result<Option<String>> {
        self.video_lyrics_calls.lock().unwrap().push(id.into());
        self.video_lyrics
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .unwrap_or(Ok(None))
    }
    fn measures_loudness(&self) -> bool {
        *self.measures.lock().unwrap()
    }
    fn measure_loudness(&self, path: &str) -> Result<Option<Loudness>> {
        self.loudness
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(Ok(Some(Loudness {
                integrated: -9.0,
                true_peak: 0.5,
            })))
    }
    fn write_loudness(&self, path: &str, _: Loudness) -> Result<bool> {
        if self.untaggable.lock().unwrap().contains(path) {
            return Ok(false);
        }
        self.gain_written.lock().unwrap().push(path.into());
        Ok(true)
    }
    fn embed_artwork(&self, path: &str, recording: &Recording, upgrade: bool) -> Result<Artwork> {
        self.artwork_calls
            .lock()
            .unwrap()
            .push((path.into(), recording.album_audio, upgrade));
        if self
            .artwork_failures
            .lock()
            .unwrap()
            .contains(&recording.id)
        {
            return Err(Error::Temporary);
        }
        if self.thumbnail_only.lock().unwrap().contains(&recording.id) {
            return Ok(Artwork::Thumbnail);
        }
        Ok(if recording.album_audio {
            Artwork::Youtube
        } else {
            Artwork::Deezer
        })
    }
    fn cache_cover(&self, source_id: u64, url: &str) -> Result<()> {
        self.youtube_covers
            .lock()
            .unwrap()
            .insert(source_id, url.into());
        Ok(())
    }
    fn cover(&self, source_id: u64) -> Result<Vec<u8>> {
        self.youtube_covers
            .lock()
            .unwrap()
            .get(&source_id)
            .map(|url| format!("image from {url}").into_bytes())
            .ok_or(Error::NotFound)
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
    fn embed_own_cover(&self, path: &str, image: &[u8]) -> Result<()> {
        self.embedded
            .lock()
            .unwrap()
            .push((path.into(), image.to_vec()));
        Ok(())
    }
}

pub(crate) fn released(id: &str, title: &str) -> Recording {
    Recording {
        id: id.into(),
        album_audio: true,
        metadata: Metadata {
            title: title.into(),
            artist: Some("Fixture artist".into()),
            album: Some("Fixture album".into()),
            ..Metadata::default()
        },
    }
}

pub(crate) fn path_for(id: &str) -> String {
    format!("fixture/{id}.opus")
}

pub(crate) fn indexed_id(id: &str) -> String {
    format!("nav-{id}")
}

#[derive(Default)]
pub(crate) struct FixtureTarget {
    pub(super) available: Mutex<BTreeSet<String>>,
    pub(super) current: Mutex<Option<Vec<String>>>,
    pub(super) writes: Mutex<Vec<Vec<String>>>,
    /// Whether the playlist shows a cover set in Navidrome; unknown by default.
    pub(super) custom_cover: Mutex<Option<bool>>,
    pub(super) covers: Mutex<Vec<Vec<u8>>>,
}

impl PlaylistTarget for FixtureTarget {
    fn get(&self, id: &str) -> Result<RemotePlaylist> {
        let current = self.current.lock().unwrap();
        let songs = current
            .as_ref()
            .ok_or(Error::NotFound)?
            .iter()
            .map(|id| RemoteSong {
                id: id.clone(),
                title: format!("Synthetic media {id}"),
            })
            .collect();
        Ok(RemotePlaylist {
            id: id.into(),
            songs,
            has_custom_cover: *self.custom_cover.lock().unwrap(),
        })
    }

    fn find_created(&self, _: &str) -> Result<Option<String>> {
        Ok(self
            .current
            .lock()
            .unwrap()
            .as_ref()
            .map(|_| "one-playlist".into()))
    }

    fn create(&self, _: &str, _: &str) -> Result<String> {
        let mut current = self.current.lock().unwrap();
        assert!(current.is_none(), "playlist creation is idempotent");
        *current = Some(Vec::new());
        Ok("one-playlist".into())
    }

    fn resolve(&self, paths: &[String]) -> Result<BTreeMap<String, String>> {
        let available = self.available.lock().unwrap();
        paths
            .iter()
            .map(|path| {
                let id = path
                    .strip_prefix("fixture/")
                    .unwrap()
                    .strip_suffix(".opus")
                    .unwrap();
                if !available.contains(id) {
                    return Err(Error::WaitingForIndex);
                }
                Ok((path.clone(), indexed_id(id)))
            })
            .collect()
    }

    fn replace(&self, _: &str, previously_read: &[String], songs: &[String]) -> Result<()> {
        let mut current = self.current.lock().unwrap();
        if current.as_deref() != Some(previously_read) {
            return Err(Error::NavidromeConflict);
        }
        self.writes.lock().unwrap().push(songs.to_vec());
        *current = Some(songs.to_vec());
        Ok(())
    }

    fn upload_cover(&self, _: &str, bytes: Vec<u8>) -> Result<()> {
        self.covers.lock().unwrap().push(bytes);
        *self.custom_cover.lock().unwrap() = Some(true);
        Ok(())
    }
}

pub(crate) fn app(library: Arc<Library>, target: Option<Arc<dyn PlaylistTarget>>) -> App {
    app_with(Arc::new(InMemory::default()), library, target)
}

/// An app on `store`, so a test can change the state between syncs.
pub(crate) fn app_with(
    store: Arc<InMemory>,
    library: Arc<Library>,
    target: Option<Arc<dyn PlaylistTarget>>,
) -> App {
    App::new(
        store,
        library,
        Arc::new(NoFiles),
        target,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    )
}

pub(crate) fn subscribe(app: &App, id: &str) -> u64 {
    app.add_source(
        Kind::Playlist,
        &format!("https://music.youtube.com/playlist?list={id}"),
        None,
    )
    .unwrap()
    .id
}

#[derive(Default)]
pub(crate) struct RecordEvents(pub(crate) Mutex<Vec<(usize, String)>>, Mutex<Vec<String>>);

impl Events for RecordEvents {
    fn note(&self, text: &str) {
        self.1.lock().unwrap().push(text.to_owned());
    }

    fn progress(&self, job: &music_sync_app::model::Job) {
        self.0
            .lock()
            .unwrap()
            .push((job.current, job.message.clone()));
    }
}

/// A song search hit: the catalogue's flat result names only the song.
pub(crate) fn song_hit(id: &str, title: &str) -> Recording {
    Recording {
        id: id.into(),
        album_audio: false,
        metadata: Metadata {
            title: title.into(),
            ..Metadata::default()
        },
    }
}
