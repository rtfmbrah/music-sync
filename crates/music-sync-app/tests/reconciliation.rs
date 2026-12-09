use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use music_sync_app::{
    App, Pacing,
    model::{
        Artwork, Asset, Candidate, CandidateStatus, EditEntry, ImportFile, ImportScan, ListedTrack,
        Recording, ReleaseInfo, RemotePlaylist, RemoteSong, Snapshot, State, UnavailableTrack,
    },
    ports::{Acquirer, Error, Events, LibraryFiles, PlaylistTarget, Result, StateLock, Store},
};
use music_sync_core::{Kind, Metadata};

const A: &str = "aaaaaaaaaaa";
const B: &str = "bbbbbbbbbbb";
const C: &str = "ccccccccccc";
const D: &str = "ddddddddddd";

#[derive(Default)]
struct InMemory(Mutex<State>);

struct SingleThreaded;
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
struct NoFiles;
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

static REMOVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct IgnoreEvents;
impl Events for IgnoreEvents {
    fn progress(&self, _: &music_sync_app::model::Job) {}
}

#[derive(Default)]
struct Library {
    snapshots: Mutex<BTreeMap<String, Snapshot>>,
    inspected: Mutex<BTreeMap<String, Result<Recording>>>,
    downloaded: Mutex<Vec<String>>,
    download_failures: Mutex<BTreeMap<String, Error>>,
    artwork_calls: Mutex<Vec<(String, bool, bool)>>,
    thumbnail_only: Mutex<BTreeSet<String>>,
    artwork_failures: Mutex<BTreeSet<String>>,
    collection_calls: Mutex<Vec<String>>,
    collection_down: Mutex<bool>,
    title_tracks: Mutex<BTreeSet<String>>,
    lyrics_calls: Mutex<Vec<String>>,
    lyrics_down: Mutex<bool>,
    retagged: Mutex<Vec<(String, Option<String>)>>,
    /// Song search results; without them the fake has no song search, like Deezer-less setups.
    songs: Mutex<Option<Vec<Recording>>>,
    video_searches: Mutex<Vec<String>>,
    /// The audio fingerprint a download of each video yields; none by default.
    prints: Mutex<BTreeMap<String, Vec<u32>>>,
    /// What the owner does while the next download runs.
    during_download: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Library {
    fn set_playlist(&self, id: &str, members: &[&str], complete: bool) {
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
    fn hide_unavailable(&self, id: &str, hidden: usize) {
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
    fn cache_cover(&self, _: u64, _: &str) -> Result<()> {
        unreachable!("synthetic snapshot has no cover")
    }
    fn cover(&self, _: u64) -> Result<Vec<u8>> {
        unreachable!("synthetic snapshot has no cover")
    }
}

fn released(id: &str, title: &str) -> Recording {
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

fn path_for(id: &str) -> String {
    format!("fixture/{id}.opus")
}
fn indexed_id(id: &str) -> String {
    format!("nav-{id}")
}

#[derive(Default)]
struct FixtureTarget {
    available: Mutex<BTreeSet<String>>,
    current: Mutex<Option<Vec<String>>>,
    writes: Mutex<Vec<Vec<String>>>,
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
            has_custom_cover: None,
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

    fn upload_cover(&self, _: &str, _: Vec<u8>) -> Result<()> {
        unreachable!("synthetic snapshot has no cover")
    }
}

fn app(library: Arc<Library>, target: Option<Arc<dyn PlaylistTarget>>) -> App {
    App::new(
        Arc::new(InMemory::default()),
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

fn subscribe(app: &App, id: &str) -> u64 {
    app.add_source(
        Kind::Playlist,
        &format!("https://music.youtube.com/playlist?list={id}"),
        None,
    )
    .unwrap()
    .id
}

#[test]
fn multiple_sources_reuse_assets_and_preserve_duplicate_occurrences() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A, B, A], true);
    media.set_playlist("PLsecond", &[A, D], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 3);
    assert_eq!(state.sources[&second].effective.len(), 2);
    let first_entries = &state.sources[&first].effective;
    assert_ne!(first_entries[0].id, first_entries[2].id);
    assert_eq!(first_entries[0].track_id, first_entries[2].track_id);
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B, D]);

    media.set_playlist("PLfirst", &[A, A], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 2);
    assert!(state.assets.contains_key(B));
    assert_eq!(media.downloaded.lock().unwrap().len(), 3);
}

#[derive(Default)]
struct RecordEvents(Mutex<Vec<(usize, String)>>);
impl Events for RecordEvents {
    fn progress(&self, job: &music_sync_app::model::Job) {
        self.0
            .lock()
            .unwrap()
            .push((job.current, job.message.clone()));
    }
}

#[test]
fn a_finished_source_is_reported_as_synced_not_as_checked_again() {
    let media = Arc::new(Library::default());
    let events = Arc::new(RecordEvents::default());
    let app = App::new(
        Arc::new(InMemory::default()),
        media.clone(),
        Arc::new(NoFiles),
        None,
        events.clone(),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A], true);
    media.set_playlist("PLsecond", &[B], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let messages = events.0.lock().unwrap();
    for (_id, playlist) in [(first, "PLfirst"), (second, "PLsecond")] {
        let checking = format!("Checking {playlist}");
        let checked: Vec<_> = messages
            .iter()
            .filter(|(_, message)| *message == checking)
            .collect();
        assert_eq!(checked.len(), 1, "{messages:?}");
        assert!(
            messages
                .iter()
                .any(|(current, message)| *message == "Synthetic playlist synced"
                    && *current > checked[0].0),
            "{messages:?}"
        );
    }
}

#[test]
fn edits_made_during_a_download_survive_the_sync() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    let second = subscribe(&app, "PLsecond");
    media.set_playlist("PLfirst", &[A], true);
    media.set_playlist("PLsecond", &[C, D], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");

    media.set_playlist("PLfirst", &[A, B], true);
    let owner = app.clone();
    *media.during_download.lock().unwrap() = Some(Box::new(move || {
        owner
            .edit_playlist(second, vec![D.into(), C.into()])
            .unwrap();
        owner.edit_playlist(first, vec![B.into()]).unwrap();
        owner
            .edit_metadata(
                A,
                music_sync_core::MetadataEdit {
                    title: Some("Named by the owner".into()),
                    ..music_sync_core::MetadataEdit::default()
                },
            )
            .unwrap();
    }));
    assert_eq!(app.sync(None).unwrap().status, "complete");
    assert!(media.during_download.lock().unwrap().is_none());

    let state = app.snapshot().unwrap();
    let tracks = |id: u64| {
        state.sources[&id]
            .effective
            .iter()
            .map(|entry| entry.track_id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(tracks(first), [B]);
    assert_eq!(tracks(second), [D, C]);
    let title = state.assets[A]
        .edits
        .as_ref()
        .and_then(|edit| edit.title.as_deref());
    assert_eq!(title, Some("Named by the owner"));
    assert!(state.assets.contains_key(B));
}

#[test]
fn client_edits_are_rebased_without_overwriting_partial_source_or_stale_index() {
    let media = Arc::new(Library::default());
    let target = Arc::new(FixtureTarget::default());
    let app = app(media.clone(), Some(target.clone()));
    let source = subscribe(&app, "PLindex");
    media.set_playlist("PLindex", &[A, B], true);

    assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
    assert!(target.current.lock().unwrap().is_none());
    target
        .available
        .lock()
        .unwrap()
        .extend([A.to_owned(), B.to_owned()]);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(
        *target.current.lock().unwrap(),
        Some(vec![indexed_id(A), indexed_id(B)])
    );

    let local = "local-track-in-navidrome".to_owned();
    *target.current.lock().unwrap() = Some(vec![indexed_id(A), local.clone()]);
    media.set_playlist("PLindex", &[A, B, D], true);
    target.available.lock().unwrap().insert(D.to_owned());
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let merged = Some(vec![indexed_id(A), local, indexed_id(D)]);
    assert_eq!(*target.current.lock().unwrap(), merged);

    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    media.set_playlist("PLindex", &[A], false);
    assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
    assert_eq!(*target.current.lock().unwrap(), merged);
    assert_eq!(target.writes.lock().unwrap().len(), 2);
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B, D]);
}

#[test]
fn unavailable_remix_needs_approval_and_never_uses_the_plain_version() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let app = app(media.clone(), None);
    let source = app
        .add_source(
            Kind::Track,
            &format!("https://youtu.be/{A}"),
            Some("An example song (Test Remix)".into()),
        )
        .unwrap()
        .id;
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates.len(), 1);
    assert_eq!(state.candidates[0].track_id, C);
    // The review groups the suggestion under the missing track and the source that holds it.
    let review = app.review().unwrap();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].track_id, A);
    assert_eq!(review[0].sources, [source]);
    assert_eq!(review[0].candidates[0].track_id, C);
    assert!(media.downloaded.lock().unwrap().is_empty());
    app.candidate_action(state.candidates[0].id, true).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(
        app.snapshot().unwrap().aliases.get(A).map(String::as_str),
        Some(C)
    );
    assert_eq!(*media.downloaded.lock().unwrap(), vec![C]);
}

