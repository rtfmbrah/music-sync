# Configuration

Music Sync reads its settings from environment variables. The defaults work for most setups. A value that is not set uses the default shown below.

The Web UI can set most of these values on Settings → Connections and Settings → Library. `MUSIC_SYNC_YTMUSIC_API` is not offered in the UI. The YouTube Music web API is always on unless that variable is `0`. A `youtube_music` value left in an older `settings.json` is ignored and dropped on the next save (`crates/music-sync/src/stored.rs`, test `keeps_settings_and_secrets_private`). Each value is read in this order: the environment variable, then the stored setting, then the default. An empty variable counts as unset. Stored settings live in `<state>/settings.json` with mode 0600. The file rejects unknown keys. Pacing values set in the UI are checked against their minimums: pace seconds at least 5, hourly budget at least 1, and cooldown seconds at least 60. A value set by an environment variable cannot be changed in the UI, and the UI reports that. Passwords and tokens are not kept in `settings.json`. See [security](security.md#navidrome-publishing). The loader is in `crates/music-sync/src/config.rs` (`var` module and `Config::load`), and the stored settings are in `crates/music-sync/src/stored.rs`.

## Paths

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_STATE_DIR` | `$XDG_STATE_HOME/music-sync`, or `~/.local/state/music-sync`. Holds the database, the log, and the yt-dlp cache. |
| `MUSIC_SYNC_MUSIC_DIR` | `Music` below the state directory. A folder stored in the catalog takes precedence. |
| `MUSIC_SYNC_STAGING_DIR` | The staging folder. Keep it on the same filesystem as the library. |
| `MUSIC_SYNC_YOUTUBE_COOKIES_FILE` | `credentials/youtube-cookies.txt` below the state directory. Use mode `0600`. |

## Tools

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_YT_DLP` | `yt-dlp`. Path to the executable. |
| `MUSIC_SYNC_FFMPEG` | `ffmpeg`. Path to the executable. |
| `MUSIC_SYNC_FFPROBE` | `ffprobe`. Used to read audio files, including uploaded replacements. |
| `MUSIC_SYNC_FPCALC` | `fpcalc`. Chromaprint, used for fingerprints. |

## Pacing

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_PACE_SECONDS` | `8`. Minimum seconds between provider requests. The minimum is 5. |
| `MUSIC_SYNC_HOURLY_BUDGET` | `250`. yt-dlp invocations per rolling hour. A download that reuses the inspection just before it is not counted. |
| `MUSIC_SYNC_COOLDOWN_SECONDS` | `1800`. Cooldown after provider throttling. The minimum is 60. |
| `MUSIC_SYNC_INTERVAL_SECONDS` | `21600`. Interval for `schedule`. The minimum is 60. |

## Lookups and playlist files

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_LRCLIB` | On. Set to `0` to disable the LRCLIB lyrics lookup. |
| `MUSIC_SYNC_DEEZER` | On. Set to `0` to disable the Deezer cover and genre lookup. |
| `MUSIC_SYNC_YTMUSIC_API` | On. Set to `0` to read everything through yt-dlp, as before. |
| `MUSIC_SYNC_PLAYLIST_FILES` | On. Set to `0` to stop writing `_playlists` files. |

## Web

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_PORT` | `17835`. Web port. |
| `MUSIC_SYNC_BIND` | `127.0.0.1`. Listen address. `0.0.0.0` opens the interface to the local network. |
| `MUSIC_SYNC_ALLOWED_HOSTS` | Empty. Comma-separated extra host names that may open the interface. |
| `MUSIC_SYNC_WEB_DIR` | `frontend/dist`. Built frontend directory. |

## Navidrome publishing

API publishing is off by default. It is separate from the playlist files. See [security](security.md#navidrome-publishing) before you turn it on.

| Variable | Default and purpose |
| --- | --- |
| `MUSIC_SYNC_NAVIDROME_PUBLISH` | Off. Set to `1` to enable API publishing. It also needs the URL, the library prefix, and credentials. |
| `MUSIC_SYNC_NAVIDROME_URL` | Unset. Navidrome base URL. |
| `MUSIC_SYNC_NAVIDROME_LIBRARY_PREFIX` | Unset. Path prefix of the library as Navidrome sees it. |
| `MUSIC_SYNC_NAVIDROME_API_KEY_FILE` | Unset. File that holds an API key. |
| `MUSIC_SYNC_NAVIDROME_USER` | Unset. User name for password login. |
| `MUSIC_SYNC_NAVIDROME_PASSWORD_FILE` | Unset. File that holds the password. |
| `MUSIC_SYNC_NAVIDROME_JELLYFIN_TOKEN_FILE` | Unset. Optional token for playlist cover upload. |

## Credentials

Keep credential files outside the repository, with mode `0600`. Import YouTube cookies with `music-sync cookies import --stdin` or `--editor`, and check them with `music-sync cookies status`. See [security](security.md) for how credentials, cookies and logs are handled.
