//! Import and library-move use cases against synthetic ports.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use music_sync_app::{
    App, Pacing,
    model::{
        Asset, Candidate, CandidateStatus, ImportFile, ImportPlaylist, ImportScan, Job, JobKind,
        ListedTrack, PlaylistItem, Problem, Recording, Snapshot, State,
    },
    ports::{Acquirer, Error, Events, LibraryFiles, Result, StateLock, Store},
};
use music_sync_core::{Kind, Metadata};

const A: &str = "cTpvirQ-hPA";
const B: &str = "eOA5-AsRKC0";
const C: &str = "dQw4w9WgXcQ";

#[derive(Default)]
struct InMemory(Mutex<State>);
struct NoLock;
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

struct Quiet;
impl Events for Quiet {
    fn progress(&self, _: &Job) {}
}

/// Files that exist in the managed library, shared by both fakes.
type Present = Arc<Mutex<BTreeSet<String>>>;

#[derive(Default)]
struct Media {
    present: Present,
    snapshots: Mutex<BTreeMap<String, Snapshot>>,
    inspected: Mutex<BTreeMap<String, Result<Recording>>>,
    inspect_calls: Mutex<Vec<String>>,
    playlist_calls: Mutex<Vec<String>>,
    downloads: Mutex<Vec<String>>,
    retagged: Mutex<Vec<(String, Metadata)>>,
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
}

struct Files {
    present: Present,
    root: Mutex<PathBuf>,
    scan: Mutex<ImportScan>,
    fingerprints: Mutex<BTreeMap<PathBuf, Vec<u32>>>,
    failures: Mutex<BTreeMap<PathBuf, Error>>,
    imported: Mutex<Vec<(PathBuf, String, Metadata)>>,
    copied: Mutex<Vec<(PathBuf, String)>>,
    removed: Mutex<Vec<(PathBuf, String)>>,
    fail_copy: Mutex<Option<String>>,
    fail_remove: Mutex<Option<String>>,
    fail_switch: Mutex<bool>,
    playlists: Mutex<BTreeMap<String, String>>,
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
            playlists: Mutex::default(),
        }
    }
}

impl LibraryFiles for Files {
    fn writes_playlists(&self) -> bool {
        true
    }
    fn write_playlist(&self, file: &str, content: &str) -> Result<()> {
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

struct Fixture {
    app: App,
    store: Arc<InMemory>,
    media: Arc<Media>,
    files: Arc<Files>,
}

fn fixture() -> Fixture {
    let present = Present::default();
    let store = Arc::new(InMemory::default());
    let media = Arc::new(Media {
        present: present.clone(),
        ..Media::default()
    });
    let files = Arc::new(Files::new(present));
    let app = App::new(
        store.clone(),
        media.clone(),
        files.clone(),
        None,
        Arc::new(Quiet),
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
    }
}

fn audio(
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

fn print(seed: u32) -> Vec<u32> {
    (0..120)
        .map(|index| seed.wrapping_mul(2_654_435_761).wrapping_add(index * 7919))
        .collect()
}

fn playlist(path: &str, name: &str, modified: u64, items: Vec<PlaylistItem>) -> ImportPlaylist {
    ImportPlaylist {
        path: path.into(),
        name: name.into(),
        modified,
        items,
    }
}

fn file(path: &str) -> PlaylistItem {
    PlaylistItem::File(path.into())
}

fn folder() -> &'static Path {
    Path::new("/srv/music")
}

impl Fixture {
    fn scan(&self, scan: ImportScan) {
        *self.files.scan.lock().unwrap() = scan;
    }
    fn state(&self) -> State {
        self.store.load().unwrap()
    }
}

#[test]
fn copies_of_one_video_import_once_preferring_complete_opus() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/Daily/027 - Song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio(
                "/srv/music/DJ/027 - Song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio(
                "/srv/music/youtube/cTpvirQ-hPA.opus",
                "opus",
                160,
                200,
                Some(A),
                "",
            ),
            audio(
                "/srv/music/youtube/cTpvirQ-hPA.webm",
                "opus",
                160,
                140,
                Some(A),
                "",
            ),
            audio(
                "/srv/music/Daily/066 - Other [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                180,
                Some(B),
                "Other",
            ),
        ],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.audio_files, 5);
    assert_eq!(report.recordings, 2);
    assert_eq!(report.imported, 2);
    assert_eq!(report.duplicates, 2);
    assert_eq!(report.metadata_refresh, 2);
    assert_eq!(
        report.problems,
        vec![Problem {
            path: "/srv/music/youtube/cTpvirQ-hPA.webm".into(),
            reason: "Shorter than another copy; likely incomplete".into()
        }]
    );
    let imported = f.files.imported.lock().unwrap().clone();
    assert_eq!(imported.len(), 2);
    assert_eq!(
        imported[0].0,
        PathBuf::from("/srv/music/youtube/cTpvirQ-hPA.opus")
    );
    assert_eq!(imported[0].1, A);
    let state = f.state();
    let asset = &state.assets[A];
    assert!(asset.refresh_pending);
    assert_eq!(asset.path, format!("Tracks/{A}.opus"));
    // The opus copy had no title tag; another copy of the same video supplies it.
    assert_eq!(asset.metadata.title, "Song");
    assert_eq!(asset.metadata.duration_secs, Some(200));
    let job = state.jobs.last().unwrap();
    assert_eq!(job.status, "partial");
    assert_eq!(state.import_report, Some(report));
}