#[test]
fn exact_occurrence_ids_allow_precise_duplicate_edits_and_reject_stale_views() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let source = subscribe(&app, "PLduplicates");
    media.set_playlist("PLduplicates", &[A, B, A], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    let playlist = &state.sources[&source];
    let first = &playlist.effective[0];
    let last = &playlist.effective[2];
    let changes = playlist.effective[1..]
        .iter()
        .map(|entry| EditEntry {
            id: Some(entry.id.clone()),
            track_id: entry.track_id.clone(),
        })
        .collect::<Vec<_>>();
    app.edit_playlist_exact(source, playlist.revision, changes)
        .unwrap();
    assert_eq!(
        app.reset_playlist(source, Some(playlist.revision)),
        Err(Error::Conflict)
    );

    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let updated = app.snapshot().unwrap();
    let playlist = &updated.sources[&source];
    assert_eq!(
        playlist
            .effective
            .iter()
            .map(|entry| entry.track_id.as_str())
            .collect::<Vec<_>>(),
        vec![B, A]
    );
    assert!(!playlist.effective.iter().any(|entry| entry.id == first.id));
    assert_eq!(playlist.effective[1].id, last.id);
    assert_eq!(
        app.edit_playlist_exact(
            source,
            playlist.revision,
            vec![EditEntry {
                id: Some(last.id.clone()),
                track_id: D.to_owned()
            }]
        ),
        Err(Error::Invalid)
    );
    assert_eq!(*media.downloaded.lock().unwrap(), vec![A, B]);
}

#[test]
fn an_unavailable_track_does_not_block_other_indexed_tracks() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(B.to_owned(), Err(Error::Unavailable));
    let navidrome = Arc::new(FixtureTarget::default());
    navidrome.available.lock().unwrap().insert(A.to_owned());
    let app = app(media.clone(), Some(navidrome.clone()));
    let source = subscribe(&app, "PLmixed");
    media.set_playlist("PLmixed", &[A, B], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    assert_eq!(
        navidrome.current.lock().unwrap().as_ref().unwrap(),
        &vec![indexed_id(A)]
    );
    assert_eq!(app.snapshot().unwrap().sources[&source].effective.len(), 2);
}

#[test]
fn an_unavailable_download_is_reviewable_and_sync_moves_to_next_source() {
    let media = Arc::new(Library::default());
    media
        .download_failures
        .lock()
        .unwrap()
        .insert(A.to_owned(), Error::Unavailable);
    let app = app(media.clone(), None);
    let first = subscribe(&app, "PLfirst");
    subscribe(&app, "PLlater");
    media.set_playlist("PLfirst", &[A, B], true);
    media.set_playlist("PLlater", &[C], true);
    let job = app.sync(None).unwrap();
    assert_eq!((job.status.as_str(), job.current), ("unavailable", 2));
    assert_eq!(*media.downloaded.lock().unwrap(), vec![B, C]);
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&first].effective.len(), 2);
    assert!(
        state
            .candidates
            .iter()
            .any(|candidate| candidate.source_track_id == A)
    );
}

#[test]
fn verification_pauses_and_persists_cooldown() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Verification));
    let app = app(media.clone(), None);
    subscribe(&app, "PLchallenge");
    subscribe(&app, "PLlater");
    media.set_playlist("PLchallenge", &[A], true);
    media.set_playlist("PLlater", &[B], true);
    let job = app.sync(None).unwrap();
    assert_eq!((job.status.as_str(), job.current), ("cooldown", 0));
    assert!(job.message.contains("bot verification"));
    assert!(app.snapshot().unwrap().cooldown_until > 0);
    let retry = app.sync(None).unwrap();
    assert!(retry.message.contains("YouTube asked to wait"));
    assert!(media.downloaded.lock().unwrap().is_empty());
}

