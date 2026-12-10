# Security and operations design

The Git path guard, offline Gitleaks scan, and runtime controls are implemented. Verify them with the repository checks below.

## Credentials and configuration

Prefer environment variables for non-secret settings and secret files via `_FILE` configuration for credentials. Docker Compose secrets are mounted files, not a general encrypted secret store ([Docker Compose secrets](https://docs.docker.com/compose/how-tos/use-secrets/)); systemd credentials provide a corresponding service pattern ([systemd credentials](https://systemd.io/CREDENTIALS/)). Keep credentials outside the repository and outside media/indexed trees, use restrictive directory/file modes (0700/0600 where applicable), create atomically, and never echo values, include them in errors, or put them in agent context, docs, examples, or logs. For the owner's explicitly opt-in temporary live test only, the root `youtube-cookies.txt` path is Git-ignored and must be mode `0600`; regular use should set `MUSIC_SYNC_YOUTUBE_COOKIES_FILE` to a file outside the repository.

Cookie import accepts stdin or an editor flow (`music-sync cookies import --stdin|--editor`); `cookies status` reports whether the configured file is readable. Editors can retain swap, undo, or cache data, so use a private scratch directory, restrictive permissions, and cleanup. Do not put cookie contents in command arguments or shell history. Treat cookies as optional and only use them when needed. The Web UI can also import cookies through `PUT /api/settings/cookies`, which stores a Netscape export through the same code path as `cookies import`. It rejects content without the Netscape header and control characters, caps the size at 512 KiB, creates the credentials directory with mode 0700, writes the file atomically with mode 0600, zeroes the request buffer afterwards, and never echoes, logs, or returns the content. The browser reads a chosen file locally and sends only its text, and a pasted export is cleared from the form after saving. After a successful run, cookies that YouTube rotated are written back to the configured file only when no "cookies are no longer valid" warning was reported, the configured file is unchanged since it was copied, the copy has a Netscape header, and no previously stored cookie name was lost. The replacement is atomic, uses mode 0600 and a temporary name matching the Git-ignored cookie pattern, and its effect on session expiry is unverified.

For subprocesses, validate YouTube URLs and canonical IDs, pass argument arrays without a shell, set an explicit working directory and environment, avoid ambient config/plugins, enforce timeouts and output bounds, and classify throttling, authentication, transient, and permanent failures. Use conservative global pacing and persistent backoff. Never run untrusted extraction scripts automatically. The info JSON that a download reuses through `--load-info-json` can carry per-format request headers, so it is written only to a private temporary directory outside the media tree, is never logged, and is removed after the download. The yt-dlp cache is a private persistent directory, `<state dir>/yt-dlp-cache`, with mode 0700; it holds player and signature data rather than credentials.

Claude Code agent sessions are guarded as well: `.claude/settings.json` denies reads of cookie, `.env`, and runtime database files, and a PreToolUse hook blocks shell commands that would print them.

### Navidrome publishing

Publishing is disabled unless `MUSIC_SYNC_NAVIDROME_PUBLISH=1`. It also requires `MUSIC_SYNC_NAVIDROME_URL`, `MUSIC_SYNC_NAVIDROME_LIBRARY_PREFIX`, and credentials: either `MUSIC_SYNC_NAVIDROME_API_KEY_FILE`, or `MUSIC_SYNC_NAVIDROME_USER` plus `MUSIC_SYNC_NAVIDROME_PASSWORD_FILE`. Read credentials from protected files, not command-line arguments. `MUSIC_SYNC_NAVIDROME_JELLYFIN_TOKEN_FILE` is optional and enables the Jellyfin-compatible playlist-cover upload path where supported. Playlist covers otherwise stay in the local app cache; a pre-existing custom remote cover is not overwritten.

Navidrome settings can also be entered in the Web UI, on Settings → Connections. A password, API key, or Jellyfin token is written to `<state>/credentials/navidrome-password`, `navidrome-api-key`, or `navidrome-jellyfin-token`, with mode 0600, through a temporary file and a rename. The API never returns these values. Its view reports only `*_stored` booleans. The request buffers are zeroed after use. A setting that an environment variable sets cannot be changed in the UI (HTTP 409, "Set by environment variables."). Changing the stored Navidrome URL removes the stored user and all three secrets. `DELETE /api/settings/navidrome` forgets the stored connection. `POST /api/settings/navidrome/check` sends a read-only `ping` to Navidrome. The UI calls it only when Connections opens, after a save, and on the refresh button, not on the 60 s background refresh. Enabling publishing is refused with HTTP 400 unless the URL, the library prefix, and a sign-in are set. Publishing to the remote server stays unverified, as described above.

The owner's existing Navidrome server is remote and shares no media mount with the local NixOS machine. Do not enable publishing until the server version, library path mapping, file transport, and account permissions have been verified. A successful API connection alone does not establish that the server can access local media paths. `doctor` may ping Navidrome when a URL is configured, even when publishing remains disabled. Playlist files under `_playlists` contain only library-relative paths and are written with mode 0644, so the media server's user can read them.

### Web API exposure and LAN mode

The web service listens on `127.0.0.1` unless `--bind` or `MUSIC_SYNC_BIND` sets another address. `0.0.0.0` opens the interface to the local network. The web UI and API have no login, so anyone who can reach the port can read the library, start syncs, change settings, import cookies, and browse folders on the service host. Plain HTTP on the LAN is not encrypted. Use LAN mode only on a trusted network, and do not forward the port to the internet.

The request guard in `crates/music-sync/src/web/guard.rs` (`local_request`, `on_local_network`, `known_host`) refuses peers outside loopback, private (10/8, 172.16/12, 192.168/16), link-local, and IPv6 unique-local and link-local ranges, including IPv4-mapped forms. It accepts a Host that is an IP address, `localhost`, or a name listed in `--allowed-host` or `MUSIC_SYNC_ALLOWED_HOSTS`. Other names are refused, so DNS rebinding stays blocked. The Origin must be same-origin, and `Sec-Fetch-Site: cross-site` is refused. Tests: `the_local_network_reaches_the_interface_and_public_addresses_do_not` and `addresses_and_configured_names_are_hosts_other_names_are_not`. The CLI web test checks a LAN Host (200) and an unknown name (403).

Uploaded replacement files are accepted up to 2 GiB on their route only; other web routes keep a 2 MB body limit. The server streams an upload into a private temporary folder, `<state>/uploads/` with mode 0700, and removes the folder afterwards. Only the extension of the client's file name is kept, so the name is never used as a path. The folder must hold exactly one audio file.

The YouTube Music web API client sends no cookies and no `Authorization` or account headers. Its errors and notes never contain response text. See [architecture](architecture.md) for the fallback rules.

### Container hardening

`.github/workflows/image.yml` builds the image on every push to `main` and on manual dispatch, then pushes it to GitHub Container Registry. Every action is pinned by commit SHA. The workflow's default permission is `contents: read`, and the job uses `GITHUB_TOKEN` with `packages: write` only. Checkout does not persist credentials.

The image runs as UID 1000:1000. Compose sets the service's `user` to the Navidrome UID:GID so both containers can read the shared library. The compose file sets a read-only root filesystem, a tmpfs at `/tmp`, `cap_drop: ALL`, and `no-new-privileges`. Navidrome mounts the library read-only. The Docker build context is an allowlist (`.dockerignore`), so cookie and `.env` files are not copied into the image. `serve` stops on SIGTERM. A running sync stops with the process, and the store recovers it at the next start.

## Logs and repository hygiene

The yt-dlp reason line in the sync log is sanitised. It takes only the last `ERROR:` line of yt-dlp's stderr, or the last non-empty line when there is none. Query strings are dropped, `name=value` pairs are reduced to `name=…`, control characters are stripped, and the text is cut at 200 characters. Cookie headers, tokens, and raw yt-dlp output are still never logged.

The application writes a text sync log under the state directory. Keep useful progress while redacting sensitive data. Do not log cookie headers, tokens, raw subprocess environments, or raw verbose downloader output. Follow [OWASP logging guidance](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html): define sensitive fields, sanitize untrusted text, and keep operational events useful without exposing secrets.

The log is `<state dir>/sync.log` with mode `0600`, where the state directory is set by `MUSIC_SYNC_STATE_DIR`. The Web UI shows the path under **Settings → Sync log**. Use `tail -F <state dir>/sync.log` to follow rotation, or the journal of your service manager for service output. A configured cookie file indicates local file availability and private permissions. YouTube can still reject the session. The adapter classifies downloader errors separately from warnings and records cooldown on an explicit bot challenge.

Library-folder reports list problems with local file paths. By default the web API is bound to loopback, so these reports are local only. In LAN mode they are visible to any peer on the local network (see Web API exposure and LAN mode). The folder picker reveals folder names on the service host to the UI through `GET /api/folders`. It follows no symbolic links, skips non-UTF-8 names, and never returns file contents.

Clearing completed activity history is separate from log retention and sync state: it must leave the log file, catalog, and managed media untouched. Reject the clear request while the process lock indicates active work so a running sync cannot disappear from the activity view.

### Git path and content scanning

Keep real `.env` files, cookies, credentials, logs, and local state outside Git. `.env.example` may declare configuration keys with harmless placeholders. The [pre-commit hook](../.githooks/pre-commit) rejects recognized secret and runtime paths even if they were force-added. The [pre-push hook](../.githooks/pre-push) requires a clean history scan before sending refs. Enable both per clone with `git config --local core.hooksPath .githooks`.

Run `sh scripts/check-secrets.sh index` before committing and `sh tests/secret-scan.sh` to verify detection and full redaction. Index scanning reads Git blobs, including files marked binary, without including ignored cookie files. The checker uses Gitleaks 8.30.1 or its digest-pinned Podman image with networking disabled. History mode gives the container read-only access to the Git database. [Gitleaks](https://github.com/gitleaks/gitleaks) · [Upstream staged scan report](https://github.com/gitleaks/gitleaks/issues/2281)

If a credential was exposed, revoke or rotate it first, remove it from tracked content, and assess prior commits and other copies before sharing the repository. Keep reports free of values.

## Media integrity and recovery

Use a single sync writer/lock. Stage completed assets on the same filesystem but outside Navidrome's visible scan tree; validate/tag before atomic rename. Reconcile database records and files after interruption. Never delete local files automatically. Require complete playlist snapshots for membership removals and retain an auditable preview/history. Backups must cover database and managed files consistently; test restore before enabling unattended scheduling.

The library and staging directories are skipped when scanning. Uploaded replacement files are copied into the library only after the duplicate check, and the upload folder is removed afterwards. Library moves copy before they remove, and old files are deleted only after the new library location is active.

The Deezer cover lookup is on by default and can be disabled with `MUSIC_SYNC_DEEZER=0`. It sends only the artist and title to api.deezer.com, uses no credentials, and downloaded cover images are accepted only from the allowlisted i.ytimg.com and Deezer CDN hosts, size-capped and type-checked. The LRCLIB lyrics lookup is also on by default (`MUSIC_SYNC_LRCLIB=0` disables it) and sends title, artist, album and duration to lrclib.net, with no credentials.

LXC scheduling may use a persistent systemd timer. The Docker image runs `serve`, whose built-in schedule performs the syncs; do not run a second scheduler for the same state. Preserve the last known-good state on throttling and report when retry becomes eligible. Report expired credentials as an operator action and leave the playlist unchanged while the error persists.
