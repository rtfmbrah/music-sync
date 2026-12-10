use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use music_sync_core::{
    Kind, Metadata, MetadataEdit,
    playlist::{Entry, Overlay},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// What the owner asked the running sync to do; it obeys at its next progress report.
    #[serde(default)]
    pub job_control: Option<JobControl>,
    pub sources: BTreeMap<u64, Source>,
    pub assets: BTreeMap<String, Asset>,
    pub aliases: BTreeMap<String, String>,
    pub jobs: Vec<Job>,
    pub candidates: Vec<Candidate>,
    pub next_id: u64,
    pub cooldown_until: u64,
    pub request_times: Vec<u64>,
    #[serde(default)]
    pub resume_occurrences: BTreeMap<u64, String>,
    #[serde(default)]
    pub unavailable_during_resume: BTreeMap<u64, BTreeSet<String>>,
    #[serde(default)]
    pub next_sync_source: Option<u64>,
    /// Sources a paused sync of all sources has finished. Its continuations skip them, so
    /// each source is read once per round however often the budget pauses it.
    #[serde(default)]
    pub round_done: BTreeSet<u64>,
    #[serde(default)]
    pub schedule: Option<Schedule>,
    #[serde(default)]
    pub continuations: Vec<Continuation>,
    /// The managed library chosen in Settings or the CLI. It overrides the configured default.
    #[serde(default)]
    pub library_dir: Option<String>,
    /// Tracks YouTube reported unavailable, re-checked on a widening interval so that a
    /// frequent schedule only spends calls on playlists that changed.
    #[serde(default)]
    pub unavailable_tracks: BTreeMap<String, UnavailableTrack>,
    /// Playlist files written to the library's `_playlists` folder, by file name, with the
    /// content written, so that only changed files are written again.
    #[serde(default)]
    pub playlist_files: BTreeMap<String, String>,
    /// The cover written beside each playlist file for Navidrome, by playlist file name, with
    /// the key of the cover written ([`Source::cover_key`]).
    #[serde(default)]
    pub playlist_covers: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnavailableTrack {
    pub checks: u32,
    pub next_check: u64,
}

impl UnavailableTrack {
    /// After 6 hours, then a day, then weekly.
    pub fn delay(checks: u32) -> u64 {
        match checks {
            0 | 1 => 6 * 3600,
            2 => 24 * 3600,
            _ => 7 * 24 * 3600,
        }
    }
}

/// A request for a running sync job.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobAction {
    /// Wait at the next track until resumed or stopped.
    Pause,
    /// Go on after a pause.
    Resume,
    /// End the job at the next track; it does not continue on its own.
    Stop,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobControl {
    pub job_id: u64,
    pub action: JobAction,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Continuation {
    pub source_id: Option<u64>,
    pub retry_at: u64,
}

impl State {
    pub fn allocate(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Schedule {
    pub enabled: bool,
    pub interval_seconds: u64,
    /// A cron expression in the server's local time. When set, it decides the runs and the
    /// interval waits for the owner to switch back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    pub next_run_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the stored state; an enum would change the state file"
)]
pub struct Source {
    pub id: u64,
    pub kind: Kind,
    pub url: String,
    pub provider_id: String,
    pub name: Option<String>,
    pub upstream_title: Option<String>,
    /// The playlist's own cover from YouTube is cached.
    pub cover_ready: bool,
    pub cover_origin: Option<String>,
    /// The owner chose a cover in the Web UI. It is shown and published in place of the
    /// cover from YouTube, which a sync keeps caching for a later reset.
    #[serde(default)]
    pub own_cover: bool,
    /// Counts cover changes, so the Web UI asks for the new image.
    #[serde(default)]
    pub cover_version: u64,
    /// The owner chose the playlist's cover from YouTube. Without a choice a playlist shows a
    /// collage of its first tracks, since YouTube's own cover is mostly a video still.
    #[serde(default)]
    pub youtube_cover: bool,
    pub upstream: Vec<Entry>,
    pub effective: Vec<Entry>,
    pub overlay: Overlay,
    pub listed_titles: BTreeMap<String, String>,
    #[serde(default)]
    pub listed_details: BTreeMap<String, ListedDetails>,
    pub navidrome_id: Option<String>,
    pub published: Vec<Published>,
    pub pending: Option<Vec<Published>>,
    pub pending_creation: bool,
    pub published_cover: Option<String>,
    pub has_snapshot: bool,
    pub suspect_snapshot: Option<Vec<Entry>>,
    #[serde(default)]
    pub accept_suspect: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub remote_conflict: bool,
    /// Left out of scheduled syncs; synced only when the owner asks.
    #[serde(default)]
    pub manual_only: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EditEntry {
    pub id: Option<String>,
    pub track_id: String,
}

impl Source {
    /// Whether the playlist has a cover to show: the owner's or the one from YouTube.
    pub fn has_cover(&self) -> bool {
        self.own_cover || self.shows_youtube_cover()
    }

    /// The playlist shows the cover cached from YouTube.
    pub fn shows_youtube_cover(&self) -> bool {
        !self.own_cover && self.youtube_cover && self.cover_ready
    }

    /// Names the cover in use, so a sync can tell whether Navidrome already shows it.
    pub fn cover_key(&self) -> Option<String> {
        if self.own_cover {
            Some(format!("own:{}", self.cover_version))
        } else {
            self.cover_origin
                .clone()
                .filter(|_| self.shows_youtube_cover())
        }
    }

    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .or(self.upstream_title.as_deref())
            .unwrap_or(&self.provider_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    pub entry: Entry,
    pub song_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub path: String,
    pub metadata: Metadata,
    pub edits: Option<MetadataEdit>,
    #[serde(default)]
    pub retag_pending: bool,
    pub fingerprint: Vec<u32>,
    /// Imported with a known video ID; the next sync replaces file tags with provider metadata.
    #[serde(default)]
    pub refresh_pending: bool,
    /// Where the embedded cover came from; `None` until a sync has looked for one.
    #[serde(default)]
    pub artwork: Option<Artwork>,
    /// When a sync last looked for a cover, in seconds since the epoch. A thumbnail is
    /// looked up again after [`Artwork::RECHECK`], in case the release appears.
    #[serde(default)]
    pub artwork_checked: Option<u64>,
    /// The version of the release rule ([`Asset::RELEASE_RULE`]) a sync last applied to this
    /// track; 0 when it was never checked. A newer rule checks the track again.
    #[serde(default)]
    pub release_rule: u8,
    /// When a sync last asked the lyrics service for this track, in seconds since the epoch.
    #[serde(default)]
    pub lyrics_checked: Option<u64>,
    /// The file's measured loudness, once a sync wrote `ReplayGain` tags for it. A new audio
    /// file starts without, so it is measured again.
    #[serde(default)]
    pub loudness: Option<Loudness>,
    /// A sync measured the file, whether or not it could carry the tags.
    #[serde(default)]
    pub loudness_checked: bool,
}

/// A track's loudness after EBU R128: integrated loudness in LUFS and true peak in dBTP.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated: f64,
    pub true_peak: f64,
}

impl Loudness {
    /// The `ReplayGain` 2.0 track gain in dB, which brings the track to -18 LUFS.
    pub fn replaygain(self) -> f64 {
        -18.0 - self.integrated
    }
}

impl Asset {
    /// 2: only a same-named album keeps a title track, and an album wins over an EP.
    /// 3: tracks without an album get one, and every track gets its release's genre.
    /// 4: credit lists are searched by their first artist, and an album without a genre
    /// takes one from another release of the recording.
    pub const RELEASE_RULE: u8 = 4;
    /// Lyrics are looked up again after this many seconds, as they are added over time.
    pub const LYRICS_RECHECK: u64 = 30 * 24 * 3600;
    /// A lookup that failed for one track is tried again after this many seconds, so the
    /// track does not hold up the others.
    pub const LYRICS_RETRY: u64 = 24 * 3600;

    /// The `lyrics_checked` time that makes the track due again after [`Self::LYRICS_RETRY`].
    pub fn retry_lyrics(&mut self, now: u64) {
        self.lyrics_checked = Some(now.saturating_sub(Self::LYRICS_RECHECK - Self::LYRICS_RETRY));
    }
}

/// What a music catalogue knows about a track's release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// The album the track should carry, if it is a single or has none; `None` keeps it.
    pub album: Option<String>,
    /// The genre of the release the track ends up on.
    pub genre: Option<String>,
}

/// Origin of a track's embedded cover, from the most to the least trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Artwork {
    /// The file already carried a cover, for example from an imported folder. It is kept.
    Existing,
    /// The album artwork of a YouTube Music album track.
    Youtube,
    /// The release cover from Deezer's catalogue.
    Deezer,
    /// The video thumbnail: the last resort, used when no release matches, as for most remixes.
    Thumbnail,
    /// Nothing usable was found, or the format cannot hold a cover.
    Missing,
    /// The owner chose this cover in the Web UI. A sync never replaces it.
    Own,
}

impl Artwork {
    pub const RECHECK: u64 = 30 * 24 * 3600;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    #[serde(default)]
    pub kind: JobKind,
    pub source_id: Option<u64>,
    pub status: String,
    pub phase: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
    pub started_at: String,
    pub completed_at: Option<String>,
    /// What the job did so far, step by step, for the activity view. Jobs recorded before
    /// steps existed have none.
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// One step of a job: a source it synced, or a library step after the sources.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Step {
    /// "source", "releases", "artwork" or "lyrics".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<u64>,
    /// "running", "done", "problem" or "waiting".
    pub outcome: String,
    /// What came of the step, in one sentence.
    pub summary: String,
    pub started_at: String,
    #[serde(default)]
    pub finished_at: Option<String>,
    /// What happened to single tracks during the step, oldest first. Only the latest jobs
    /// keep them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackNote>,
}

/// What happened to one track during a step, for the activity view.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackNote {
    pub track_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// "running", "done", "none", "problem" or "waiting".
    pub outcome: String,
    /// What happened, in a few words.
    pub detail: String,
}

impl Job {
    /// The most track notes one step keeps; older ones give way.
    pub const TRACK_NOTES: usize = 500;

    /// Records what happened to a track in the running step. A note on the same track in
    /// that step is replaced, so a download in progress becomes its result.
    pub fn note_track(&mut self, note: TrackNote) {
        let Some(step) = self
            .steps
            .last_mut()
            .filter(|step| step.finished_at.is_none())
        else {
            return;
        };
        if let Some(earlier) = step
            .tracks
            .iter_mut()
            .rev()
            .find(|earlier| earlier.track_id == note.track_id)
        {
            *earlier = note;
            return;
        }
        if step.tracks.len() >= Self::TRACK_NOTES {
            step.tracks.remove(0);
        }
        step.tracks.push(note);
    }

    /// Starts the next step; one still running is closed as done.
    pub fn begin_step(&mut self, kind: &str, source_id: Option<u64>) {
        self.end_step("done", "");
        self.steps.push(Step {
            kind: kind.into(),
            source_id,
            outcome: "running".into(),
            summary: String::new(),
            started_at: crate::stamp(),
            finished_at: None,
            tracks: Vec::new(),
        });
    }

    /// Closes the running step with its outcome and a summary; an empty summary keeps the
    /// one it has.
    pub fn end_step(&mut self, outcome: &str, summary: &str) {
        if let Some(step) = self
            .steps
            .last_mut()
            .filter(|step| step.finished_at.is_none())
        {
            step.outcome = outcome.into();
            if !summary.is_empty() {
                step.summary = summary.into();
            }
            step.finished_at = Some(crate::stamp());
        }
    }
}

/// What a job does. Jobs recorded before kinds existed were syncs.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    #[default]
    Sync,
    /// A folder import, from before imports were removed; kept so old history still loads.
    Import,
    Library,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CandidateStatus {
    Pending,
    Approved,
    Dismissed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub id: u64,
    pub source_track_id: String,
    pub track_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub reason: String,
    pub status: CandidateStatus,
    /// The suggestion's length; suggestions found before lengths were kept have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u32>,
    /// The missing track's length as the search knew it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_duration_secs: Option<u32>,
}

/// A track YouTube no longer offers, with the replacements syncs found for it.
#[derive(Clone, Debug, Serialize)]
pub struct Review {
    /// The missing track's video ID.
    pub track_id: String,
    /// Its title, from the library or else from the playlist that lists it.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_secs: Option<u32>,
    /// The sources whose playlist holds the track.
    pub sources: Vec<u64>,
    /// Newest first.
    pub candidates: Vec<Candidate>,
    /// Dismissed suggestions left out because their title cannot be the track's.
    pub hidden: usize,
    /// The title listed just before the track in its first source, to help place a deleted
    /// video whose own title is gone.
    pub after: Option<String>,
}

impl Review {
    /// Whether the owner still has to decide: a suggestion waits, or nothing was ever found.
    pub fn open(&self) -> bool {
        self.candidates
            .iter()
            .any(|candidate| candidate.status == CandidateStatus::Pending)
            || (self.candidates.is_empty() && self.hidden == 0)
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub title: String,
    pub cover: Option<String>,
    pub complete: bool,
    /// Unavailable entries YouTube reported but did not list. They are not removal evidence.
    pub hidden_unavailable: usize,
    pub tracks: Vec<ListedTrack>,
}

#[derive(Clone, Debug)]
pub struct ListedTrack {
    pub occurrence_id: Option<String>,
    pub video_id: Option<String>,
    pub title: Option<String>,
    /// The channel a playlist names for the entry, kept even once the video is unavailable.
    pub channel: Option<String>,
    pub duration_secs: Option<u32>,
}

/// What a playlist still says about a track besides its title: who uploaded it and how long
/// it is. A track that leaves YouTube before it is downloaded keeps nothing else.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ListedDetails {
    pub channel: Option<String>,
    pub duration_secs: Option<u32>,
}

impl ListedDetails {
    /// The channel name as an artist; YouTube Music's own uploads add " - Topic".
    pub fn artist(&self) -> Option<&str> {
        self.channel
            .as_deref()
            .map(|channel| channel.strip_suffix(" - Topic").unwrap_or(channel))
    }

    /// Only a "- Topic" channel is known to be the artist; any other may be a re-upload.
    pub fn artist_is_known(&self) -> bool {
        self.channel
            .as_deref()
            .is_some_and(|channel| channel.ends_with(" - Topic"))
    }
}

#[derive(Clone, Debug)]
pub struct Recording {
    pub id: String,
    pub metadata: Metadata,
    pub album_audio: bool,
}

#[derive(Clone, Debug)]
pub struct RemoteSong {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct RemotePlaylist {
    pub id: String,
    pub songs: Vec<RemoteSong>,
    pub has_custom_cover: Option<bool>,
}

/// An audio file the owner added by hand, with its tags and any sidecar lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportFile {
    pub path: PathBuf,
    pub codec: String,
    pub bitrate_kbps: u32,
    pub duration_secs: Option<u32>,
    pub video_id: Option<String>,
    pub metadata: Metadata,
}

/// The audio files found in a folder, and the files left out with the reason.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportScan {
    pub files: Vec<ImportFile>,
    pub skipped: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub path: String,
    pub reason: String,
}