#[test]
fn approved_replacement_reuses_a_cached_asset_and_maps_its_song() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let navidrome = Arc::new(FixtureTarget::default());
    navidrome.available.lock().unwrap().insert(B.to_owned());
    let app = app(media.clone(), Some(navidrome.clone()));
    let track = app
        .add_source(Kind::Track, &format!("https://youtu.be/{B}"), None)
        .unwrap();
    assert_eq!(app.sync(Some(track.id)).unwrap().status, "complete");
    let source = subscribe(&app, "PLreusecandidate");
    media.set_playlist("PLreusecandidate", &[A], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "unavailable");
    let available = app.snapshot().unwrap();
    let selected = available
        .candidates
        .iter()
        .find(|candidate| candidate.track_id == B)
        .unwrap()
        .id;
    app.candidate_action(selected, true).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    assert_eq!(*media.downloaded.lock().unwrap(), vec![B]);
    assert_eq!(
        navidrome.current.lock().unwrap().as_ref().unwrap(),
        &vec![indexed_id(B)]
    );
}

#[test]
fn suspicious_empty_stays_blocked_until_operator_accepts_and_source_confirms() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let source = subscribe(&app, "PLshrinks");
    media.set_playlist("PLshrinks", &[A, B], true);
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    media.set_playlist("PLshrinks", &[], true);
    for _ in 0..2 {
        assert_eq!(app.sync(Some(source)).unwrap().status, "partial");
        assert_eq!(app.snapshot().unwrap().sources[&source].effective.len(), 2);
    }
    let revision = app.snapshot().unwrap().sources[&source].revision;
    assert_eq!(
        app.accept_snapshot(source, Some(revision.saturating_sub(1))),
        Err(Error::Conflict)
    );
    app.accept_snapshot(source, Some(revision)).unwrap();
    assert_eq!(app.sync(Some(source)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert!(state.sources[&source].effective.is_empty());
    assert_eq!(state.assets.len(), 2);
}

#[test]
fn schedule_claims_one_overdue_run_and_clearing_retains_other_state() {
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    assert!(!app.schedule(3600).unwrap().enabled);
    assert!(matches!(app.set_schedule(true, 59), Err(Error::Invalid)));
    assert!(matches!(
        app.set_schedule(true, 2_592_001),
        Err(Error::Invalid)
    ));
    app.set_schedule(true, 60).unwrap();
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 42;
        state.schedule.as_mut().unwrap().next_run_at = Some("2000-01-01T00:00:00+00:00".into());
    }
    assert!(app.run_scheduled_if_due().unwrap().is_some());
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    let next_id = app.snapshot().unwrap().next_id;
    app.clear_jobs().unwrap();
    let state = app.snapshot().unwrap();
    assert!(state.jobs.is_empty());
    assert_eq!(state.next_id, next_id);
    assert_eq!(state.cooldown_until, 42);
    assert!(state.schedule.unwrap().enabled);
    app.set_schedule(false, 60).unwrap();
    assert!(app.run_scheduled_if_due().unwrap().is_none());
}

#[test]
fn clear_jobs_keeps_running_records() {
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    app.sync(None).unwrap();
    let mut running = app.snapshot().unwrap().jobs[0].clone();
    running.status = "running".into();
    store.0.lock().unwrap().jobs.push(running);
    app.clear_jobs().unwrap();
    assert_eq!(app.snapshot().unwrap().jobs.len(), 1);
    assert_eq!(app.snapshot().unwrap().jobs[0].status, "running");
}

#[test]
fn schedule_poll_avoids_lock_until_due_and_claim_is_saved_with_job() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Default)]
    struct ObservedStore {
        state: Mutex<State>,
        locks: AtomicUsize,
        saves: Mutex<Vec<State>>,
    }
    impl Store for ObservedStore {
        fn lock(&self) -> Result<Box<dyn StateLock>> {
            self.locks.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(SingleThreaded))
        }
        fn job_lock(&self) -> Result<Box<dyn StateLock>> {
            self.locks.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(SingleThreaded))
        }
        fn load(&self) -> Result<State> {
            Ok(self.state.lock().unwrap().clone())
        }
        fn save(&self, state: &State) -> Result<()> {
            self.saves.lock().unwrap().push(state.clone());
            *self.state.lock().unwrap() = state.clone();
            Ok(())
        }
    }
    let store = Arc::new(ObservedStore::default());
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    assert_eq!(store.locks.load(Ordering::SeqCst), 0);
    app.set_schedule(true, 60).unwrap();
    let count = store.locks.load(Ordering::SeqCst);
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    assert_eq!(store.locks.load(Ordering::SeqCst), count);
    store
        .state
        .lock()
        .unwrap()
        .schedule
        .as_mut()
        .unwrap()
        .next_run_at = Some("2000-01-01T00:00:00Z".into());
    store.saves.lock().unwrap().clear();
    app.run_scheduled_if_due().unwrap().unwrap();
    let saves = store.saves.lock().unwrap();
    assert_eq!(saves[0].jobs.len(), 1);
    assert_eq!(saves[0].jobs[0].status, "running");
    assert_ne!(
        saves[0].schedule.as_ref().unwrap().next_run_at.as_deref(),
        Some("2000-01-01T00:00:00Z")
    );
}

#[test]
fn approving_candidate_dismisses_other_choices_for_same_source() {
    use music_sync_app::model::{Candidate, CandidateStatus};
    let store = Arc::new(InMemory::default());
    let candidate = |id, source: &str, track: &str, status| Candidate {
        id,
        source_track_id: source.into(),
        track_id: track.into(),
        title: "Synthetic".into(),
        artist: None,
        reason: "Synthetic".into(),
        status,
        duration_secs: None,
        original_duration_secs: None,
    };
    {
        let mut state = store.0.lock().unwrap();
        state.candidates = vec![
            candidate(1, A, B, CandidateStatus::Approved),
            candidate(2, A, C, CandidateStatus::Pending),
            candidate(3, D, B, CandidateStatus::Pending),
        ];
        state.aliases.insert(A.into(), B.into());
    }
    let app = App::new(
        store.clone(),
        Arc::new(Library::default()),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    app.candidate_action(2, true).unwrap();
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates[0].status, CandidateStatus::Dismissed);
    assert_eq!(state.candidates[1].status, CandidateStatus::Approved);
    assert_eq!(state.candidates[2].status, CandidateStatus::Pending);
    assert_eq!(state.aliases.get(A).map(String::as_str), Some(B));
    app.candidate_action(1, true).unwrap();
    let state = app.snapshot().unwrap();
    assert_eq!(state.candidates[0].status, CandidateStatus::Approved);
    assert_eq!(state.candidates[1].status, CandidateStatus::Dismissed);
    assert_eq!(state.candidates[2].status, CandidateStatus::Pending);
    app.candidate_action(1, false).unwrap();
    assert!(!app.snapshot().unwrap().aliases.contains_key(A));
}

