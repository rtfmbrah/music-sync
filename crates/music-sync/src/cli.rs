//! The command line: its commands and options.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use music_sync_core::Kind;

#[derive(Parser)]
#[command(version, about = "Synchronize YouTube music with a Navidrome library")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Action,
}

#[derive(Subcommand)]
pub enum Action {
    /// Add, list, change and remove YouTube playlists and tracks.
    Source {
        #[command(subcommand)]
        command: SourceAction,
    },
    /// Sync every source, or one.
    Sync {
        /// Only this source
        #[arg(long)]
        source: Option<u64>,
    },
    /// Run syncs in a loop for systemd, or show and change the web service's schedule.
    Schedule(ScheduleArgs),
    /// Count tracks, albums and sources and show the latest job.
    Status,
    /// Show recent syncs, imports and library moves, or clear finished ones.
    Jobs {
        #[arg(long)]
        clear: bool,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Show the library summary, its tree, or import into and move the library.
    Library {
        #[arg(long)]
        tree: bool,
        #[command(subcommand)]
        command: Option<LibraryAction>,
    },
    /// Show or edit the shared playlist of a source.
    Playlist {
        id: u64,
        #[command(subcommand)]
        command: PlaylistAction,
    },
    /// Review replacements for tracks YouTube no longer offers.
    Candidates {
        #[command(subcommand)]
        command: CandidateAction,
    },
    /// Show a track's tags, or change them. Find the ID with `library find`.
    Tags(TagArgs),
    /// Import the YouTube cookies of a signed-in browser, or check them.
    Cookies {
        #[command(subcommand)]
        command: CookieAction,
    },
    /// Check the media tools, the cookies and the Navidrome connection.
    Doctor,
    /// Read a YouTube playlist once without saving anything.
    Probe { url: String },
    /// Serve the web interface.
    #[cfg(feature = "web")]
    Serve(ServeArgs),
}

#[derive(Subcommand)]
pub enum SourceAction {
    /// Add a playlist or a track.
    Add {
        #[arg(value_enum)]
        kind: SourceKind,
        url: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// List every source.
    List,
    /// Show one source.
    Show { id: u64 },
    /// Change a source's link or name.
    Update {
        id: u64,
        #[arg(value_enum)]
        kind: SourceKind,
        url: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// Stop syncing a source; its files stay in the library.
    Remove { id: u64 },
}

#[derive(Clone, ValueEnum)]
pub enum SourceKind {
    Playlist,
    Track,
}
impl From<SourceKind> for Kind {
    fn from(kind: SourceKind) -> Self {
        match kind {
            SourceKind::Playlist => Kind::Playlist,
            SourceKind::Track => Kind::Track,
        }
    }
}

#[derive(Subcommand)]
pub enum LibraryAction {
    /// Import audio files, lyrics and M3U playlists from a folder and all its subfolders.
    Import {
        folder: PathBuf,
        /// Report what would be imported without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show the library directory, or move the library to a new one.
    Path {
        new: Option<PathBuf>,
        /// The library is already at NEW, for example copied to another machine: record it there
        #[arg(long, requires = "new")]
        adopt: bool,
    },
    /// Find tracks by title, artist or album words and show their IDs.
    Find {
        #[arg(required = true)]
        query: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum PlaylistAction {
    /// List the tracks in order.
    Show,
    /// Set the tracks, in order, by YouTube ID.
    Set {
        #[arg(allow_hyphen_values = true)]
        tracks: Vec<String>,
    },
    /// Drop local edits and follow YouTube again.
    Reset,
    /// Accept the playlist as Navidrome has it now.
    AcceptRemote,
    /// Accept a YouTube playlist that shrank unusually.
    AcceptSnapshot,
}

#[derive(Subcommand)]
pub enum CandidateAction {
    /// List the missing tracks with their suggested replacements, those to decide first.
    List {
        /// Also list tracks already decided.
        #[arg(long)]
        all: bool,
    },
    /// Use a suggestion as the replacement; the track's other suggestions are dismissed.
    Approve { id: u64 },
    /// Dismiss a suggestion, or undo an approved replacement.
    Dismiss { id: u64 },
    /// Search for replacements of a missing track now instead of at its next check.
    Search {
        /// The missing track's video ID, as `candidates list` shows it.
        #[arg(allow_hyphen_values = true)]
        track: String,
    },
    /// Replace a missing track with a video you chose; it downloads at the next sync.
    Replace {
        /// The missing track's video ID, as `candidates list` shows it.
        #[arg(allow_hyphen_values = true)]
        track: String,
        /// A YouTube link or video ID.
        #[arg(allow_hyphen_values = true)]
        video: String,
    },
}

#[derive(Subcommand)]
pub enum CookieAction {
    /// Store a Netscape cookie export, pasted into the terminal by default.
    Import {
        /// Read the export from standard input
        #[arg(long, conflicts_with = "editor")]
        stdin: bool,
        /// Write the export in $VISUAL or $EDITOR
        #[arg(long)]
        editor: bool,
    },
    /// Show whether cookies are stored and whether YouTube accepts them.
    Status,
}

/// Options of `schedule`.
#[derive(Args)]
pub struct ScheduleArgs {
    /// Show the web service's schedule
    #[arg(long)]
    pub show: bool,
    /// Turn the web service's schedule on
    #[arg(long, conflicts_with = "off")]
    pub on: bool,
    /// Turn the web service's schedule off
    #[arg(long)]
    pub off: bool,
    /// Sync interval of the web service, such as 600, 10m, 6h or 1d
    #[arg(long, value_parser = interval)]
    pub every: Option<u64>,
}

/// Options of `tags`.
#[derive(Args)]
pub struct TagArgs {
    /// The track ID; a YouTube ID may start with a hyphen
    #[arg(allow_hyphen_values = true)]
    pub id: String,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub artist: Option<String>,
    #[arg(long)]
    pub album: Option<String>,
    #[arg(long)]
    pub genre: Option<String>,
    #[arg(long, conflicts_with = "lyrics")]
    pub lyrics_file: Option<PathBuf>,
    /// Edit the lyrics in $VISUAL or $EDITOR; an empty file removes them
    #[arg(long)]
    pub lyrics: bool,
    /// Read the tags from YouTube again at the next sync
    #[arg(long)]
    pub refresh: bool,
}

/// Options of `serve`.
#[cfg(feature = "web")]
#[derive(Args)]
pub struct ServeArgs {
    #[arg(long, default_value_t = 17835, env = "MUSIC_SYNC_PORT")]
    pub port: u16,
    /// The address to listen on; 0.0.0.0 opens the interface to the local network
    #[arg(long, default_value = "127.0.0.1", env = "MUSIC_SYNC_BIND")]
    pub bind: std::net::IpAddr,
    /// Host names besides IP addresses and localhost that may open the interface
    #[arg(
        long = "allowed-host",
        env = "MUSIC_SYNC_ALLOWED_HOSTS",
        value_delimiter = ','
    )]
    pub allowed_hosts: Vec<String>,
    #[arg(long, default_value = "frontend/dist", env = "MUSIC_SYNC_WEB_DIR")]
    pub web_dir: PathBuf,
}

/// Parses an interval such as 600, 90s, 10m, 6h or 1d into seconds.
fn interval(text: &str) -> std::result::Result<u64, String> {
    let text = text.trim();
    let (number, unit) = match text.char_indices().find(|(_, ch)| !ch.is_ascii_digit()) {
        Some((at, _)) => text.split_at(at),
        None => (text, "s"),
    };
    let factor = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err("use seconds or a number with s, m, h or d, such as 10m".into()),
    };
    let seconds = number
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(factor))
        .ok_or("use a whole number, such as 10m")?;
    if !(60..=30 * 86400).contains(&seconds) {
        return Err("choose between 1 minute and 30 days".into());
    }
    Ok(seconds)
}
