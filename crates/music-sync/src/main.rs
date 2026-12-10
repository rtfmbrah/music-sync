//! The `music-sync` command: the CLI, and with the `web` feature the local web interface.

use std::process::ExitCode;

use clap::Parser;
use music_sync_app::ports::Result;

mod cli;
mod config;
mod cookies;
mod library;
mod review;
mod schedule;
mod setup;
mod sources;
mod stored;
mod tracks;
#[cfg(feature = "web")]
mod web;

use cli::{Action, Cli, LibraryAction};
use config::Config;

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

/// Runs a command. False when it finished but found something the exit status should report.
fn run(cli: Cli) -> Result<bool> {
    let config = Config::load()?;
    let app = || config.initialize();
    match cli.command {
        Action::Cookies { command } => setup::cookies(&config, &command),
        Action::Doctor => setup::doctor(&config),
        Action::Probe { url } => setup::probe(&config, &url),
        Action::Source { command } => sources::run(&app()?, command),
        Action::Playlist { id, command } => sources::playlist(&app()?, id, command),
        Action::Sync { source } => Ok(app()?.sync(source)?.status == "complete"),
        Action::Schedule(args) => schedule::run(&app()?, &config, &args),
        Action::Jobs { clear, limit } => schedule::jobs(&app()?, clear, limit),
        // The stored folder may only exist on the machine the library was copied from.
        Action::Library {
            command: Some(command @ LibraryAction::Path { adopt: true, .. }),
            ..
        } => library::run(&config.initialize_at_default()?, command),
        Action::Library {
            command: Some(command),
            ..
        } => library::run(&app()?, command),
        Action::Library {
            tree: true,
            command: None,
        } => library::tree(&app()?),
        Action::Status
        | Action::Library {
            tree: false,
            command: None,
        } => library::status(&app()?),
        Action::Candidates { command } => review::run(&app()?, command),
        Action::Tags(args) => tracks::tags(&app()?, args),
        #[cfg(feature = "web")]
        Action::Serve(args) => {
            let listen = web::Listen {
                address: std::net::SocketAddr::new(args.bind, args.port),
                allowed_hosts: args.allowed_hosts,
            };
            web::run(app()?, &config, &listen, args.web_dir)?;
            Ok(true)
        }
    }
}

/// Text from outside without control characters, safe to print.
fn display(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}
