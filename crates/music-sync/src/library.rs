//! Library commands of the CLI: its summary and tree, the Incoming folder, and moving it.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use music_sync_app::{
    App, albums,
    model::ImportReport,
    ports::{Error, Result},
};

use crate::{cli::LibraryAction, display};

/// Counts tracks, albums and sources and shows the latest job.
pub fn status(app: &App) -> Result<bool> {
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
    Ok(true)
}

/// Prints the library as artists, their albums and the albums' tracks.
pub fn tree(app: &App) -> Result<bool> {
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
    Ok(true)
}

pub fn run(app: &App, command: LibraryAction) -> Result<bool> {
    match command {
        LibraryAction::Incoming => {
            let report = app.scan_incoming()?;
            print_report(&report);
            Ok(report.problems.is_empty())
        }
        LibraryAction::Path { new: None, .. } => {
            println!("{}", display(&app.library_dir().to_string_lossy()));
            Ok(true)
        }
        LibraryAction::Find { query } => crate::tracks::find(app, &query.join(" ")),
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
    if report.audio_files == 0 && report.playlists.is_empty() && report.problems.is_empty() {
        println!("The Incoming folder holds no music.");
        return;
    }
    println!("Taken in from {}", display(&report.folder));
    for (label, value) in [
        ("Audio files", report.audio_files),
        ("Recordings", report.recordings),
        ("Added", report.imported),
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
