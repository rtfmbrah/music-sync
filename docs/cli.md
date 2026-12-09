# CLI reference

`music-sync` is the command line. In a checkout, use `cargo run --locked --` in its place. Each command accepts `--help`. The command line and the web service use the same library and the same state.

## Sources and sync

- `source add playlist|track URL [--name NAME]` adds a YouTube playlist or a single track.
- `source list` lists every source. `source show ID` shows one.
- `source update ID playlist|track URL [--name NAME]` changes a source's link or name.
- `source remove ID` stops syncing a source. Its files stay in the library.
- `sync [--source ID]` syncs every source, or one source.
- `probe URL` reads one YouTube playlist once, without saving anything.

## Library and tags

- `library [--tree]` shows the library summary, or the tree of artists and albums.
- `library import FOLDER [--dry-run]` imports audio, lyrics and M3U playlists from a folder and its subfolders. It copies the best copy of each recording without re-encoding. It exits with code 2 when the report lists problems. `--dry-run` reports the plan without changing anything.
- `library path [NEW] [--adopt]` shows the library folder, or moves it to NEW. `--adopt` records a library that already lives at NEW, for example after a copy, without copying or removing files.
- `library find WORDS` finds tracks by title, artist or album words. It prints the IDs that `tags` takes.
- `tags ID` shows a track's fields.
- `tags ID --title|--artist|--album|--genre TEXT` sets one field.
- `tags ID --lyrics` edits the lyrics in `$VISUAL` or `$EDITOR`. An empty file removes them.
- `tags ID --lyrics-file PATH` sets the lyrics from a file.
- `tags ID --refresh` reads the tags from YouTube again at the next sync.

## Playlists and replacements

- `playlist ID show` lists the tracks in order. `set`, `reset`, `accept-snapshot` and `accept-remote` change or accept a playlist.
- `candidates list [--all]` lists missing tracks and their suggested replacements. Without `--all`, it lists only tracks still to decide.
- `candidates approve ID` takes a suggestion as the replacement.
- `candidates dismiss ID` dismisses a suggestion, or undoes an approved replacement.
- `candidates search TRACK` searches for replacements now, instead of at the track's next check.
- `candidates replace TRACK VIDEO` chooses a YouTube link or video ID by hand. The file downloads at the next sync.

The Review page can also replace a missing track with a library track or an uploaded audio file. The command line cannot do that.

## Schedule and jobs

- `status` counts tracks, albums and sources, and shows the latest job.
- `schedule` runs syncs in a loop, for systemd.
- `schedule --show` shows the web service's schedule.
- `schedule --on|--off` turns that schedule on or off.
- `schedule --every INTERVAL` sets it, for example `600`, `10m`, `6h` or `1d`. The interval runs from 1 minute to 30 days.
- `jobs [--limit N]` lists recent syncs, imports and library moves, newest first.
- `jobs --clear` removes finished jobs.

## Cookies and checks

- `cookies import [--stdin|--editor]` stores a Netscape cookie export of a signed-in browser. By default it asks you to paste the export.
- `cookies status` shows whether cookies are stored and whether YouTube accepts them.
- `doctor` checks the media tools, the cookies and the Navidrome connection.
- `serve [--port PORT] [--bind IP] [--allowed-host NAME] [--web-dir DIR]` runs the web interface. See [deployment](deployment.md#web-interface).