#[test]
fn budget_pause_resumes_after_restart_and_rotates_sources() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 4,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let first = subscribe(&app, "PLbudgetfirst");
    let second = subscribe(&app, "PLbudgetsecond");
    media.set_playlist("PLbudgetfirst", &[A, B], true);
    media.set_playlist("PLbudgetsecond", &[C], true);
    let paused = app.sync(None).unwrap();
    assert!(
        paused
            .message
            .contains("the hourly YouTube budget is used up")
    );
    assert!(paused.message.contains("Continues at"));
    let state = app.snapshot().unwrap();
    assert_eq!(state.cooldown_until, 0);
    assert_eq!(state.next_sync_source, Some(second));
    let already_blocked = app.sync(None).unwrap();
    assert!(already_blocked.message.contains("budget is used up"));
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
    assert_eq!(
        state.resume_occurrences.get(&first),
        Some(&state.sources[&first].effective[1].id)
    );
    drop(app);
    store.0.lock().unwrap().request_times.clear();
    let restarted = make_app();
    let job = restarted.sync(None).unwrap();
    assert!(job.message.contains("budget is used up"));
    assert!(media.downloaded.lock().unwrap().contains(&C.to_owned()));
    store.0.lock().unwrap().request_times.clear();
    assert_eq!(restarted.sync(Some(first)).unwrap().status, "complete");
    assert!(media.downloaded.lock().unwrap().contains(&B.to_owned()));
    assert!(
        !restarted
            .snapshot()
            .unwrap()
            .resume_occurrences
            .contains_key(&first)
    );
}

#[test]
fn lowered_budget_reports_when_enough_requests_have_expired() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 2,
            cooldown: Duration::from_secs(60),
        },
    );
    subscribe(&app, "PLloweredbudget");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    store.0.lock().unwrap().request_times = vec![now - 100, now - 300, now - 200];
    let expected = chrono::DateTime::from_timestamp((now - 100 + 3600) as i64, 0)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string();
    let job = app.sync(None).unwrap();
    assert!(job.message.contains(&expected), "{}", job.message);
}

#[test]
fn exhausted_between_sources_resumes_with_unstarted_source() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store,
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 3,
            cooldown: Duration::from_secs(60),
        },
    );
    subscribe(&app, "PLexactfirst");
    let second = subscribe(&app, "PLexactsecond");
    media.set_playlist("PLexactfirst", &[A], true);
    media.set_playlist("PLexactsecond", &[B], true);
    assert!(
        app.sync(None)
            .unwrap()
            .message
            .contains("budget is used up")
    );
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
    assert!(
        app.sync(None)
            .unwrap()
            .message
            .contains("budget is used up")
    );
    assert_eq!(app.snapshot().unwrap().next_sync_source, Some(second));
}

#[test]
fn a_resumed_round_skips_the_sources_it_already_finished() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let events = Arc::new(RecordEvents::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        events.clone(),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let first = subscribe(&app, "PLroundone");
    subscribe(&app, "PLroundtwo");
    subscribe(&app, "PLroundthree");
    media.set_playlist("PLroundone", &[A], true);
    media.set_playlist("PLroundtwo", &[B], true);
    media.set_playlist("PLroundthree", &[C], true);
    media
        .download_failures
        .lock()
        .unwrap()
        .insert(B.into(), Error::Throttled);
    assert_eq!(app.sync(None).unwrap().status, "cooldown");
    assert_eq!(app.snapshot().unwrap().round_done, BTreeSet::from([first]));

    media.download_failures.lock().unwrap().clear();
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 0;
        state.continuations[0].retry_at = 0;
    }
    let resumed = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!((resumed.status.as_str(), resumed.total), ("complete", 2));
    assert!(app.snapshot().unwrap().round_done.is_empty());
    let checking = "Checking PLroundone".to_owned();
    let messages = events.0.lock().unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|(_, message)| *message == checking)
            .count(),
        1
    );
}

#[test]
fn large_cooldown_deadline_is_not_formatted_as_a_negative_date() {
    let message = Error::ProviderBackoff(u64::MAX).to_string();
    assert!(message.contains(&u64::MAX.to_string()));
}

#[test]
fn one_off_continuation_survives_restart_and_waits_for_combined_deadlines() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 1,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let id = subscribe(&app, "PLresumeone");
    subscribe(&app, "PLresumetwo");
    media.set_playlist("PLresumeone", &[A], true);
    assert!(
        app.sync(Some(id))
            .unwrap()
            .message
            .contains("budget is used up")
    );
    let pending = app.snapshot().unwrap().continuations;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].source_id, Some(id));
    drop(app);
    let restarted = make_app();
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.continuations[0].retry_at = 0;
        state.cooldown_until = u64::MAX;
        state.request_times.clear();
    }
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    {
        let mut state = store.0.lock().unwrap();
        state.cooldown_until = 0;
        state.request_times.push(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        );
    }
    assert!(restarted.run_scheduled_if_due().unwrap().is_none());
    store.0.lock().unwrap().request_times.clear();
    let job = restarted.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.source_id, Some(id));
    assert!(job.message.contains("budget is used up"));
}

#[test]
fn resumed_ordinary_failure_does_not_create_recurring_retries() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 10,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLmissingresume");
    store
        .0
        .lock()
        .unwrap()
        .continuations
        .push(music_sync_app::model::Continuation {
            source_id: Some(id),
            retry_at: 0,
        });
    let job = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.status, "partial");
    assert!(app.snapshot().unwrap().continuations.is_empty());
    assert!(app.run_scheduled_if_due().unwrap().is_none());
}

#[test]
fn continuation_waits_for_a_batch_and_takes_priority_over_recurring_schedule() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media,
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 4,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLbatchresume");
    app.set_schedule(true, 60).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    {
        let mut state = store.0.lock().unwrap();
        state.request_times = vec![now, now];
        state
            .continuations
            .push(music_sync_app::model::Continuation {
                source_id: Some(id),
                retry_at: 0,
            });
        state.schedule.as_mut().unwrap().next_run_at = Some("2000-01-01T00:00:00+00:00".into());
    }
    assert!(app.run_scheduled_if_due().unwrap().is_none());
    store.0.lock().unwrap().request_times.pop();
    let job = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(job.source_id, Some(id));
    assert!(app.snapshot().unwrap().continuations.is_empty());
    assert!(app.run_scheduled_if_due().unwrap().is_some());
}

