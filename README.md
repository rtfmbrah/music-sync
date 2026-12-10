<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
  <img src="docs/assets/logo-light.svg" alt="" width="72" height="72">
</picture>

# Music Sync

Music Sync is a service that keeps your YouTube playlists and favourite single tracks in a tagged local music library.

## What it does

- Downloads the tracks of your YouTube playlists and single tracks, and keeps them in sync on a schedule.
- Tags each file with title, artist, album, genre, cover art and lyrics. Missing covers and genres are looked up on Deezer, and lyrics on LRCLIB.
- Writes M3U playlists.
- Suggests replacements when a track is removed from YouTube, and lets you review them first.
- Takes in files from an Incoming folder inside the library, without re-encoding them.
- Offers a simple web player for previewing tracks.
- Lets you view and edit lyrics and playlists.

## Quick start

### With Docker

Docker is the usual way to run Music Sync.

1. Add the `music-sync` service from [deploy/docker/compose.yaml](deploy/docker/compose.yaml) to your compose file.
2. Set `MUSIC_SYNC_DATA_DIR` to the folder for Music Sync's data. Set `PUID` and `PGID` to the user that should own the files.
3. Start the service with `docker compose pull music-sync && docker compose up -d music-sync`.
4. Open `http://localhost:17835`, then add a playlist under **Sources**.
5. Optionally, add your YouTube cookies under **Settings**.

[docs/deployment.md](docs/deployment.md) covers access to the GHCR image, updates, and how to point Navidrome at the library.

### From source

You need Rust 1.89 or newer, `yt-dlp` with a JavaScript runtime that yt-dlp supports, FFmpeg with `ffprobe`, Chromaprint (`fpcalc`), and Node with npm for the web build. On NixOS, `.nix/shell.nix` provides them.

```sh
nix-shell .nix/shell.nix
cargo run --locked -- doctor
cargo run --locked -- source add playlist 'https://www.youtube.com/playlist?list=PLAYLIST_ID'
cargo run --locked -- sync
npm --prefix frontend ci && npm --prefix frontend run build
cargo run --locked -- serve
```

Then open `http://127.0.0.1:17835`.

## Common commands

| Command | What it does |
| --- | --- |
| `source add playlist URL` | Add a YouTube playlist as a source. |
| `sync` | Sync all sources now. |
| `status` | Show the track, album and source counts, and the latest job. |
| `library find WORDS` | Find tracks and print the IDs that `tags` takes. |
| `cookies import --stdin` | Store a YouTube cookie export read from standard input. |
| `doctor` | Check the tools, the cookies and the Navidrome connection. |
| `serve` | Run the web interface. |

In a checkout, use `cargo run --locked --` in place of `music-sync`. Each command accepts `--help`. The full list is in [docs/cli.md](docs/cli.md).

## Web interface

The web interface listens on `127.0.0.1:17835` by default. It has no login, so keep it on your local network and never forward the port. See [docs/deployment.md](docs/deployment.md#web-interface) and the [frontend design contract](frontend/DESIGN.md).

## Configuration

Everything is set with environment variables, and the defaults work for most setups. In Docker, the image and the compose file set what is needed. When you run from source, the ones you are most likely to set are `MUSIC_SYNC_STATE_DIR`, `MUSIC_SYNC_MUSIC_DIR`, `MUSIC_SYNC_BIND` and `MUSIC_SYNC_ALLOWED_HOSTS`. The full list is in [docs/configuration.md](docs/configuration.md).

## Documentation

- [CLI reference](docs/cli.md): all commands.
- [Configuration](docs/configuration.md): every environment variable.
- [Deployment](docs/deployment.md): web interface, Docker, Navidrome, and systemd.
- [Development](docs/development.md): checks, lints, and tests.
- [Architecture](docs/architecture.md): boundaries, sync rules, and the decisions behind them.
- [Roadmap](docs/roadmap.md): status, acceptance conditions, and open checks.
- [Security](docs/security.md): credentials, cookies, logs, LAN mode, and the container.
- [Acceptance](docs/acceptance.md): manual and live checks.
- [Skills](docs/skills.md): the project skills and the third-party material they use.
- [Frontend design](frontend/DESIGN.md): the UI contract.
- [Context](CONTEXT.md): project context and vocabulary.

## License

GNU General Public License v3.0 only. See [LICENSE](LICENSE).