#[test]
fn equal_quality_copies_choose_the_same_file_every_time() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/b/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "X",
            ),
            audio(
                "/srv/music/a/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "X",
            ),
            audio(
                "/srv/music/c/x [youtube-cTpvirQ-hPA].m4a",
                "aac",
                96,
                200,
                Some(A),
                "X",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        f.files.imported.lock().unwrap()[0].0,
        PathBuf::from("/srv/music/a/x [youtube-cTpvirQ-hPA].m4a")
    );
}

#[test]
fn a_dry_run_reports_the_plan_without_changing_the_library() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio("/srv/music/b.opus", "opus", 160, 210, None, "B"),
        ],
        playlists: vec![playlist(
            "/srv/music/_playlists/road trip.m3u8",
            "road trip",
            1,
            vec![
                file("/srv/music/a [youtube-cTpvirQ-hPA].m4a"),
                file("/srv/music/b.opus"),
            ],
        )],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/srv/music/b.opus".into(), print(3));
    let report = f.app.import_library(folder(), true).unwrap();
    assert!(report.dry_run);
    assert_eq!(
        (report.imported, report.recordings, report.without_id),
        (2, 2, 1)
    );
    assert_eq!(report.playlists[0].matched, 2);
    assert_eq!(report.playlists[0].action, "Creates a local playlist");
    assert!(f.files.imported.lock().unwrap().is_empty());
    let state = f.state();
    assert!(state.assets.is_empty() && state.sources.is_empty());
    assert_eq!(state.jobs.last().unwrap().status, "complete");
    assert!(
        state
            .jobs
            .last()
            .unwrap()
            .message
            .starts_with("Import plan")
    );
}

#[test]
fn every_playlist_is_kept_as_a_file_for_navidrome_and_follows_each_change() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
        ],
        playlists: vec![playlist(
            "/srv/music/_playlists/road trip.m3u8",
            "Girly/pop",
            1,
            vec![
                file("/srv/music/a [youtube-cTpvirQ-hPA].m4a"),
                file("/srv/music/b [youtube-eOA5-AsRKC0].m4a"),
            ],
        )],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), true).unwrap();
    assert_eq!(report.playlists.len(), 1);
    assert!(
        f.files.playlists.lock().unwrap().is_empty(),
        "a dry run writes nothing"
    );

    f.app.import_library(folder(), false).unwrap();
    let written = |name: &str| f.files.playlists.lock().unwrap().get(name).cloned();
    let a = format!("../Tracks/{A}.aac");
    let b = format!("../Tracks/{B}.aac");
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{a}\n{b}\n")
    );

    // An edit saved in Music Sync rewrites the file at once.
    let id = *f.state().sources.keys().next().unwrap();
    f.app
        .edit_playlist(id, vec![B.into(), A.into(), B.into()])
        .unwrap();
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{b}\n{a}\n{b}\n")
    );

    // A track whose file is gone is left out until it is back.
    f.media
        .present
        .lock()
        .unwrap()
        .remove(&format!("Tracks/{A}.aac"));
    f.app.edit_playlist(id, vec![B.into(), A.into()]).unwrap();
    assert_eq!(
        written("Girly pop.m3u").unwrap(),
        format!("#EXTM3U\n#PLAYLIST:Girly/pop\n{b}\n")
    );

    f.app.remove_source(id).unwrap();
    assert!(f.files.playlists.lock().unwrap().is_empty());
    assert!(f.state().playlist_files.is_empty());
}

/// A playlist entry YouTube no longer offers, waiting in the review for a replacement.
const GONE: &str = "18lCr6u2ry4";

fn missing_track(f: &Fixture) {
    let mut state = f.state();
    state
        .unavailable_tracks
        .insert(GONE.into(), Default::default());
    f.store.save(&state).unwrap();
}