#[test]
fn unavailable_track_does_not_spend_budget_again_during_continuation() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let make_app = || {
        App::new(
            store.clone(),
            media.clone(),
            Arc::new(NoFiles),
            None,
            Arc::new(IgnoreEvents),
            Pacing {
                minimum_interval: Duration::ZERO,
                hourly_requests: 4,
                cooldown: Duration::from_secs(60),
            },
        )
    };
    let app = make_app();
    let id = subscribe(&app, "PLunavailresume");
    media.set_playlist("PLunavailresume", &[A, B], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    let paused = app.sync(Some(id)).unwrap();
    assert_eq!((paused.status.as_str(), paused.current), ("cooldown", 0));
    assert!(paused.message.contains("Continues at"));
    assert!(app.snapshot().unwrap().unavailable_during_resume[&id].contains(A));

    drop(app);
    {
        let mut state = store.0.lock().unwrap();
        state.request_times.clear();
        state.continuations[0].retry_at = 0;
    }
    let app = make_app();
    let resumed = app.run_scheduled_if_due().unwrap().unwrap();
    assert_eq!(resumed.status, "unavailable");
    assert_eq!(*media.downloaded.lock().unwrap(), [B]);
    let state = app.snapshot().unwrap();
    assert_eq!(state.request_times.len(), 3);
    assert!(!state.unavailable_during_resume.contains_key(&id));

    store.0.lock().unwrap().request_times.clear();
    media.inspected.lock().unwrap().remove(A);
    // A fresh run leaves the unavailable track alone until its re-check is due.
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    assert_eq!(app.snapshot().unwrap().request_times.len(), 1);
    store
        .0
        .lock()
        .unwrap()
        .unavailable_tracks
        .get_mut(A)
        .unwrap()
        .next_check = 0;
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    assert_eq!(*media.downloaded.lock().unwrap(), [B, A]);
    assert!(app.snapshot().unwrap().unavailable_tracks.is_empty());
}

#[test]
fn hidden_unavailable_entries_are_kept_while_additions_and_reorders_apply() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLhidden");
    media.set_playlist("PLhidden", &[A, B, C], true);
    media.hide_unavailable("PLhidden", 0);
    assert_eq!(app.sync(None).unwrap().status, "complete");

    // B became unavailable and YouTube hides it; C moved to the front and D was added.
    media.set_playlist("PLhidden", &[C, D, A], true);
    media.hide_unavailable("PLhidden", 1);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    let order: Vec<_> = state.sources[&id]
        .upstream
        .iter()
        .map(|entry| entry.track_id.as_str())
        .collect();
    assert_eq!(order, [C, D, A, B]);
    assert!(media.downloaded.lock().unwrap().contains(&D.to_owned()));

    // A complete snapshot without hidden entries is removal evidence again.
    media.set_playlist("PLhidden", &[C, D, A], true);
    assert_eq!(app.sync(None).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.sources[&id].upstream.len(), 3);
    assert!(state.assets.contains_key(B));
}

#[test]
fn unavailable_tracks_are_rechecked_on_a_widening_interval_and_junk_suggestions_go() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLbackoff");
    media.set_playlist("PLbackoff", &[A, B], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let first = app.snapshot().unwrap().unavailable_tracks[A].clone();
    assert_eq!(first.checks, 1);
    let calls = app.snapshot().unwrap().request_times.len();

    // A frequent schedule only reads the playlist while the re-check is not due.
    for _ in 0..3 {
        assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    }
    let state = app.snapshot().unwrap();
    assert_eq!(state.request_times.len(), calls + 3);
    assert_eq!(state.unavailable_tracks[A], first);

    // An older search had kept unrelated videos; they go once the track is checked again.
    {
        let mut state = store.0.lock().unwrap();
        state
            .candidates
            .retain(|candidate| candidate.source_track_id != A);
        for (track, title) in [
            (C, "Why Do Some People Die in Their Sleep?"),
            (D, "Track aaaaaaaaaaa"),
        ] {
            let candidate = state.next_id;
            state.next_id += 1;
            state.candidates.push(Candidate {
                id: candidate,
                source_track_id: A.into(),
                track_id: track.into(),
                title: title.into(),
                artist: None,
                reason: "Candidate based on surviving metadata.".into(),
                status: CandidateStatus::Pending,
                duration_secs: None,
                original_duration_secs: None,
            });
        }
        state.unavailable_tracks.get_mut(A).unwrap().next_check = 0;
    }
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let state = app.snapshot().unwrap();
    let kept: Vec<_> = state
        .candidates
        .iter()
        .filter(|candidate| candidate.source_track_id == A)
        .map(|candidate| candidate.track_id.as_str())
        .collect();
    assert_eq!(kept, [D]);
    assert_eq!(state.unavailable_tracks[A].checks, 2);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let wait = state.unavailable_tracks[A].next_check - now;
    assert!(wait > UnavailableTrack::delay(1) && wait <= UnavailableTrack::delay(2));
    assert_eq!(UnavailableTrack::delay(9), 7 * 24 * 3600);

    // Once everything was dismissed, a due check searches again without repeating a result.
    let pending = |app: &App| -> Vec<(u64, String)> {
        app.snapshot()
            .unwrap()
            .candidates
            .iter()
            .filter(|candidate| {
                candidate.source_track_id == A && candidate.status == CandidateStatus::Pending
            })
            .map(|candidate| (candidate.id, candidate.track_id.clone()))
            .collect()
    };
    let due = || {
        store
            .0
            .lock()
            .unwrap()
            .unavailable_tracks
            .get_mut(A)
            .unwrap()
            .next_check = 0;
    };
    for (candidate, _) in pending(&app) {
        app.candidate_action(candidate, false).unwrap();
    }
    due();
    app.sync(Some(id)).unwrap();
    let offered = pending(&app);
    assert_eq!(
        offered
            .iter()
            .map(|(_, track)| track.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    app.candidate_action(offered[0].0, false).unwrap();
    due();
    let job = app.sync(Some(id)).unwrap();
    assert!(pending(&app).is_empty());
    assert_eq!(job.status, "unavailable");
    assert_eq!(job.message, "Sync complete; unavailable tracks in 1 source");
}

#[test]
fn downloads_get_a_cover_at_once_and_failed_lookups_are_retried_by_a_later_sync() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLcovers");
    media.set_playlist("PLcovers", &[A, B, C], true);
    media.artwork_failures.lock().unwrap().insert(B.into());
    media.thumbnail_only.lock().unwrap().insert(C.into());
    app.sync(Some(id)).unwrap();
    let artwork = |track: &str| store.0.lock().unwrap().assets[track].artwork;
    // A fresh download still knows it is YouTube Music album audio.
    assert_eq!(artwork(A), Some(Artwork::Youtube));
    assert_eq!(artwork(B), None);
    assert_eq!(artwork(C), Some(Artwork::Thumbnail));

    media.artwork_failures.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(artwork(B), Some(Artwork::Deezer));
    app.sync(Some(id)).unwrap();
    // A once; B at download, in the same run's catch-up and once more after the failure.
    // C's thumbnail waits for its re-check.
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [
            (path_for(A), true, false),
            (path_for(B), true, false),
            (path_for(C), true, false),
            (path_for(B), false, false),
            (path_for(B), false, false),
        ]
    );

    // After the re-check interval a release cover may replace the thumbnail.
    media.thumbnail_only.lock().unwrap().clear();
    {
        let mut state = store.0.lock().unwrap();
        let asset = state.assets.get_mut(C).unwrap();
        asset.artwork_checked = asset.artwork_checked.map(|time| time - Artwork::RECHECK);
    }
    app.sync(Some(id)).unwrap();
    assert_eq!(artwork(C), Some(Artwork::Deezer));
    assert_eq!(
        media.artwork_calls.lock().unwrap().last(),
        Some(&(path_for(C), false, true))
    );
}

