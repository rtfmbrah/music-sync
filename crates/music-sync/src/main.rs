use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use clap::{Parser, Subcommand, ValueEnum};
use music_sync_app::{
    App, albums,
    model::{ImportReport, JobKind},
    ports::{Error, Result},
};
use music_sync_core::{Kind, MetadataEdit};

mod config;
mod cookies;
mod review;
mod tracks;
#[cfg(feature = "web")]
mod web;

use config::Config;

#[derive(Parser)]
#[command(version, about = "Synchronize YouTube music with a Navidrome library")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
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
    Schedule {
        /// Show the web service's schedule
        #[arg(long)]
        show: bool,
        /// Turn the web service's schedule on
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Turn the web service's schedule off
        #[arg(long)]
        off: bool,
        /// Sync interval of the web service, such as 600, 10m, 6h or 1d
        #[arg(long, value_parser = interval)]
        every: Option<u64>,
    },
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
    Tags {
        /// YouTube IDs may start with a hyphen, such as -B19u9tHnIs
        #[arg(allow_hyphen_values = true)]
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        artist: Option<String>,
        #[arg(long)]
        album: Option<String>,
        #[arg(long)]
        genre: Option<String>,
        #[arg(long, conflicts_with = "lyrics")]
        lyrics_file: Option<PathBuf>,
        /// Edit the lyrics in $VISUAL or $EDITOR; an empty file removes them
        #[arg(long)]
        lyrics: bool,
        /// Read the tags from YouTube again at the next sync
        #[arg(long)]
        refresh: bool,
    },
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
    Serve {
        #[arg(long, default_value_t = 17835, env = "MUSIC_SYNC_PORT")]
        port: u16,
        /// The address to listen on; 0.0.0.0 opens the interface to the local network
        #[arg(long, default_value = "127.0.0.1", env = "MUSIC_SYNC_BIND")]
        bind: std::net::IpAddr,
        /// Host names besides IP addresses and localhost that may open the interface
        #[arg(
            long = "allowed-host",
            env = "MUSIC_SYNC_ALLOWED_HOSTS",
            value_delimiter = ','
        )]
        allowed_hosts: Vec<String>,
        #[arg(long, default_value = "frontend/dist", env = "MUSIC_SYNC_WEB_DIR")]
        web_dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum SourceAction {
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
enum SourceKind {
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
enum LibraryAction {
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
enum PlaylistAction {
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
enum CandidateAction {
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
enum CookieAction {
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

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<bool> {
    let config = Config::from_env()?;
    if let Action::Cookies { command } = cli.command {
        match command {
            CookieAction::Import { stdin, editor } => {
                cookies::import(&config.cookie_file, stdin, editor)?;
                println!("Cookie file imported with private permissions.");
            }
            CookieAction::Status => println!("{}", cookie_status(&config.cookie_file)),
        }
        return Ok(true);
    }
    if matches!(cli.command, Action::Doctor) {
        return doctor(&config);
    }
    if let Action::Probe { ref url } = cli.command {
        use music_sync_app::ports::Acquirer;
        let link = music_sync_core::Link::parse(Kind::Playlist, url).ok_or(Error::Invalid)?;
        let snapshot = config.media()?.playlist(&link.id)?;
        println!(
            "{} – {} entries, {}",
            display(&snapshot.title),
            snapshot.tracks.len(),
            if snapshot.complete {
                "complete"
            } else {
                "incomplete"
            }
        );
        return Ok(snapshot.complete);
    }
    let adopting = matches!(
        &cli.command,
        Action::Library {
            command: Some(LibraryAction::Path { adopt: true, .. }),
            ..
        }
    );
    // The stored folder may only exist on the machine the library was copied from.
    let app = if adopting {
        config.initialize_at_default()?
    } else {
        config.initialize()?
    };
    match cli.command {
        Action::Source { command } => sources(&app, command)?,
        Action::Sync { source } => return Ok(app.sync(source)?.status == "complete"),
        Action::Schedule {
            show,
            on,
            off,
            every,
        } => {
            if !show && !on && !off && every.is_none() {
                loop {
                    if let Err(error) = app.sync(None) {
                        eprintln!("Scheduled synchronization: {error}");
                    }
                    std::thread::sleep(config.interval);
                }
            }
            let mut schedule = app.schedule(config.interval.as_secs())?;
            if on || off || every.is_some() {
                schedule = app.set_schedule(
                    on || (!off && schedule.enabled),
                    every.unwrap_or(schedule.interval_seconds),
                )?;
            }
            println!(
                "Web schedule {}, every {}{}",
                if schedule.enabled { "on" } else { "off" },
                duration(schedule.interval_seconds),
                schedule
                    .next_run_at
                    .filter(|_| schedule.enabled)
                    .map(|at| format!("; next run at {at}"))
                    .unwrap_or_default()
            );
        }
        Action::Jobs { clear, limit } => {
            if clear {
                app.clear_jobs()?;
                println!("Finished jobs cleared.");
            } else {
                let state = app.snapshot()?;
                for job in state.jobs.iter().rev().take(limit) {
                    let scope = match (job.kind, job.source_id) {
                        (JobKind::Import, _) => "import".to_owned(),
                        (JobKind::Library, _) => "library move".to_owned(),
                        (JobKind::Sync, Some(id)) => format!("source #{id}"),
                        (JobKind::Sync, None) => "all sources".to_owned(),
                    };
                    println!(
                        "#{} {} {} {} – {}",
                        job.id,
                        job.completed_at.as_deref().unwrap_or(&job.started_at),
                        job.status,
                        scope,
                        display(&job.message)
                    );
                }
            }
        }
        Action::Library {
            command: Some(command),
            ..
        } => return library(&app, command),
        Action::Status
        | Action::Library {
            tree: false,
            command: None,
        } => {
            let state = app.snapshot()?;
            println!(
                "{} tracks, {} albums, {} sources",
                state.assets.len(),
                albums(&state),
                state.sources.len()
            );
            if let Some(job) = state.jobs.last() {
                println!("Latest job #{} {} – {}", job.id, job.status, job.message);
            }
        }
        Action::Library {
            tree: true,
            command: None,
        } => {
            use std::collections::BTreeMap;
            let mut rows: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
            for mut asset in app.snapshot()?.assets.into_values() {
                if let Some(edit) = asset.edits {
                    edit.apply(&mut asset.metadata);
                }
                let artist = asset
                    .metadata
                    .album_artist
                    .or(asset.metadata.artist)
                    .unwrap_or_else(|| "Unknown artist".into());
                let album = asset
                    .metadata
                    .album
                    .unwrap_or_else(|| "Unknown album".into());
                rows.entry(artist)
                    .or_default()
                    .entry(album)
                    .or_default()
                    .push(format!("{} [{}]", asset.metadata.title, asset.path));
            }
            for (artist, albums) in rows {
                println!("{}", display(&artist));
                for (album, tracks) in albums {
                    println!("  {}", display(&album));
                    for track in tracks {
                        println!("    {}", display(&track));
                    }
                }
            }
        }
        Action::Playlist { id, command } => match command {
            PlaylistAction::Show => {
                let state = app.snapshot()?;
                let source = state
                    .sources
                    .get(&id)
                    .filter(|source| source.kind != Kind::Track)
                    .ok_or(Error::NotFound)?;
                for (position, entry) in source.effective.iter().enumerate() {
                    let title = source
                        .listed_titles
                        .get(&entry.track_id)
                        .map(String::as_str)
                        .unwrap_or(&entry.track_id);
                    println!("{:>4} {}  {}", position + 1, entry.track_id, display(title));
                }
            }
            PlaylistAction::Set { tracks } => app.edit_playlist(id, tracks)?,
            PlaylistAction::Reset => app.reset_playlist(id, None)?,
            PlaylistAction::AcceptRemote => app.accept_remote_state(id)?,
            PlaylistAction::AcceptSnapshot => app.accept_snapshot(id, None)?,
        },
        Action::Candidates { command } => match command {
            CandidateAction::List { all } => review::list(&app, all)?,
            CandidateAction::Approve { id } => app.candidate_action(id, true)?,
            CandidateAction::Dismiss { id } => app.candidate_action(id, false)?,
            CandidateAction::Search { track } => match app.search_replacements(&track)? {
                0 => println!("No new suggestion found."),
                found => println!("{found} new suggestion(s); list them with `candidates list`."),
            },
            CandidateAction::Replace { track, video } => {
                let chosen = app.replace_track(&track, &video)?;
                println!(
                    "#{} {} is the replacement; it downloads at the next sync.",
                    chosen.id,
                    display(&chosen.title)
                );
            }
        },
        Action::Tags {
            id,
            title,
            artist,
            album,
            genre,
            lyrics_file,
            lyrics,
            refresh,
        } => {
            let fields = [&title, &artist, &album, &genre]
                .iter()
                .any(|value| value.is_some())
                || lyrics_file.is_some();
            if !fields && !lyrics && !refresh {
                tracks::show(&app, &id)?;
                return Ok(true);
            }
            if refresh {
                app.refresh_tags(&id)?;
                println!("The next sync reads the tags of {id} from YouTube again.");
            }
            if lyrics {
                tracks::edit_lyrics(&app, &id)?;
            }
            if !fields {
                return Ok(true);
            }
            let lyrics = lyrics_file
                .map(std::fs::read_to_string)
                .transpose()
                .map_err(|_| Error::Invalid)?;
            app.edit_metadata(
                &id,
                MetadataEdit {
                    title,
                    artist,
                    album,
                    genre,
                    lyrics,
                },
            )?;
        }
        #[cfg(feature = "web")]
        Action::Serve {
            port,
            bind,
            allowed_hosts,
            web_dir,
        } => web::run(
            app,
            &config,
            web::Listen {
                address: std::net::SocketAddr::new(bind, port),
                allowed_hosts,
            },
            web_dir,
        )?,
        Action::Doctor | Action::Probe { .. } | Action::Cookies { .. } => unreachable!(),
    }
    Ok(true)
}

fn sources(app: &App, command: SourceAction) -> Result<()> {
    let show = |source: &music_sync_app::model::Source| {
        println!(
            "#{} {:?} {} {}",
            source.id,
            source.kind,
            source.url,
            display(source.display_name())
        )
    };
    match command {
        SourceAction::Add { kind, url, name } => show(&app.add_source(kind.into(), &url, name)?),
        SourceAction::List => {
            for source in app.snapshot()?.sources.values() {
                show(source);
            }
        }
        SourceAction::Show { id } => show(app.snapshot()?.sources.get(&id).ok_or(Error::NotFound)?),
        SourceAction::Update {
            id,
            kind,
            url,
            name,
        } => show(&app.update_source(id, kind.into(), &url, name)?),
        SourceAction::Remove { id } => app.remove_source(id)?,
    }
    Ok(())
}

fn library(app: &App, command: LibraryAction) -> Result<bool> {
    match command {
        LibraryAction::Import { folder, dry_run } => {
            let report = app.import_library(&absolute(&folder)?, dry_run)?;
            print_report(&report);
            Ok(report.problems.is_empty())
        }
        LibraryAction::Path { new: None, .. } => {
            println!("{}", display(&app.library_dir().to_string_lossy()));
            Ok(true)
        }
        LibraryAction::Find { query } => tracks::find(app, &query.join(" ")),
        LibraryAction::Path {
            new: Some(root),
            adopt: true,
        } => {
            let found = app.adopt_library(&absolute(&root)?)?;
            println!(
                "Library now at {}: {} of {} files found.",
                display(&found.root.to_string_lossy()),
                found.found,
                found.total
            );
            Ok(found.found == found.total)
        }
        LibraryAction::Path {
            new: Some(root),
            adopt: false,
        } => {
            let moved = app.move_library(&absolute(&root)?)?;
            println!(
                "Library now at {}: {} files moved, {} copies left in the old directory.",
                display(&moved.root.to_string_lossy()),
                moved.moved,
                moved.left_behind
            );
            Ok(moved.left_behind == 0)
        }
    }
}

fn absolute(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).map_err(|_| Error::Invalid)
}

fn print_report(report: &ImportReport) {
    println!(
        "{} {}",
        if report.dry_run {
            "Import plan for"
        } else {
            "Imported from"
        },
        display(&report.folder)
    );
    for (label, value) in [
        ("Audio files", report.audio_files),
        ("Recordings", report.recordings),
        ("Imported", report.imported),
        ("Already in library", report.already_in_library),
        ("  of these, same audio", report.same_audio),
        ("Duplicates", report.duplicates),
        ("Without YouTube ID", report.without_id),
        ("Metadata refresh at next sync", report.metadata_refresh),
    ] {
        println!("  {label:<30} {value}");
    }
    for playlist in &report.playlists {
        println!(
            "  Playlist {}: {} of {} entries matched, {} missing – {}",
            display(&playlist.name),
            playlist.matched,
            playlist.entries,
            playlist.missing,
            display(&playlist.action)
        );
    }
    for problem in &report.problems {
        println!(
            "  ! {}: {}",
            display(&problem.path),
            display(&problem.reason)
        );
    }
}

fn doctor(config: &Config) -> Result<bool> {
    let mut tools = true;
    for (name, path, flag) in [
        ("yt-dlp", &config.yt_dlp, "--version"),
        ("FFmpeg", &config.ffmpeg, "-version"),
        ("FFprobe", &config.ffprobe, "-version"),
        ("Chromaprint", &config.fpcalc, "-version"),
    ] {
        let available = Command::new(path)
            .arg(flag)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|value| value.success());
        println!("{name} {}", if available { "ready" } else { "unavailable" });
        tools &= available;
    }
    println!("{}", cookie_status(&config.cookie_file));
    match config.nav_client()? {
        Some(navidrome) => {
            let version = navidrome
                .ping()?
                .unwrap_or_else(|| "unknown version".into());
            println!("Navidrome {}", display(&version));
        }
        None => println!("Navidrome integration disabled"),
    }
    Ok(tools)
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

fn duration(seconds: u64) -> String {
    match seconds {
        s if s % 86400 == 0 => format!("{} day(s)", s / 86400),
        s if s % 3600 == 0 => format!("{} hour(s)", s / 3600),
        s if s % 60 == 0 => format!("{} minute(s)", s / 60),
        s => format!("{s} seconds"),
    }
}

fn display(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

fn cookie_status(file: &std::path::Path) -> String {
    match (cookies::configured(file), cookies::rejected_at(file)) {
        (false, _) => "YouTube cookies missing or unreadable".into(),
        (true, Some(time)) => {
            format!("YouTube cookies rejected by YouTube at {time}; import new ones")
        }
        (true, None) => "YouTube cookies configured".into(),
    }
}
