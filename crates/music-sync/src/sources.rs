//! Source and playlist commands of the CLI.

use music_sync_app::{
    App,
    model::Source,
    ports::{Error, Result},
};
use music_sync_core::Kind;

use crate::{
    cli::{PlaylistAction, SourceAction},
    display,
};

pub fn run(app: &App, command: SourceAction) -> Result<bool> {
    match command {
        SourceAction::Add { kind, url, name } => show(&app.add_source(kind.into(), &url, name)?),
        SourceAction::List => app.snapshot()?.sources.values().for_each(show),
        SourceAction::Show { id } => show(app.snapshot()?.sources.get(&id).ok_or(Error::NotFound)?),
        SourceAction::Update {
            id,
            kind,
            url,
            name,
        } => show(&app.update_source(id, kind.into(), &url, name)?),
        SourceAction::Remove { id } => app.remove_source(id)?,
    }
    Ok(true)
}

pub fn playlist(app: &App, id: u64, command: PlaylistAction) -> Result<bool> {
    match command {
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
                    .map_or(entry.track_id.as_str(), String::as_str);
                println!("{:>4} {}  {}", position + 1, entry.track_id, display(title));
            }
        }
        PlaylistAction::Set { tracks } => app.edit_playlist(id, &tracks)?,
        PlaylistAction::Reset => app.reset_playlist(id, None)?,
        PlaylistAction::AcceptRemote => app.accept_remote_state(id)?,
        PlaylistAction::AcceptSnapshot => app.accept_snapshot(id, None)?,
    }
    Ok(true)
}

fn show(source: &Source) {
    println!(
        "#{} {:?} {} {}",
        source.id,
        source.kind,
        source.url,
        display(source.display_name())
    );
}