#[test]
fn a_single_moves_to_its_ep_once_the_catalogue_answers() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let single = |id: &str, title: &str| {
        let mut recording = released(id, title);
        recording.metadata.album = Some(format!("{title} - Single"));
        recording
    };
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Ok(single(A, "To the Hellfire")));
    media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Ok(single(C, "Only a single")));
    let id = subscribe(&app, "PLsingles");
    media.set_playlist("PLsingles", &[A, B, C], true);
    *media.collection_down.lock().unwrap() = true;
    app.sync(Some(id)).unwrap();
    let album = |track: &str| store.0.lock().unwrap().assets[track].metadata.album.clone();
    // The catalogue could not be asked, so the single stays until a later sync.
    assert_eq!(album(A).as_deref(), Some("To the Hellfire - Single"));

    *media.collection_down.lock().unwrap() = false;
    media.artwork_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        album(A).as_deref(),
        Some("...And I Return To Nothingness - EP")
    );
    assert_eq!(album(B).as_deref(), Some("Fixture album"));
    assert_eq!(album(C).as_deref(), Some("Only a single - Single"));
    // Singles, and B for its genre, are looked up only until the catalogue answered; while
    // it is out of reach, a sync stops at the first failed lookup.
    assert_eq!(
        media.collection_calls.lock().unwrap().clone(),
        ["To the Hellfire", "To the Hellfire", B, "Only a single"]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[A].metadata.genre.as_deref(),
        Some("Metal")
    );
    assert_eq!(
        media.retagged.lock().unwrap().clone(),
        [(
            path_for(A),
            Some("...And I Return To Nothingness - EP".to_owned())
        )]
    );
    // The single's cover gives way to the EP's.
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [(path_for(A), false, true)]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[A].artwork,
        Some(Artwork::Deezer)
    );

    // A wrong move is undone by reading the tags again: the stricter catalogue answer now
    // keeps the song as a title track, and the cover follows the restored album.
    media
        .title_tracks
        .lock()
        .unwrap()
        .insert("To the Hellfire".into());
    assert_eq!(app.refresh_tags("local-abc"), Err(Error::Invalid));
    app.refresh_tags(A).unwrap();
    media.artwork_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(album(A).as_deref(), Some("To the Hellfire - Single"));
    assert_eq!(
        media
            .collection_calls
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("To the Hellfire")
    );
    assert_eq!(
        media.artwork_calls.lock().unwrap().clone(),
        [(path_for(A), true, true)]
    );
    assert_eq!(
        media.retagged.lock().unwrap().last(),
        Some(&(path_for(A), Some("To the Hellfire - Single".to_owned())))
    );

    // A stricter rule checks the tracks still on a single again, without asking YouTube.
    store
        .0
        .lock()
        .unwrap()
        .assets
        .get_mut(C)
        .unwrap()
        .release_rule = Asset::RELEASE_RULE - 1;
    media.collection_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        media.collection_calls.lock().unwrap().clone(),
        ["Only a single"]
    );
    assert_eq!(
        store.0.lock().unwrap().assets[C].release_rule,
        Asset::RELEASE_RULE
    );
}

#[test]
fn tracks_without_album_get_their_release_and_lyrics_come_later() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let video = |id: &str, title: &str| {
        let mut recording = released(id, title);
        recording.album_audio = false;
        recording.metadata.album = None;
        recording
    };
    for (id, title) in [(A, "Loose video"), (B, "Sung song"), (C, "Quiet song")] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(id.into(), Ok(video(id, title)));
    }
    let id = subscribe(&app, "PLvideos");
    media.set_playlist("PLvideos", &[A, B, C], true);
    *media.lyrics_down.lock().unwrap() = true;
    app.sync(Some(id)).unwrap();
    let asset = |track: &str| store.0.lock().unwrap().assets[track].clone();
    // The video found its release, genre and the release's cover.
    assert_eq!(asset(A).metadata.album.as_deref(), Some("Found album"));
    assert_eq!(asset(A).metadata.genre.as_deref(), Some("Electro"));
    assert_eq!(
        media.artwork_calls.lock().unwrap().last(),
        Some(&(path_for(A), false, true))
    );
    // An unreleased video keeps no album.
    assert_eq!(asset(C).metadata.album, None);
    // LRCLIB could not be asked: the step stops at the first failure and marks nothing,
    // so the next sync asks again.
    assert_eq!(media.lyrics_calls.lock().unwrap().len(), 1);
    assert!(asset(B).lyrics_checked.is_none());
    // The job records its steps for the activity view: the source, then the library steps.
    let steps = store.0.lock().unwrap().jobs.last().unwrap().steps.clone();
    let outline: Vec<_> = steps
        .iter()
        .map(|step| (step.kind.as_str(), step.outcome.as_str()))
        .collect();
    assert_eq!(outline.first(), Some(&("source", "done")));
    assert_eq!(steps[0].source_id, Some(id));
    assert_eq!(steps[0].summary, "3 new tracks");
    assert!(outline.contains(&("releases", "done")));
    assert_eq!(outline.last(), Some(&("lyrics", "waiting")));
    assert!(steps.iter().all(|step| step.finished_at.is_some()));

    *media.lyrics_down.lock().unwrap() = false;
    media.lyrics_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    app.sync(Some(id)).unwrap();
    assert_eq!(
        asset(B).metadata.lyrics.as_deref(),
        Some("[00:01.00] La la")
    );
    assert_eq!(
        media.lyrics_calls.lock().unwrap().clone(),
        ["Loose video", "Sung song", "Quiet song"]
    );

    // A song without lyrics is asked again after a month; owner lyrics are never replaced.
    {
        let mut state = store.0.lock().unwrap();
        let quiet = state.assets.get_mut(C).unwrap();
        quiet.lyrics_checked = quiet
            .lyrics_checked
            .map(|time| time - Asset::LYRICS_RECHECK);
        let loose = state.assets.get_mut(A).unwrap();
        loose.lyrics_checked = Some(0);
        loose.edits = Some(music_sync_core::MetadataEdit {
            lyrics: Some(String::new()),
            ..Default::default()
        });
    }
    media.lyrics_calls.lock().unwrap().clear();
    app.sync(Some(id)).unwrap();
    assert_eq!(media.lyrics_calls.lock().unwrap().clone(), ["Quiet song"]);
}

