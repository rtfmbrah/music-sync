//! Library track commands of the CLI: finding a track's ID, showing its tags, and editing
//! its lyrics in the user's text editor.

use std::{fs, process::Command};

use music_sync_app::{
    App,
    model::{Artwork, Asset},
    ports::{Error, Result},
};
use music_sync_core::{Metadata, MetadataEdit};

use crate::{cli::TagArgs, display};

/// Lyrics longer than this are not stored; LRCLIB's longest songs stay well below it.
const LYRICS_LIMIT: usize = 64 * 1024;

fn effective(asset: &Asset) -> Metadata {
    let mut metadata = asset.metadata.clone();
    if let Some(edit) = &asset.edits {
        edit.apply(&mut metadata);
    }
    metadata
}

/// Prints the tracks whose title, artist or album contain every word of `query`, with the
/// ID that `tags` takes. Returns whether any matched.
pub fn find(app: &App, query: &str) -> Result<bool> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Err(Error::Invalid);
    }
    let mut rows: Vec<_> = app
        .snapshot()?
        .assets
        .values()
        .filter_map(|asset| {
            let tags = effective(asset);
            let artist = tags.artist.clone().unwrap_or_default();
            let album = tags.album.clone().unwrap_or_default();
            let text = format!("{} {artist} {album}", tags.title).to_lowercase();
            words
                .iter()
                .all(|word| text.contains(word))
                .then(|| (artist, album, tags.title, asset.id.clone()))
        })
        .collect();
    rows.sort_by_key(|(artist, album, title, _)| {
        (
            artist.to_lowercase(),
            album.to_lowercase(),
            title.to_lowercase(),
        )
    });
    for (artist, album, title, id) in &rows {
        let artist = if artist.is_empty() {
            "Unknown artist"
        } else {
            artist
        };
        let album = if album.is_empty() {
            String::new()
        } else {
            format!(" ({})", display(album))
        };
        println!("{id}  {} – {}{album}", display(artist), display(title));
    }
    if rows.is_empty() {
        eprintln!("No track matches. Search by title, artist or album words.");
    }
    Ok(!rows.is_empty())
}

/// Prints a track's tags as files and Navidrome see them, owner edits applied.
pub fn show(app: &App, id: &str) -> Result<()> {
    let state = app.snapshot()?;
    let asset = state.assets.get(id).ok_or(Error::NotFound)?;
    let tags = effective(asset);
    let lyrics = match tags.lyrics.as_deref().map(str::trim) {
        Some(text) if !text.is_empty() => {
            let lines = text.lines().count();
            let synced = text
                .lines()
                .any(|line| line.starts_with('[') && line.contains(']'));
            format!(
                "{lines} {}{}",
                if lines == 1 { "line" } else { "lines" },
                if synced { ", synced" } else { "" }
            )
        }
        _ => match asset.lyrics_checked {
            Some(at) => format!("none found, looked up {}", ago(at)),
            None => "none, not looked up yet".into(),
        },
    };
    let cover = match asset.artwork {
        Some(Artwork::Existing) => "from the file",
        Some(Artwork::Youtube) => "YouTube Music",
        Some(Artwork::Deezer) => "Deezer",
        Some(Artwork::Thumbnail) => "video thumbnail",
        Some(Artwork::Missing) => "none found",
        Some(Artwork::Own) => "chosen in the Web UI",
        None => "not looked up yet",
    };
    let field = |value: Option<&str>| value.map_or_else(|| "–".into(), display);
    println!("Title   {}", display(&tags.title));
    println!("Artist  {}", field(tags.artist.as_deref()));
    println!("Album   {}", field(tags.album.as_deref()));
    println!("Genre   {}", field(tags.genre.as_deref()));
    if let Some(secs) = tags.duration_secs {
        println!("Length  {}:{:02}", secs / 60, secs % 60);
    }
    println!("Lyrics  {lyrics}");
    println!("Cover   {cover}");
    println!("File    {}", display(&asset.path));
    if let Some(edit) = &asset.edits {
        let edited: Vec<_> = [
            ("title", &edit.title),
            ("artist", &edit.artist),
            ("album", &edit.album),
            ("genre", &edit.genre),
            ("lyrics", &edit.lyrics),
        ]
        .into_iter()
        .filter(|(_, value)| value.is_some())
        .map(|(name, _)| name)
        .collect();
        if !edited.is_empty() {
            println!("Edited  {}", edited.join(", "));
        }
    }
    Ok(())
}

