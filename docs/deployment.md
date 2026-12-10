# Deployment

This page covers running Music Sync on a server. The usual setup runs it in Docker, next to Navidrome.

## Web interface

`serve` listens on `127.0.0.1` by default and serves the built frontend from `frontend/dist`. Set `--bind IP`, or `MUSIC_SYNC_BIND`, to listen on another address. `0.0.0.0` opens the interface to the local network. Use that only on a trusted network, and never forward the port to the internet.

`--allowed-host NAME`, or `MUSIC_SYNC_ALLOWED_HOSTS`, accepts extra host names, separated by commas. The request guard refuses peers outside loopback and the private address ranges. It also refuses host names that are not on the list. See [security](security.md#web-api-exposure-and-lan-mode) for the details.

The web interface has no login. Anyone who can reach the port can read the library, change settings, and start syncs.

When the schedule is enabled in Settings, the web service runs it. It does not need a separate process.

## Docker

The [Dockerfile](../deploy/docker/Dockerfile) builds the frontend and the release binary. The runtime image is Debian slim, with FFmpeg, Chromaprint, yt-dlp, and Deno. The image runs `serve`, and its built-in schedule runs the syncs.

The state directory inside the container is `/data`. The library is `/data/Music`, and the staging folder is `/data/.music-sync-staging`. Staging must be on the same filesystem as the library, so both sit on the same volume. The compose file in [deploy/docker/compose.yaml](../deploy/docker/compose.yaml) sets `TZ` (default `Etc/UTC`). It also runs the container with a read-only root filesystem, a `/tmp` tmpfs, all capabilities dropped, and `no-new-privileges`. The Incoming folder is `/data/Music/Incoming`, inside the library, so no separate import mount is needed.

The container has no login. Keep its port on your local network, and keep it off the reverse proxy's network.

### Build locally

```sh
podman build -f deploy/docker/Dockerfile -t localhost/music-sync:latest .
```

Docker works the same way. The compose file uses `localhost/music-sync:latest` unless `MUSIC_SYNC_IMAGE` is set.

### Use the GHCR image

The [image workflow](../.github/workflows/image.yml) builds the image on every push to `main`. It publishes `ghcr.io/<owner>/<repo>:latest` and a `:sha-<short>` tag for each commit. To use it, set this in the `.env` file beside the compose file:

```sh
MUSIC_SYNC_IMAGE=ghcr.io/<owner>/<repo>:latest
```

Then run:

```sh
docker compose pull music-sync && docker compose up -d music-sync
```

A new GHCR package is private by default. Either make the package public in its GitHub package settings, or log in on the host with a token that can read packages:

```sh
docker login ghcr.io
```

### Update and roll back

Pull and start again to update. To roll back, set `MUSIC_SYNC_IMAGE` to a `ghcr.io/<owner>/<repo>:sha-<short>` tag from an earlier commit, then pull and start again.

The yt-dlp version is pinned by the `YT_DLP_VERSION` build argument in the Dockerfile. To update yt-dlp, change that value and rebuild.

Run only one scheduler for a state. Use the web schedule, or the systemd timers below, but not both.

## Navidrome

Music Sync writes one M3U file per playlist to `<library>/_playlists/<name>.m3u`. Single tracks get no file. Each file lists the downloaded tracks in playlist order. Navidrome imports these files when you start it with:

```sh
ND_AUTOIMPORTPLAYLISTS=true
ND_PLAYLISTSPATH=_playlists
```

Imported playlists are read-only in Navidrome, so edit them in Music Sync. To stop writing these files, set `MUSIC_SYNC_PLAYLIST_FILES=0`.

Live behaviour with Navidrome is not verified yet. Two checks are still open: that Navidrome 0.65 resolves the relative paths and uses the `#PLAYLIST` name, and that changes appear within the scan interval. API publishing is a separate path. It is two-way and off by default, and it must not be used together with playlist files. See [security](security.md#navidrome-publishing).

### Point Navidrome at the library

1. The library is `${MUSIC_SYNC_DATA_DIR}/Music` on the host. In the `.env`, set `MUSIC_SYNC_OUTPUT_DIR` to that folder; Navidrome's music volume uses this variable, as the comment in the compose file says.
2. Make sure Navidrome mounts it read-only as its music folder, for example `${MUSIC_SYNC_OUTPUT_DIR}:/music:ro` with `ND_MUSICFOLDER=/music`, and recreate the Navidrome container.
3. Run both containers with the same `PUID` and `PGID`, so Navidrome can read the files.
4. Start a full scan in Navidrome.
5. Copy the old music into the library's `Incoming` folder (copy, not move: files that were taken in leave the folder), then run `music-sync library incoming` or use Check now in Settings.
6. Keep the old library until Navidrome shows everything you expect.

Favourites and play counts in Navidrome may not carry over, because the file paths change.

## systemd

The templates in [deploy/systemd](../deploy/systemd) run `music-sync sync` from a service. The timer starts it every six hours. Use either these timers or the web schedule for a state, not both.