#[test]
fn a_track_from_the_library_replaces_a_missing_one_without_a_download() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/015 - Ultra Mix (Reupload) [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            10_800,
            Some(A),
            "3 Hour Ultra Mix",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        f.app.replace_with_library_track(GONE, A).unwrap_err(),
        Error::NotFound,
        "only a missing track takes a replacement"
    );
    missing_track(&f);
    assert_eq!(
        f.app
            .replace_with_library_track(GONE, "nothing-here")
            .unwrap_err(),
        Error::NotFound
    );

    let chosen = f.app.replace_with_library_track(GONE, A).unwrap();
    assert_eq!(chosen.track_id, A);
    assert_eq!(chosen.title, "3 Hour Ultra Mix");
    assert_eq!(chosen.status, CandidateStatus::Approved);
    assert_eq!(chosen.reason, "Chosen from the library.");
    assert_eq!(
        f.files.imported.lock().unwrap().len(),
        1,
        "nothing is copied again"
    );
    assert_eq!(f.state().aliases.get(GONE).map(String::as_str), Some(A));

    // Undoing it removes the alias, so the track is missing again.
    f.app.candidate_action(chosen.id, false).unwrap();
    assert!(!f.state().aliases.contains_key(GONE));
}

#[test]
fn an_uploaded_file_replaces_a_missing_track_and_known_audio_is_not_copied_twice() {
    let f = fixture();
    missing_track(&f);
    let upload = Path::new("/state/uploads/one");
    f.scan(ImportScan {
        files: vec![audio(
            "/state/uploads/one/upload.m4a",
            "aac",
            256,
            10_800,
            None,
            "Ultra Mix",
        )],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/state/uploads/one/upload.m4a".into(), print(7));
    let chosen = f.app.replace_with_file(GONE, upload).unwrap();
    assert!(chosen.track_id.starts_with("local-"), "{}", chosen.track_id);
    assert_eq!(chosen.title, "Ultra Mix");
    assert_eq!(chosen.reason, "Uploaded by hand.");
    let state = f.state();
    assert!(state.assets.contains_key(&chosen.track_id));
    assert_eq!(state.aliases.get(GONE), Some(&chosen.track_id));
    assert_eq!(f.files.imported.lock().unwrap().len(), 1);

    // The same audio uploaded again plays the file the library already holds.
    let again = f.app.replace_with_file(GONE, upload).unwrap();
    assert_eq!(again.id, chosen.id);
    assert_eq!(f.files.imported.lock().unwrap().len(), 1);

    f.scan(ImportScan {
        files: vec![
            audio("/state/uploads/two/a.m4a", "aac", 256, 200, None, "A"),
            audio("/state/uploads/two/b.m4a", "aac", 256, 200, None, "B"),
        ],
        ..ImportScan::default()
    });
    assert_eq!(
        f.app
            .replace_with_file(GONE, Path::new("/state/uploads/two"))
            .unwrap_err(),
        Error::Invalid,
        "an upload is one file"
    );
}

#[test]
fn a_dry_run_counts_copies_without_an_id_as_duplicates_like_the_real_run() {
    let f = fixture();
    let first = "/srv/music/peace/song.flac";
    let copy = "/srv/music/peace/copies/song (copy).flac";
    f.scan(ImportScan {
        files: vec![
            audio(first, "flac", 900, 200, None, "Song"),
            audio(copy, "flac", 900, 201, None, "Song"),
            audio(
                "/srv/music/silent.wav",
                "pcm_s16le",
                1411,
                30,
                None,
                "Silence",
            ),
        ],
        playlists: vec![playlist(
            "/srv/music/a.m3u",
            "a",
            1,
            vec![file(first), file(copy)],
        )],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(first.into(), print(5));
        prints.insert(copy.into(), print(5));
    }
    let plan = f.app.import_library(folder(), true).unwrap();
    let done = f.app.import_library(folder(), false).unwrap();
    for report in [&plan, &done] {
        assert_eq!(
            (report.recordings, report.imported, report.duplicates),
            (2, 2, 1)
        );
        assert_eq!(report.playlists[0].matched, 2);
        assert_eq!(
            report.problems,
            vec![Problem {
                path: "/srv/music/silent.wav".into(),
                reason: "No audio fingerprint; imported without a duplicate check".into()
            }]
        );
    }
    let state = f.state();
    let source = state.sources.values().next().unwrap();
    assert_eq!(source.upstream[0].track_id, source.upstream[1].track_id);
}

#[test]
fn copies_of_one_video_share_lyrics_and_tags_with_the_chosen_copy() {
    let f = fixture();
    let mut tagged = audio(
        "/srv/music/Daily/027 - Song [youtube-cTpvirQ-hPA].m4a",
        "aac",
        128,
        200,
        Some(A),
        "Song",
    );
    tagged.metadata.artist = Some("Singer".into());
    tagged.metadata.lyrics = Some("[00:01.00]First line".into());
    tagged.metadata.year = Some(1999);
    let mut best = audio(
        "/srv/music/youtube/cTpvirQ-hPA.opus",
        "opus",
        160,
        200,
        Some(A),
        "Own title",
    );
    best.metadata.artist = Some("Own artist".into());
    f.scan(ImportScan {
        files: vec![tagged, best],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let imported = f.files.imported.lock().unwrap().clone();
    assert_eq!(
        imported[0].0,
        PathBuf::from("/srv/music/youtube/cTpvirQ-hPA.opus")
    );
    let metadata = &imported[0].2;
    assert_eq!(metadata.title, "Own title");
    assert_eq!(metadata.artist.as_deref(), Some("Own artist"));
    assert_eq!(metadata.lyrics.as_deref(), Some("[00:01.00]First line"));
    assert_eq!(metadata.year, Some(1999));
    assert_eq!(f.state().assets[A].metadata, *metadata);
}

#[test]
fn importing_again_finds_everything_already_in_the_library() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio("/srv/music/b.opus", "opus", 160, 210, None, "B"),
        ],
        ..ImportScan::default()
    });
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert("/srv/music/b.opus".into(), print(2));
    f.app.import_library(folder(), false).unwrap();
    let again = f.app.import_library(folder(), false).unwrap();
    assert_eq!(again.imported, 0);
    assert_eq!(again.already_in_library, 1);
    assert_eq!(again.duplicates, 2);
    assert_eq!(f.files.imported.lock().unwrap().len(), 2);
    assert_eq!(f.state().assets.len(), 2);
}

#[test]
fn a_track_whose_file_disappeared_is_imported_again_with_its_edits() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "Old",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    f.app
        .edit_metadata(
            A,
            music_sync_core::MetadataEdit {
                title: Some("Owner title".into()),
                ..Default::default()
            },
        )
        .unwrap();
    f.files.present.lock().unwrap().clear();
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    let imported = f.files.imported.lock().unwrap();
    assert_eq!(imported.last().unwrap().2.title, "Owner title");
    assert!(f.state().assets[A].edits.is_some());
}