#[test]
fn a_partial_sync_names_the_source_with_a_problem_not_one_with_unavailable_tracks() {
    let media = Arc::new(Library::default());
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.to_owned(), Err(Error::Unavailable));
    let app = app(media.clone(), None);
    let broken = subscribe(&app, "PLmissingsource");
    let track = app
        .add_source(Kind::Track, &format!("https://youtu.be/{A}"), None)
        .unwrap()
        .id;
    let job = app.sync(None).unwrap();
    assert_eq!(job.status, "partial");
    assert!(
        job.message.starts_with("PLmissingsource:"),
        "{}",
        job.message
    );
    let outcomes: Vec<_> = job
        .steps
        .iter()
        .map(|step| (step.source_id, step.outcome.as_str()))
        .collect();
    assert!(outcomes.contains(&(Some(broken), "problem")));
    assert!(outcomes.contains(&(Some(track), "done")));
}

/// A song search hit: the catalogue's flat result names only the song.
fn song_hit(id: &str, title: &str) -> Recording {
    Recording {
        id: id.into(),
        album_audio: false,
        metadata: Metadata {
            title: title.into(),
            ..Metadata::default()
        },
    }
}

#[test]
fn released_songs_come_before_videos_and_two_songs_spare_the_video_search() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLsongs");
    media.set_playlist("PLsongs", &[A], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    // The catalogue lists the song, a song that only shares a word, and the video search
    // fills up with one more upload.
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(D, "Track aaaaaaaaaaa"),
        song_hit(C, "Another song"),
    ]);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Ok(released(D, "Track aaaaaaaaaaa")));
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    let offered: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .iter()
        .map(|candidate| {
            (
                candidate.track_id.clone(),
                candidate.artist.clone().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        [
            (D.to_owned(), "Fixture artist".to_owned()),
            (B.to_owned(), "Fixture artist".to_owned())
        ]
    );
    assert_eq!(media.video_searches.lock().unwrap().len(), 1);

    // With two released songs the plain video search is not asked at all.
    let other = subscribe(&app, "PLsongs2");
    media.set_playlist("PLsongs2", &[C], true);
    media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Err(Error::Unavailable));
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(B, "Track ccccccccccc"),
        song_hit(D, "Track ccccccccccc"),
    ]);
    for (track, title) in [(B, "Track ccccccccccc"), (D, "Track ccccccccccc")] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Ok(released(track, title)));
    }
    app.sync(Some(other)).unwrap();
    let offered: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .iter()
        .filter(|candidate| candidate.source_track_id == C)
        .map(|candidate| candidate.track_id.clone())
        .collect();
    assert_eq!(offered, [B, D]);
    assert_eq!(media.video_searches.lock().unwrap().len(), 1);
}

#[test]
fn a_track_without_suggestions_takes_a_replacement_chosen_by_hand() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLdeleted");
    media.set_playlist("PLdeleted", &[A, C], true);
    // YouTube lists a deleted video without its title, so nothing can be searched for it.
    media
        .snapshots
        .lock()
        .unwrap()
        .get_mut("PLdeleted")
        .unwrap()
        .tracks[0]
        .title = Some("[Deleted video]".into());
    for track in [A, C] {
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Err(Error::Unavailable));
    }
    assert_eq!(app.sync(Some(id)).unwrap().status, "unavailable");
    // An older search's dismissed video that cannot be the song is left out of the review.
    {
        let mut state = store.0.lock().unwrap();
        let candidate = state.allocate();
        state.candidates.insert(
            0,
            Candidate {
                id: candidate,
                source_track_id: C.into(),
                track_id: D.into(),
                title: "Why Do Some People Die in Their Sleep?".into(),
                artist: None,
                reason: "Candidate based on surviving metadata.".into(),
                status: CandidateStatus::Dismissed,
                duration_secs: None,
                original_duration_secs: None,
            },
        );
    }
    let review = app.review().unwrap();
    let deleted = review.iter().find(|group| group.track_id == A).unwrap();
    assert!(deleted.candidates.is_empty() && deleted.open());
    assert_eq!(deleted.after, None);
    let searched_after = review.iter().find(|group| group.track_id == C).unwrap();
    assert_eq!(searched_after.after.as_deref(), Some("[Deleted video]"));
    assert_eq!(deleted.sources, [id]);
    let searched = review.iter().find(|group| group.track_id == C).unwrap();
    assert_eq!(
        searched
            .candidates
            .iter()
            .map(|candidate| candidate.track_id.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    assert_eq!(searched.hidden, 1);

    assert_eq!(
        app.replace_track(A, "not a link").unwrap_err(),
        Error::Invalid
    );
    assert_eq!(
        app.replace_track(A, &format!("https://youtu.be/{A}"))
            .unwrap_err(),
        Error::Invalid
    );
    assert_eq!(
        app.replace_track(B, &format!("https://youtu.be/{D}"))
            .unwrap_err(),
        Error::NotFound
    );
    // A mistyped video ID is found out at the next sync and goes back to the review.
    const E: &str = "eeeeeeeeeee";
    media
        .inspected
        .lock()
        .unwrap()
        .insert(E.into(), Err(Error::Unavailable));
    app.replace_track(A, E).unwrap();
    app.sync(Some(id)).unwrap();
    let review = app.review().unwrap();
    let back = review.iter().find(|group| group.track_id == A).unwrap();
    assert!(back.candidates.is_empty() && back.open());
    // Choosing a video asks YouTube nothing: it works while YouTube is out of reach.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Err(Error::Tool));
    let chosen = app
        .replace_track(A, &format!("https://music.youtube.com/watch?v={D}&si=x"))
        .unwrap();
    assert_eq!(
        (
            chosen.track_id.as_str(),
            chosen.title.as_str(),
            chosen.status
        ),
        (D, D, CandidateStatus::Approved)
    );
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Ok(released(D, "Chosen song")));
    // Choosing a video the search had suggested approves that suggestion instead.
    let suggested = app.replace_track(C, B).unwrap();
    assert_eq!(suggested.reason, searched.candidates[0].reason);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.aliases.get(A).map(String::as_str), Some(D));
    assert_eq!(state.aliases.get(C).map(String::as_str), Some(B));
    let chosen = state
        .candidates
        .iter()
        .find(|c| c.source_track_id == A && c.track_id == D)
        .unwrap();
    assert_eq!(
        (chosen.title.as_str(), chosen.artist.as_deref()),
        ("Chosen song", Some("Fixture artist"))
    );
    assert!(app.review().unwrap().iter().all(|group| !group.open()));
}

