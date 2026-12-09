# Music Sync

Music Sync syncs YouTube playlists and single tracks into a tagged music library: audio files, tags, lyrics, and cover art. It also writes M3U playlists that Navidrome can import. It is for one person who runs a local library. The command line and an optional Vue web interface use the same Rust application library. The web service listens on port 17835.

## Quick start

Requirements: Rust 1.89 or newer, `yt-dlp` with its bundled EJS, a JavaScript runtime that yt-dlp supports, FFmpeg with `ffprobe`, Chromaprint (`fpcalc`), and Node with npm for the web build. The Nix shell in `.nix/shell.nix` provides these tools on NixOS.

```sh
nix-shell .nix/shell.nix
cargo run --locked -- doctor
cargo run --locked -- source add playlist 'https://www.youtube.com/playlist?list=PLAYLIST_ID'
cargo run --locked -- sync
npm --prefix frontend ci && npm --prefix frontend run build
cargo run --locked -- serve
```

Then open `http://127.0.0.1:17835`. The sync log is in the state directory (see `MUSIC_SYNC_STATE_DIR`).

## Commands

`music-sync` is the binary. Use `cargo run --locked --` in its place when you run from the repository. Run `music-sync --help` or `music-sync <command> --help` for all options.

| Command | Purpose |
| --- | --- |
| `source` | Add, list, change and remove YouTube playlists and tracks. |
| `sync` | Sync every source, or one with `--source ID`. |
| `schedule` | Run syncs in a loop for systemd, or show and change the web service's schedule. |
| `status` | Count tracks, albums and sources and show the latest job. |
| `jobs` | Show recent syncs, imports and library moves, or clear finished ones. |
| `library` | Show the library summary, its tree, or import into and move the library. |
| `playlist` | Show or edit the shared playlist of a source. |
| `candidates` | Review replacements for tracks YouTube no longer offers. |
| `tags` | Show a track's tags, or change them. Find the ID with `library find`. |
| `cookies` | Import the YouTube cookies of a signed-in browser, or check them. |
| `doctor` | Check the media tools, the cookies and the Navidrome connection. |
| `probe` | Read a YouTube playlist once without saving anything. |
| `serve` | Serve the web interface. |

Useful forms:

- `library import FOLDER [--dry-run]` imports audio, lyrics and M3U playlists from a folder and its subfolders. The import copies the best copy of each recording into the library without re-encoding. The command exits with code 2 when the report lists problems.
- `library path [NEW] [--adopt]` shows or moves the library folder. `--adopt` records a library that already lives at NEW, for example after a copy, without copying or removing files.
- `library find WORDS` prints the IDs that `tags` takes.
- `tags ID` shows the fields. `--title`, `--artist`, `--album` and `--genre` set a field. `--lyrics` edits the lyrics in `$VISUAL` or `$EDITOR`, and `--lyrics-file PATH` sets them from a file. `--refresh` reads the tags from YouTube again at the next sync.
- `playlist ID show|set|reset|accept-snapshot|accept-remote` reviews and edits a playlist.
- `candidates list [--all]`, `approve ID`, `dismiss ID`, `search TRACK`, and `replace TRACK VIDEO` handle replacements for missing tracks. `replace` takes a YouTube link or video ID.
- `schedule --show|--on|--off|--every 600|10m|6h|1d` changes the web service's schedule. The interval runs from 1 minute to 30 days.
- `jobs [--limit N]` lists recent jobs, and `jobs --clear` removes finished ones.

The Web UI adds the player, the appearance settings, the folder picker, and the Review page for replacements. The Review page can also replace a missing track with a library track or an uploaded audio file. These two ways have no CLI equivalent.

## Web interface

`serve` binds to `127.0.0.1` by default and serves the built frontend from `frontend/dist`. The web UI has no login. `--bind IP` (or `MUSIC_SYNC_BIND`) listens on another address; `0.0.0.0` opens the interface to the local network. Only use that on a trusted network, and do not forward the port. `--allowed-host NAME` (or `MUSIC_SYNC_ALLOWED_HOSTS`) accepts extra host names. The request guard refuses peers outside loopback and private ranges, and refuses unknown host names. The web service also runs the saved schedule when it is enabled in Settings.