/// "3 h ago" for a time in seconds since the epoch.
fn ago(at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    match now.saturating_sub(at) {
        secs if secs < 3600 => format!("{} min ago", secs / 60),
        secs if secs < 2 * 86_400 => format!("{} h ago", secs / 3600),
        secs => format!("{} days ago", secs / 86_400),
    }
}

/// Opens the track's lyrics in `$VISUAL` or `$EDITOR` and saves them as an owner edit when
/// they changed. Saving an empty file removes the lyrics.
pub fn edit_lyrics(app: &App, id: &str) -> Result<()> {
    let current = {
        let state = app.snapshot()?;
        let asset = state.assets.get(id).ok_or(Error::NotFound)?;
        effective(asset).lyrics.unwrap_or_default()
    };
    let Some(text) = in_editor(&current)? else {
        println!("The editor exited with an error. The lyrics were not changed.");
        return Ok(());
    };
    let text = text.trim_end().to_owned();
    if text == current.trim_end() {
        println!("Lyrics unchanged.");
        return Ok(());
    }
    if text.len() > LYRICS_LIMIT
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(Error::Invalid);
    }
    let removed = text.is_empty();
    app.edit_metadata(
        id,
        &MetadataEdit {
            lyrics: Some(text),
            ..MetadataEdit::default()
        },
    )?;
    println!(
        "{}",
        if removed {
            "Lyrics removed."
        } else {
            "Lyrics saved."
        }
    );
    Ok(())
}

/// Lets the user edit `text` in their editor; `None` when the editor reports a failure.
fn in_editor(text: &str) -> Result<Option<String>> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .ok()
        .filter(|editor| !editor.trim().is_empty())
        .unwrap_or_else(|| "vi".into());
    // Editors such as "code --wait" come with arguments.
    let mut words = editor.split_whitespace();
    let program = words.next().ok_or(Error::Invalid)?;
    let scratch = tempfile::tempdir().map_err(|_| Error::Storage)?;
    let path = scratch.path().join("lyrics.txt");
    fs::write(
        &path,
        if text.is_empty() {
            String::new()
        } else {
            format!("{text}\n")
        },
    )
    .map_err(|_| Error::Storage)?;
    let status = Command::new(program)
        .args(words)
        .arg(&path)
        .status()
        .map_err(|_| Error::Tool)?;
    if !status.success() {
        return Ok(None);
    }
    let edited = fs::read(&path).map_err(|_| Error::Storage)?;
    String::from_utf8(edited)
        .map(Some)
        .map_err(|_| Error::Invalid)
}

/// Shows a track's tags without options, otherwise changes them.
pub fn tags(app: &App, args: TagArgs) -> Result<bool> {
    let TagArgs {
        id,
        title,
        artist,
        album,
        genre,
        lyrics_file,
        lyrics,
        refresh,
    } = args;
    let fields = [&title, &artist, &album, &genre]
        .iter()
        .any(|value| value.is_some())
        || lyrics_file.is_some();
    if !fields && !lyrics && !refresh {
        show(app, &id)?;
        return Ok(true);
    }
    if refresh {
        app.refresh_tags(&id)?;
        println!("The next sync reads the tags of {id} from YouTube again.");
    }
    if lyrics {
        edit_lyrics(app, &id)?;
    }
    if fields {
        let lyrics = lyrics_file
            .map(fs::read_to_string)
            .transpose()
            .map_err(|_| Error::Invalid)?;
        app.edit_metadata(
            &id,
            &MetadataEdit {
                title,
                artist,
                album,
                genre,
                lyrics,
            },
        )?;
    }
    Ok(true)
}
