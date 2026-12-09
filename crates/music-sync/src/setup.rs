//! Commands that prepare or check the setup: cookies, the media tools, the Navidrome
//! connection, and reading one playlist without saving it.

use std::process::{Command, Stdio};

use music_sync_app::ports::{Acquirer, Error, Result};
use music_sync_core::{Kind, Link};

use crate::{cli::CookieAction, config::Config, cookies, display};

pub fn cookies(config: &Config, command: &CookieAction) -> Result<bool> {
    match command {
        CookieAction::Import { stdin, editor } => {
            cookies::import(&config.cookie_file, *stdin, *editor)?;
            println!("Cookie file imported with private permissions.");
        }
        CookieAction::Status => println!("{}", cookie_status(&config.cookie_file)),
    }
    Ok(true)
}

/// Reports whether each part of the setup works. False when a media tool is missing.
pub fn doctor(config: &Config) -> Result<bool> {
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

/// Reads a playlist once. False when YouTube listed only part of it.
pub fn probe(config: &Config, url: &str) -> Result<bool> {
    let link = Link::parse(Kind::Playlist, url).ok_or(Error::Invalid)?;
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
    Ok(snapshot.complete)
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