The interface has a Sources page, a Library with a player and a lyrics panel, an Activity page with job steps, a Review page, an Import page, and a Settings page. The design contract is in [frontend/DESIGN.md](frontend/DESIGN.md).

## Navidrome playlists

Music Sync writes one extended M3U file per YouTube or local playlist to `<library>/_playlists/<name>.m3u`. Single tracks get no file. Each file lists the downloaded tracks in playlist order, as paths relative to `_playlists`. Start Navidrome with `ND_AUTOIMPORTPLAYLISTS=true` and `ND_PLAYLISTSPATH=_playlists`. Imported playlists are read-only in Navidrome, so edit them in Music Sync. Set `MUSIC_SYNC_PLAYLIST_FILES=0` to stop writing these files.

Live behaviour with Navidrome is not verified yet. Open checks: that Navidrome 0.65 resolves the relative paths and uses the `#PLAYLIST` name, and that changes appear within the scan interval. The API publishing path is separate. It is two-way, it is off by default, and it must not be used together with playlist files. See [security](docs/security.md#navidrome-publishing).

## Docker

The [Dockerfile](deploy/docker/Dockerfile) builds the frontend, the release binary, and a runtime with FFmpeg, Chromaprint, yt-dlp, and Deno. The image runs `serve`, whose built-in schedule runs the syncs. The state directory is `/data`, and the default library is `/data/Music`. Staging is `/data/.music-sync-staging`, on the same volume. The [compose file](deploy/docker/compose.yaml) sets `TZ` (default `Etc/UTC`), runs the container with a read-only root filesystem and all capabilities dropped, and mounts an optional import folder read-only.

```sh
podman build -f deploy/docker/Dockerfile -t localhost/music-sync:latest .
```

The [image workflow](.github/workflows/image.yml) builds the image on every push to `main` and publishes `ghcr.io/<owner>/<repo>:latest` and `:sha-<short>`. To use that image, set `MUSIC_SYNC_IMAGE=ghcr.io/<owner>/<repo>:latest` in the `.env` beside the compose file, then run `docker compose pull music-sync && docker compose up -d music-sync`. A new GHCR package is private by default. Either make the package public in its GitHub settings, or run `docker login ghcr.io` on the host with a token that can read packages. To build locally instead, use the `podman build` command above; the compose file defaults to `localhost/music-sync:latest`.

The container has no login. Keep its port on the local network, and keep it off the reverse proxy's network. Update yt-dlp by changing `YT_DLP_VERSION` and rebuilding. Do not run a second scheduler for the same state.

## systemd

The templates in [deploy/systemd](deploy/systemd) run `music-sync sync` from a service. The timer starts it every six hours. Use only one scheduler for a state: either the web schedule, or these timers.

## Configuration

Configuration is through environment variables. Defaults are shown where the code sets them.

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_STATE_DIR` | `$XDG_STATE_HOME/music-sync`, else `~/.local/state/music-sync`. Holds the database, the log, and the yt-dlp cache. |
| `MUSIC_SYNC_MUSIC_DIR` | `Music` below the state directory. A folder stored in the catalog takes precedence. |
| `MUSIC_SYNC_STAGING_DIR` | Staging folder. Keep it on the library's filesystem. |
| `MUSIC_SYNC_YOUTUBE_COOKIES_FILE` | `credentials/youtube-cookies.txt` below the state directory. Mode `0600`. |
| `MUSIC_SYNC_YT_DLP` | `yt-dlp`. Executable path. |
| `MUSIC_SYNC_FFMPEG` | `ffmpeg`. Executable path. |
| `MUSIC_SYNC_FFPROBE` | `ffprobe`. Used by library import. |
| `MUSIC_SYNC_FPCALC` | `fpcalc`. Chromaprint, used for fingerprints. |
| `MUSIC_SYNC_PACE_SECONDS` | `8`. Minimum seconds between provider requests (minimum 5). |
| `MUSIC_SYNC_HOURLY_BUDGET` | `250`. yt-dlp invocations per rolling hour. |
| `MUSIC_SYNC_COOLDOWN_SECONDS` | `1800`. Cooldown after provider throttling (minimum 60). |
| `MUSIC_SYNC_INTERVAL_SECONDS` | `21600`. Interval for `schedule` (minimum 60). |
| `MUSIC_SYNC_LRCLIB` | On. Set to `0` to disable the LRCLIB lyrics lookup. |
| `MUSIC_SYNC_DEEZER` | On. Set to `0` to disable the Deezer cover and genre lookup. |
| `MUSIC_SYNC_PLAYLIST_FILES` | On. Set to `0` to stop writing `_playlists` files. |
| `MUSIC_SYNC_PORT` | `17835`. Web port. |
| `MUSIC_SYNC_BIND` | `127.0.0.1`. Web listen address. |
| `MUSIC_SYNC_ALLOWED_HOSTS` | Empty. Comma-separated extra host names. |
| `MUSIC_SYNC_WEB_DIR` | `frontend/dist`. Built frontend directory. |
| `MUSIC_SYNC_NAVIDROME_PUBLISH` | Off. Set to `1` to enable API publishing. Also needs the URL, the library prefix, and credentials. |
| `MUSIC_SYNC_NAVIDROME_URL` | Unset. Navidrome base URL. |
| `MUSIC_SYNC_NAVIDROME_LIBRARY_PREFIX` | Unset. Path prefix of the library as Navidrome sees it. |
| `MUSIC_SYNC_NAVIDROME_API_KEY_FILE` | Unset. File that holds an API key. |
| `MUSIC_SYNC_NAVIDROME_USER` | Unset. User name for password login. |
| `MUSIC_SYNC_NAVIDROME_PASSWORD_FILE` | Unset. File that holds the password. |
| `MUSIC_SYNC_NAVIDROME_JELLYFIN_TOKEN_FILE` | Unset. Optional token for playlist-cover upload. |

Keep credential files outside the repository, with mode `0600`. Import cookies with `music-sync cookies import --stdin` or `--editor`, and check them with `cookies status`. See [security](docs/security.md) for credential, log, and cookie handling.

## Development checks

Run these from the repository root:

```sh
cargo test --workspace --locked --offline
cargo test --locked --offline -p music-sync --no-default-features
python3 scripts/check-architecture.py
npm --prefix frontend ci
npm --prefix frontend run build
CHROMIUM_BIN="$(command -v chromium)" npm --prefix frontend test
sh tests/git-guards.sh
sh scripts/check-secrets.sh index
sh tests/secret-scan.sh
```

Lints come from `[workspace.lints]` in `Cargo.toml` (clippy pedantic and selected restriction lints) and from `clippy.toml`. These must report no warnings:

```sh
cargo clippy --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --no-default-features
```

An exception uses `#[expect(lint, reason = "...")]`, never `allow`.

The test suite is synthetic and offline. The real-media import test is ignored by default: `nix-shell .nix/shell.nix --run 'cargo test -p music-sync --test cli -- --ignored'`. Live YouTube and Navidrome checks are opt-in.

## Documentation

- [Architecture](docs/architecture.md): boundaries, sync rules, and the decisions behind them.
- [Roadmap](docs/roadmap.md): status, acceptance conditions, and open checks.
- [Security](docs/security.md): credentials, cookies, logs, LAN mode, and the container.
- [Acceptance](docs/acceptance.md): manual and live checks.
- [Skills](docs/skills.md): the project skills and the third-party material they use.
- [Frontend design](frontend/DESIGN.md): the UI contract.
- [Context](CONTEXT.md): project context and vocabulary.

## License

GNU General Public License v3.0 only. See [LICENSE](LICENSE).