#[test]
fn files_without_an_id_merge_only_with_the_same_audio_length_and_version() {
    let f = fixture();
    let mut remix = audio(
        "/srv/music/song (Club Remix).mp3",
        "mp3",
        320,
        200,
        None,
        "Song (Club Remix)",
    );
    remix.metadata.duration_secs = Some(200);
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/id/song [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "Song",
            ),
            audio("/srv/music/copy1/song.mp3", "mp3", 192, 200, None, "Song"),
            audio("/srv/music/copy2/song.opus", "opus", 160, 201, None, "Song"),
            remix,
            audio("/srv/music/other.flac", "flac", 900, 300, None, "Other"),
            audio(
                "/srv/music/other-edit.flac",
                "flac",
                900,
                260,
                None,
                "Other",
            ),
        ],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(
            "/srv/music/id/song [youtube-cTpvirQ-hPA].m4a".into(),
            print(1),
        );
        prints.insert("/srv/music/copy1/song.mp3".into(), print(1));
        prints.insert("/srv/music/copy2/song.opus".into(), print(1));
        prints.insert("/srv/music/song (Club Remix).mp3".into(), print(1));
        prints.insert("/srv/music/other.flac".into(), print(3));
        prints.insert("/srv/music/other-edit.flac".into(), print(3));
    }
    let report = f.app.import_library(folder(), false).unwrap();
    // The ID copy, the remix, and both lengths of "Other" are distinct recordings.
    assert_eq!(report.recordings, 4);
    assert_eq!(report.imported, 4);
    assert_eq!(report.duplicates, 2);
    let state = f.state();
    assert_eq!(state.assets.len(), 4);
    let local: Vec<_> = state
        .assets
        .keys()
        .filter(|id| id.starts_with("local-"))
        .collect();
    assert_eq!(local.len(), 3);
    assert!(
        state
            .assets
            .values()
            .all(|asset| !asset.fingerprint.is_empty())
    );
    assert!(
        state
            .assets
            .values()
            .filter(|asset| asset.id.starts_with("local-"))
            .all(|asset| !asset.refresh_pending)
    );
}

#[test]
fn a_file_without_fingerprint_is_imported_and_reported() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio("/srv/music/a.ogg", "vorbis", 160, 100, None, "A")],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(
        report.problems[0].reason,
        "No audio fingerprint; imported without a duplicate check"
    );
}

