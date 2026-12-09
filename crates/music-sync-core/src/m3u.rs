//! Playlist files that media servers such as Navidrome import from the library.

/// The library folder that holds them, as Navidrome's `PlaylistsPath` names it.
pub const FOLDER: &str = "_playlists";

/// The file name for a playlist: its name without path separators, control characters or a
/// leading dot, at most 120 bytes, with the `.m3u` extension the earlier sync used, so Navidrome
/// keeps the playlists it already imported from the same paths. The content is UTF-8.
pub fn file_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    clean = clean.trim_start_matches('.').trim().to_owned();
    while clean.len() > 120 {
        clean.pop();
    }
    let clean = clean.trim_end();
    if clean.is_empty() {
        "Playlist.m3u".to_owned()
    } else {
        format!("{clean}.m3u")
    }
}

/// An extended M3U playlist whose entries are library paths, written relative to the playlist
/// folder one level below the library root. Paths that would break a line are left out.
pub fn render(name: &str, paths: &[&str]) -> String {
    let title: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut text = format!("#EXTM3U\n#PLAYLIST:{title}\n");
    for path in paths {
        if path.is_empty() || path.contains(['\n', '\r']) {
            continue;
        }
        text.push_str("../");
        text.push_str(path);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_safe_file_names() {
        assert_eq!(file_name("Daily Mix"), "Daily Mix.m3u");
        assert_eq!(file_name("AC/DC \\ Best\n of"), "AC DC Best of.m3u");
        assert_eq!(file_name("..hidden"), "hidden.m3u");
        assert_eq!(file_name("  "), "Playlist.m3u");
        assert!(file_name(&"é".repeat(100)).len() <= 125);
    }

    #[test]
    fn entries_point_from_the_playlist_folder_into_the_library() {
        assert_eq!(
            render("Daily", &["A/a.m4a", "B/b.opus", "A/a.m4a", "bad\nline"]),
            "#EXTM3U\n#PLAYLIST:Daily\n../A/a.m4a\n../B/b.opus\n../A/a.m4a\n"
        );
    }
}