#[test]
fn a_missing_track_is_searched_with_the_channel_and_length_its_playlist_lists() {
    let media = Arc::new(Library::default());
    let store = Arc::new(InMemory::default());
    let app = App::new(
        store.clone(),
        media.clone(),
        Arc::new(NoFiles),
        None,
        Arc::new(IgnoreEvents),
        Pacing {
            minimum_interval: Duration::ZERO,
            hourly_requests: 500,
            cooldown: Duration::from_secs(60),
        },
    );
    let id = subscribe(&app, "PLlisted");
    media.set_playlist("PLlisted", &[A], true);
    // The first snapshot names only the title, like playlists read before channels were kept.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), Err(Error::Unavailable));
    app.sync(Some(id)).unwrap();
    assert_eq!(*media.video_searches.lock().unwrap(), ["Track aaaaaaaaaaa"]);
    let first = app.snapshot().unwrap().candidates;
    for candidate in &first {
        app.candidate_action(candidate.id, false).unwrap();
    }

    // Once the playlist names the channel and length, the track is searched again at once.
    {
        let mut snapshots = media.snapshots.lock().unwrap();
        let listed = &mut snapshots.get_mut("PLlisted").unwrap().tracks[0];
        listed.channel = Some("Example Band - Topic".into());
        listed.duration_secs = Some(162);
    }
    app.sync(Some(id)).unwrap();
    assert_eq!(
        media
            .video_searches
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("Example Band Track aaaaaaaaaaa")
    );
    let review = app.review().unwrap();
    assert_eq!(review[0].artist.as_deref(), Some("Example Band"));
    assert_eq!(review[0].duration_secs, Some(162));

    // A search on demand runs at once; a result of another length is not the song.
    *media.songs.lock().unwrap() = Some(vec![
        song_hit(C, "Track aaaaaaaaaaa"),
        song_hit(D, "Track aaaaaaaaaaa"),
    ]);
    for (track, secs, artist) in [(C, 163, "Example Band"), (D, 240, "Example Band")] {
        let mut recording = released(track, "Track aaaaaaaaaaa");
        recording.metadata.duration_secs = Some(secs);
        recording.metadata.artist = Some(artist.into());
        media
            .inspected
            .lock()
            .unwrap()
            .insert(track.into(), Ok(recording));
    }
    for candidate in app.snapshot().unwrap().candidates {
        if candidate.status == CandidateStatus::Pending {
            app.candidate_action(candidate.id, false).unwrap();
        }
    }
    assert_eq!(app.search_replacements(A).unwrap(), 1);
    let pending: Vec<_> = app
        .snapshot()
        .unwrap()
        .candidates
        .into_iter()
        .filter(|candidate| candidate.status == CandidateStatus::Pending)
        .map(|candidate| candidate.track_id)
        .collect();
    assert_eq!(pending, [C]);
    assert_eq!(app.search_replacements(B).unwrap_err(), Error::NotFound);
}

#[test]
fn another_upload_of_a_song_in_the_library_is_not_kept_twice() {
    let media = Arc::new(Library::default());
    let app = app(media.clone(), None);
    let id = subscribe(&app, "PLdupes");
    let song = |track: &str, title: &str, secs: u32| {
        let mut recording = released(track, title);
        recording.metadata.duration_secs = Some(secs);
        Ok(recording)
    };
    let print = |seed: u32| -> Vec<u32> {
        (0..120)
            .map(|index| seed.wrapping_mul(2_654_435_761).wrapping_add(index * 7919))
            .collect()
    };
    {
        let mut inspected = media.inspected.lock().unwrap();
        inspected.insert(A.into(), song(A, "Song", 200));
        inspected.insert(B.into(), song(B, "Song (Official Audio)", 201));
        inspected.insert(C.into(), song(C, "Another song", 200));
        let mut prints = media.prints.lock().unwrap();
        prints.insert(A.into(), print(1));
        prints.insert(B.into(), print(1));
        prints.insert(C.into(), print(2));
    }
    media.set_playlist("PLdupes", &[A], true);
    app.sync(Some(id)).unwrap();

    // The playlist adds another upload of the same song and a new song.
    media.set_playlist("PLdupes", &[A, B, C], true);
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    let state = app.snapshot().unwrap();
    assert_eq!(state.aliases.get(B).map(String::as_str), Some(A));
    assert!(!state.assets.contains_key(B));
    assert!(state.assets.contains_key(C));
    assert!(REMOVED.lock().unwrap().contains(&path_for(B)));

    // Later syncs play the library's file for B and download nothing again.
    let downloads = media.downloaded.lock().unwrap().len();
    app.sync(Some(id)).unwrap();
    assert_eq!(media.downloaded.lock().unwrap().len(), downloads);

    // A replacement approved for a missing track can be that same upload: once known as an
    // alias, it is not downloaded on every sync.
    media
        .inspected
        .lock()
        .unwrap()
        .insert(D.into(), Err(Error::Unavailable));
    media.set_playlist("PLdupes", &[A, B, C, D], true);
    app.sync(Some(id)).unwrap();
    let suggestion = app
        .snapshot()
        .unwrap()
        .candidates
        .into_iter()
        .find(|candidate| candidate.source_track_id == D && candidate.track_id == B)
        .unwrap();
    app.candidate_action(suggestion.id, true).unwrap();
    assert_eq!(app.sync(Some(id)).unwrap().status, "complete");
    app.sync(Some(id)).unwrap();
    assert_eq!(media.downloaded.lock().unwrap().len(), downloads);
    assert_eq!(
        app.snapshot().unwrap().aliases.get(D).map(String::as_str),
        Some(A)
    );
}