#[test]
fn one_failing_file_does_not_stop_the_import_but_storage_errors_do() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
            audio("/srv/music/c.wma", "wmav2", 128, 200, Some(C), "C"),
        ],
        skipped: vec![Problem {
            path: "/srv/music/broken.mp3".into(),
            reason: "No audio stream".into(),
        }],
        ..ImportScan::default()
    });
    f.files
        .failures
        .lock()
        .unwrap()
        .insert("/srv/music/a [youtube-cTpvirQ-hPA].m4a".into(), Error::Tool);
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(report.imported, 1);
    let reasons: Vec<_> = report.problems.iter().map(|p| p.reason.as_str()).collect();
    assert!(reasons.contains(&"No audio stream"));
    assert!(reasons.contains(&"Unsupported codec wmav2"));
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("FFmpeg failed"))
    );

    let g = fixture();
    g.scan(f.files.scan.lock().unwrap().clone());
    g.files.failures.lock().unwrap().insert(
        "/srv/music/a [youtube-cTpvirQ-hPA].m4a".into(),
        Error::Storage,
    );
    assert_eq!(g.app.import_library(folder(), false), Err(Error::Storage));
    let state = g.state();
    assert_eq!(state.jobs.last().unwrap().status, "failed");
    assert!(state.import_report.is_some());
}

#[test]
fn an_import_folder_must_be_absolute() {
    let f = fixture();
    assert_eq!(
        f.app.import_library(Path::new("music"), true),
        Err(Error::Invalid)
    );
    assert!(f.state().jobs.is_empty());
}

#[test]
fn playlists_become_local_playlists_unless_a_youtube_source_has_their_name() {
    let f = fixture();
    let youtube = f
        .app
        .add_source(
            Kind::Playlist,
            "https://music.youtube.com/playlist?list=PLdjmix",
            Some("DJ Mix".into()),
        )
        .unwrap();
    let a = "/srv/music/x/a [youtube-cTpvirQ-hPA].m4a";
    let a_copy = "/srv/music/y/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/x/b.opus";
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert(b.into(), print(9));
    f.scan(ImportScan {
        files: vec![
            audio(a, "aac", 128, 200, Some(A), "A"),
            audio(a_copy, "aac", 128, 200, Some(A), "A"),
            audio(b, "opus", 160, 210, None, "B"),
        ],
        playlists: vec![
            playlist(
                "/srv/music/_playlists/DJ-Mix.m3u",
                "DJ-Mix",
                5,
                vec![file(a)],
            ),
            playlist(
                "/srv/music/_playlists/road trip.m3u8",
                "road trip",
                5,
                vec![
                    file(a),
                    file(b),
                    file(a_copy),
                    PlaylistItem::Video(C.into()),
                    PlaylistItem::Missing("/old/machine/gone.mp3".into()),
                ],
            ),
            playlist(
                "/srv/music/_playlists.bak/road trip.m3u8",
                "road trip",
                1,
                vec![file(a)],
            ),
            playlist(
                "/srv/music/_playlists/empty.m3u",
                "empty",
                5,
                vec![PlaylistItem::Missing("x".into())],
            ),
        ],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    let actions: BTreeMap<_, _> = report
        .playlists
        .iter()
        .map(|list| {
            (
                list.name.as_str(),
                (list.action.clone(), list.matched, list.missing),
            )
        })
        .collect();
    assert_eq!(
        actions["DJ-Mix"].0,
        format!("Matches YouTube source #{}; left unchanged", youtube.id)
    );
    assert_eq!(actions["road trip"].1, 4);
    assert_eq!(actions["road trip"].2, 1);
    assert_eq!(actions["empty"].0, "No tracks could be matched; skipped");
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.path == "/srv/music/_playlists.bak/road trip.m3u8")
    );

    let state = f.state();
    let local = state
        .sources
        .values()
        .find(|s| s.kind == Kind::Local)
        .unwrap();
    assert_eq!(local.name.as_deref(), Some("road trip"));
    let tracks: Vec<_> = local
        .effective
        .iter()
        .map(|e| e.track_id.as_str())
        .collect();
    let b_id = state
        .assets
        .keys()
        .find(|id| id.starts_with("local-"))
        .unwrap();
    assert_eq!(tracks, [A, b_id.as_str(), A, C]);
    assert_ne!(local.effective[0].id, local.effective[2].id);
    assert!(state.sources[&youtube.id].upstream.is_empty());
    assert_eq!(state.sources.len(), 2);
}

#[test]
fn importing_a_playlist_again_updates_it_and_keeps_edits() {
    let f = fixture();
    let a = "/srv/music/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/b [youtube-eOA5-AsRKC0].m4a";
    let files = vec![
        audio(a, "aac", 128, 200, Some(A), "A"),
        audio(b, "aac", 128, 200, Some(B), "B"),
    ];
    f.scan(ImportScan {
        files: files.clone(),
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            1,
            vec![file(a), file(b)],
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let id = *f.state().sources.keys().next().unwrap();
    let first = f.state().sources[&id].upstream.clone();
    // The owner hides B locally; a later import adds C and keeps A's occurrence.
    f.app.edit_playlist(id, vec![A.into()]).unwrap();
    f.scan(ImportScan {
        files,
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            2,
            vec![file(a), file(b), PlaylistItem::Video(C.into())],
        )],
        ..ImportScan::default()
    });
    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        report.playlists[0].action,
        format!("Updates local playlist #{id}")
    );
    let source = &f.state().sources[&id];
    assert_eq!(source.upstream[0].id, first[0].id);
    let effective: Vec<_> = source
        .effective
        .iter()
        .map(|e| e.track_id.as_str())
        .collect();
    assert_eq!(effective, [A, C]);
}

