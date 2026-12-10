//! The review list of the CLI: tracks YouTube no longer offers, each with the replacements a
//! sync suggested, so `candidates approve` and `dismiss` can be given the right number.

use music_sync_app::{App, model::CandidateStatus, ports::Result};

use crate::{cli::CandidateAction, display};

fn length(seconds: Option<u32>) -> String {
    seconds.map_or_else(String::new, |secs| {
        format!(" ({}:{:02})", secs / 60, secs % 60)
    })
}

/// Prints the tracks waiting for a decision, or with `all` every reviewed track too.
pub fn list(app: &App, all: bool) -> Result<()> {
    let groups = app.review()?;
    let sources = app.snapshot()?.sources;
    let open = |group: &&music_sync_app::model::Review| group.open();
    let waiting = groups.iter().filter(open).count();
    let mut shown = 0;
    for group in groups.iter().filter(|group| all || open(group)) {
        if shown > 0 {
            println!();
        }
        shown += 1;
        let title = group
            .title
            .as_deref()
            .filter(|title| !title.starts_with('['))
            .map_or_else(|| format!("Unknown track {}", group.track_id), display);
        let artist = group
            .artist
            .as_deref()
            .map(|artist| format!(" – {}", display(artist)))
            .unwrap_or_default();
        println!("{title}{artist}{}", length(group.duration_secs));
        let playlists: Vec<_> = group
            .sources
            .iter()
            .filter_map(|id| sources.get(id))
            .map(|source| {
                display(
                    source
                        .name
                        .as_deref()
                        .or(source.upstream_title.as_deref())
                        .unwrap_or("Unnamed source"),
                )
            })
            .collect();
        if !playlists.is_empty() {
            println!("  in {}", playlists.join(", "));
        }
        if let Some(after) = group.after.as_deref().filter(|_| {
            group
                .title
                .as_deref()
                .is_none_or(|title| title.starts_with('['))
        }) {
            println!("  listed after {}", display(after));
        }
        if group.candidates.is_empty() {
            println!(
                "  No suggestion found. Choose one with `candidates replace {} URL`.",
                group.track_id
            );
        }
        for candidate in &group.candidates {
            let state = match candidate.status {
                CandidateStatus::Pending => "to decide",
                CandidateStatus::Approved => "replacement",
                CandidateStatus::Dismissed => "dismissed",
            };
            let artist = candidate
                .artist
                .as_deref()
                .map(|artist| format!(" – {}", display(artist)))
                .unwrap_or_default();
            let audio = if candidate.reason.starts_with("Matching audio") {
                ", same audio"
            } else {
                ""
            };
            println!(
                "  #{:<5} {state:<11} {}{artist}{}{audio}",
                candidate.id,
                display(&candidate.title),
                length(candidate.duration_secs),
            );
        }
    }
    let decided = groups.len() - waiting;
    if shown == 0 {
        println!("No track waits for a decision.");
    }
    if !all && decided > 0 {
        println!(
            "{}{decided} {} already decided. List them with --all.",
            if shown > 0 { "\n" } else { "" },
            if decided == 1 { "track" } else { "tracks" }
        );
    }
    Ok(())
}

pub fn run(app: &App, command: CandidateAction) -> Result<bool> {
    match command {
        CandidateAction::List { all } => list(app, all)?,
        CandidateAction::Approve { id } => app.candidate_action(id, true)?,
        CandidateAction::Dismiss { id } => app.candidate_action(id, false)?,
        CandidateAction::Search { track } => match app.search_replacements(&track)? {
            0 => println!("No new suggestion found."),
            1 => println!("1 new suggestion. List it with `candidates list`."),
            found => println!("{found} new suggestions. List them with `candidates list`."),
        },
        CandidateAction::Replace { track, video } => {
            let chosen = app.replace_track(&track, &video)?;
            println!(
                "#{} {} is the replacement. It downloads at the next sync.",
                chosen.id,
                display(&chosen.title)
            );
        }
    }
    Ok(true)
}