#[test]
fn local_playlists_sync_without_youtube_and_download_only_missing_video_ids() {
    let f = fixture();
    let a = "/srv/music/a [youtube-cTpvirQ-hPA].m4a";
    let b = "/srv/music/b.opus";
    f.files
        .fingerprints
        .lock()
        .unwrap()
        .insert(b.into(), print(4));
    f.scan(ImportScan {
        files: vec![
            audio(a, "aac", 128, 200, Some(A), "A"),
            audio(b, "opus", 160, 210, None, "B"),
        ],
        playlists: vec![playlist(
            "/srv/music/mix.m3u",
            "Mix",
            1,
            vec![file(a), file(b), PlaylistItem::Video(C.into())],
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    f.media.inspected.lock().unwrap().insert(
        C.into(),
        Ok(Recording {
            id: C.into(),
            album_audio: true,
            metadata: Metadata {
                title: "C".into(),
                album: Some("Album".into()),
                ..Metadata::default()
            },
        }),
    );
    let job = f.app.sync(None).unwrap();
    assert_eq!(job.status, "complete", "{}", job.message);
    assert!(f.media.playlist_calls.lock().unwrap().is_empty());
    assert_eq!(*f.media.downloads.lock().unwrap(), vec![C.to_owned()]);
    let local_id = f
        .state()
        .assets
        .keys()
        .find(|id| id.starts_with("local-"))
        .unwrap()
        .clone();
    let id = *f.state().sources.keys().next().unwrap();
    f.app
        .edit_playlist(id, vec![local_id.clone(), A.into()])
        .unwrap();
    let tracks: Vec<_> = f.state().sources[&id]
        .effective
        .iter()
        .map(|e| e.track_id.clone())
        .collect();
    assert_eq!(tracks, [local_id, A.to_owned()]);
}

fn youtube_playlist(f: &Fixture, ids: &[&str]) -> u64 {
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

fn provider(id: &str, title: &str, lyrics: Option<&str>) -> Result<Recording> {
    Ok(Recording {
        id: id.into(),
        album_audio: true,
        metadata: Metadata {
            title: title.into(),
            artist: Some("Provider artist".into()),
            album: Some("Provider album".into()),
            lyrics: lyrics.map(str::to_owned),
            ..Metadata::default()
        },
    })
}

#[test]
fn sync_refreshes_imported_tags_once_without_downloading() {
    let f = fixture();
    let mut with_lyrics = audio(
        "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
        "aac",
        128,
        200,
        Some(A),
        "a slop title",
    );
    with_lyrics.metadata.lyrics = Some("[00:01.00]imported line".into());
    f.scan(ImportScan {
        files: vec![
            with_lyrics,
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "b",
            ),
            audio(
                "/srv/music/c [youtube-dQw4w9WgXcQ].m4a",
                "aac",
                128,
                200,
                Some(C),
                "c",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    youtube_playlist(&f, &[A, B, C]);
    {
        let mut inspected = f.media.inspected.lock().unwrap();
        inspected.insert(A.into(), provider(A, "Clean title", None));
        inspected.insert(B.into(), provider(B, "B title", Some("provider lyrics")));
        inspected.insert(C.into(), Err(Error::Temporary));
    }
    f.app.sync(None).unwrap();
    assert!(f.media.downloads.lock().unwrap().is_empty());
    let state = f.state();
    let a = &state.assets[A];
    assert_eq!(a.metadata.title, "Clean title");
    assert_eq!(
        a.metadata.lyrics.as_deref(),
        Some("[00:01.00]imported line")
    );
    assert_eq!(a.metadata.duration_secs, Some(200));
    assert!(!a.refresh_pending && !a.retag_pending);
    assert_eq!(
        state.assets[B].metadata.lyrics.as_deref(),
        Some("provider lyrics")
    );
    // A transient failure keeps the request for the next sync.
    assert!(state.assets[C].refresh_pending);
    assert_eq!(f.media.retagged.lock().unwrap().len(), 2);

    f.media
        .inspected
        .lock()
        .unwrap()
        .insert(C.into(), Err(Error::Unavailable));
    f.app.sync(None).unwrap();
    let calls = f.media.inspect_calls.lock().unwrap().clone();
    assert_eq!(calls, [A, B, C, C]);
    let state = f.state();
    assert!(!state.assets[C].refresh_pending);
    assert_eq!(state.assets[C].metadata.title, "c");
    f.app.sync(None).unwrap();
    assert_eq!(f.media.inspect_calls.lock().unwrap().len(), 4);
}

#[test]
fn a_metadata_refresh_keeps_owner_edits_and_pauses_on_the_budget() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "a",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    f.app
        .edit_metadata(
            A,
            music_sync_core::MetadataEdit {
                artist: Some("Owner artist".into()),
                ..Default::default()
            },
        )
        .unwrap();
    youtube_playlist(&f, &[A]);
    f.media
        .inspected
        .lock()
        .unwrap()
        .insert(A.into(), provider(A, "Clean", None));
    f.app.sync(None).unwrap();
    let retagged = f.media.retagged.lock().unwrap().last().unwrap().1.clone();
    assert_eq!(retagged.title, "Clean");
    assert_eq!(retagged.artist.as_deref(), Some("Owner artist"));
}

#[test]
fn a_library_moved_by_another_process_is_followed_before_work_starts() {
    let f = fixture();
    let mut state = f.state();
    state.library_dir = Some("/srv/moved".into());
    f.store.save(&state).unwrap();
    f.app.import_library(folder(), true).unwrap();
    assert_eq!(f.app.library_dir(), PathBuf::from("/srv/moved"));

    *f.files.root.lock().unwrap() = "/library".into();
    f.app.sync(None).unwrap();
    assert_eq!(f.app.library_dir(), PathBuf::from("/srv/moved"));
}

#[test]
fn a_library_copied_to_another_machine_is_recorded_where_it_now_lives() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let mut state = f.state();
    state.library_dir = Some("/home/owner/Music".into());
    f.store.save(&state).unwrap();

    let adopted = f.app.adopt_library(Path::new("/data/Music")).unwrap();
    assert_eq!((adopted.found, adopted.total), (2, 2));
    assert_eq!(f.state().library_dir.as_deref(), Some("/data/Music"));
    assert!(f.files.copied.lock().unwrap().is_empty());
    assert!(f.files.removed.lock().unwrap().is_empty());

    // A folder without any of the files is the wrong one, and nothing changes.
    f.media.present.lock().unwrap().clear();
    assert_eq!(
        f.app.adopt_library(Path::new("/data/Wrong")).unwrap_err(),
        Error::NotFound
    );
    assert_eq!(f.state().library_dir.as_deref(), Some("/data/Music"));
    assert_eq!(f.app.library_dir(), PathBuf::from("/data/Music"));
}

#[test]
fn moving_the_library_copies_switches_and_then_removes_old_files() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    let moved = f
        .app
        .move_library(Path::new("/srv/music-sync/library"))
        .unwrap();
    assert_eq!((moved.moved, moved.left_behind), (2, 0));
    assert_eq!(
        f.app.library_dir(),
        PathBuf::from("/srv/music-sync/library")
    );
    let state = f.state();
    assert_eq!(
        state.library_dir.as_deref(),
        Some("/srv/music-sync/library")
    );
    let kinds: Vec<JobKind> = state.jobs.iter().map(|job| job.kind).collect();
    assert_eq!(kinds, [JobKind::Import, JobKind::Library]);
    let copied = f.files.copied.lock().unwrap().clone();
    assert!(
        copied
            .iter()
            .all(|(root, _)| root == Path::new("/srv/music-sync/library"))
    );
    let removed = f.files.removed.lock().unwrap().clone();
    assert!(
        removed
            .iter()
            .all(|(root, _)| root == Path::new("/library"))
    );
    assert_eq!(removed.len(), 2);
    assert_eq!(f.state().jobs.last().unwrap().status, "complete");
}

#[test]
fn a_failed_copy_keeps_the_old_library_in_use() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![audio(
            "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
            "aac",
            128,
            200,
            Some(A),
            "A",
        )],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    *f.files.fail_copy.lock().unwrap() = Some(format!("Tracks/{A}.aac"));
    assert_eq!(
        f.app.move_library(Path::new("/elsewhere")),
        Err(Error::Storage)
    );
    assert_eq!(f.app.library_dir(), PathBuf::from("/library"));
    assert_eq!(f.state().library_dir, None);
    assert!(f.files.removed.lock().unwrap().is_empty());
    assert_eq!(f.state().jobs.last().unwrap().status, "failed");
}

#[test]
fn a_failed_switch_restores_the_stored_setting() {
    let f = fixture();
    *f.files.fail_switch.lock().unwrap() = true;
    assert_eq!(
        f.app.move_library(Path::new("/elsewhere")),
        Err(Error::Storage)
    );
    assert_eq!(f.state().library_dir, None);
}

#[test]
fn files_left_in_the_old_library_are_reported() {
    let f = fixture();
    f.scan(ImportScan {
        files: vec![
            audio(
                "/srv/music/a [youtube-cTpvirQ-hPA].m4a",
                "aac",
                128,
                200,
                Some(A),
                "A",
            ),
            audio(
                "/srv/music/b [youtube-eOA5-AsRKC0].m4a",
                "aac",
                128,
                200,
                Some(B),
                "B",
            ),
        ],
        ..ImportScan::default()
    });
    f.app.import_library(folder(), false).unwrap();
    *f.files.fail_remove.lock().unwrap() = Some(format!("Tracks/{B}.aac"));
    let moved = f.app.move_library(Path::new("/new")).unwrap();
    assert_eq!((moved.moved, moved.left_behind), (1, 1));
    assert_eq!(f.app.library_dir(), PathBuf::from("/new"));
    assert_eq!(f.state().jobs.last().unwrap().status, "partial");
}

#[test]
fn choosing_the_current_library_only_stores_it() {
    let f = fixture();
    let moved = f.app.move_library(Path::new("/library")).unwrap();
    assert_eq!((moved.moved, moved.left_behind), (0, 0));
    assert!(f.files.copied.lock().unwrap().is_empty());
    assert_eq!(f.state().library_dir.as_deref(), Some("/library"));
    assert_eq!(
        f.app.move_library(Path::new("relative")),
        Err(Error::Invalid)
    );
}

#[test]
fn another_video_of_a_replaced_song_becomes_an_alias_instead_of_a_second_copy() {
    const D: &str = "aBcDeFgHiJk";
    let f = fixture();
    // The library holds B, the replacement chosen for A, downloaded before fingerprints were
    // kept, so it has none yet.
    {
        let mut state = f.store.load().unwrap();
        state.aliases.insert(A.into(), B.into());
        state.assets.insert(
            B.into(),
            Asset {
                id: B.into(),
                path: format!("Tracks/{B}.opus"),
                metadata: Metadata {
                    title: "Song".into(),
                    duration_secs: Some(200),
                    ..Metadata::default()
                },
                edits: None,
                retag_pending: false,
                fingerprint: Vec::new(),
                refresh_pending: false,
                artwork: None,
                artwork_checked: None,
                release_rule: 0,
                lyrics_checked: None,
            },
        );
        // D left YouTube before it was downloaded and waits in the review.
        let id = state.allocate();
        state.candidates.push(Candidate {
            id,
            source_track_id: D.into(),
            track_id: C.into(),
            title: "Other song (Live)".into(),
            artist: None,
            reason: "Candidate based on surviving metadata.".into(),
            status: CandidateStatus::Pending,
            duration_secs: None,
            original_duration_secs: None,
        });
        f.store.save(&state).unwrap();
        f.media
            .present
            .lock()
            .unwrap()
            .insert(format!("Tracks/{B}.opus"));
    }
    assert_eq!(f.app.review().unwrap().len(), 1);
    // Another library holds the original, another upload of the same song, and a new song.
    f.scan(ImportScan {
        files: vec![
            audio("/srv/music/a.m4a", "aac", 128, 200, Some(A), "Song"),
            audio(
                "/srv/music/c.m4a",
                "aac",
                128,
                201,
                Some(C),
                "Song (Official Audio)",
            ),
            audio("/srv/music/d.m4a", "aac", 128, 200, Some(D), "Other song"),
        ],
        ..ImportScan::default()
    });
    {
        let mut prints = f.files.fingerprints.lock().unwrap();
        prints.insert(format!("/library/Tracks/{B}.opus").into(), print(1));
        prints.insert("/srv/music/c.m4a".into(), print(1));
        prints.insert("/srv/music/d.m4a".into(), print(2));
    }

    let plan = f.app.import_library(folder(), true).unwrap();
    assert_eq!(
        (plan.already_in_library, plan.same_audio, plan.imported),
        (2, 1, 1)
    );
    let state = f.state();
    assert!(!state.aliases.contains_key(C));
    assert!(state.assets[B].fingerprint.is_empty());

    let report = f.app.import_library(folder(), false).unwrap();
    assert_eq!(
        (
            report.already_in_library,
            report.same_audio,
            report.imported
        ),
        (2, 1, 1)
    );
    let state = f.state();
    assert_eq!(state.aliases.get(C).map(String::as_str), Some(B));
    assert_eq!(state.assets[B].fingerprint, print(1));
    assert!(state.assets.contains_key(D) && !state.assets.contains_key(C));
    let imported: Vec<_> = f
        .files
        .imported
        .lock()
        .unwrap()
        .iter()
        .map(|(_, id, _)| id.clone())
        .collect();
    assert_eq!(imported, [D]);
    // The import brought D back, so it no longer waits for a replacement.
    assert!(f.app.review().unwrap().is_empty());
}
