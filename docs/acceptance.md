# Acceptance fixtures

Repository tests and routine verification use synthetic fixtures and stay offline. These owner-provided references are reserved for explicitly opt-in live checks. A cookie-authenticated metadata-only run on 2026-12-06 verified the playlist counts below and found 34 video IDs appearing in multiple lists. Counts can change. Public visibility and track-level remix classifications were outside that run. The owner identifies Playlist A as the remix-heavy list. Playlist names and IDs are not recorded in this repository.

Use the canonical playlist URLs below without tracking query parameters:

| Playlist | Count | Canonical URL |
| --- | ---: | --- |
| Playlist A (remix-heavy) | 437 | `https://music.youtube.com/playlist?list=PLAYLIST_ID` |
| Playlist B | 217 | `https://music.youtube.com/playlist?list=PLAYLIST_ID` |
| Playlist C | 86 | `https://music.youtube.com/playlist?list=PLAYLIST_ID` |
| Playlist D | 47 | `https://music.youtube.com/playlist?list=PLAYLIST_ID` |

The owner may set a local `youtube-cookies.txt` at the repository root for temporary testing. It must remain ignored by Git and have mode `0600`; never read its values into documentation or logs. Prefer `MUSIC_SYNC_YOUTUBE_COOKIES_FILE` pointing to a file outside the repository for regular use. Live checks should make only the explicitly requested reads and must not mutate YouTube playlists.

Acceptance scenarios should cover complete snapshots, repeated occurrences, overlap across playlists, unavailable items, changed ordering, and suspiciously reduced results. Any unresolved or ambiguous source match, and any proposed remix/version substitution, requires owner approval. Do not invent track or playlist titles when a live check is not run.

The local application acquired one track from Playlist A with the supplied cookies. FFprobe verified one Opus audio stream. The smoke check used a disposable library. Against an isolated Navidrome 0.65.0 container, the CLI waited for a synthetic M4A to be indexed, published both occurrences of the same track using one file, and preserved a subsequent Navidrome edit that removed one occurrence. A separate local test uploaded a playlist cover to a known empty slot and confirmed a second upload was rejected. See the [opt-in cover test](../crates/music-sync-adapters/tests/navidrome_live.rs).

The local Playlist A run on 2026-12-07 enumerated 437 entries and acquired one track. The next track produced an unavailable-video error and a stale-cookie warning. A separate public metadata request confirmed the same track was unavailable. The original error classifier reported the warning as the fatal error and stopped the sync. After correction, a live test limited to the first three entries kept entry two pending, acquired entries one and three, and returned the partial status. It used disposable state. Later live jobs showed generic cooldown wording shared by local-budget exhaustion and upstream throttling, so the original cause is unproven. In the current catalog state, the persisted global cooldown deadline is `cooldown_until=0`; code sets it for upstream HTTP 429 or explicit verification and does not clear it automatically. No persisted upstream cooldown is present in this catalog, so the reports are consistent with the local rolling budget. The local default is 250 yt-dlp invocations per rolling hour (raised from 100 on 2026-12-08) with an eight-second minimum interval; both settings are configurable. Playlist reads, inspections, optional searches or verification, and downloads all count. This is not a limit of 100 songs or HTTP requests, and actual provider limits vary. Workspace, architecture, CLI-only, and narrow regression checks passed locally. The full live playlist imports remain incomplete and have not passed acceptance.

## Settings live log

Manual user acceptance for the English web UI. Use local disposable state and generate ordinary sync activity; no live provider or remote service is required.

1. Open **Settings → Sync** (`/settings/sync`) while the local service is running. Confirm the recent log lines appear and the configured log file path is shown.
2. Generate enough log activity to exceed the display limit. Confirm the panel stays bounded and shows recent lines, while the path remains available to inspect the complete file.
3. Leave the panel open during sync activity. Confirm it refreshes automatically with new lines.
4. Select **Pause** and generate more activity. Confirm the displayed lines stop changing while paused. Select **Resume** and confirm refreshing continues and new lines appear.
5. If the log file is rotated or temporarily unavailable, confirm the UI remains usable and communicates an empty/unavailable state without losing the path.

These steps describe expected behavior; they are not a record that the UI has passed manual acceptance.

## Responsive navigation, schedule, and activity history

Manual acceptance for the English web UI. These checks are outstanding until run and recorded.

1. On a desktop viewport, confirm the sidebar fills the available viewport height and remains usable while the main content scrolls.
2. At a mobile width, confirm navigation moves to a bottom bar and does not cover page content or primary actions. Repeat at a small landscape viewport and check for horizontal overflow or clipped controls.
3. In Settings, confirm the persisted sync schedule starts disabled, supports a numeric interval with minutes, hours, and days, and rejects values below 60 seconds or above 30 days. After saving, reload the page and verify enabled state, interval, schedule status, and next-run time remain accurate. Confirm saving settings persists the new deadline and first scheduled job record atomically. With recurring scheduling disabled, confirm no recurring sync starts, while a separately persisted one-off continuation paused by pacing runs only after its local budget and provider deadlines. Verify its original source scope survives restart and separate pending scopes remain distinct. Confirm cookie refresh alone does not clear provider cooldown, and an ordinary error on continuation does not enqueue another retry. Exercise an enabled recurring run using disposable state and verify the existing process lock prevents overlapping mutations.
4. In Activity, distinguish active work from completed history and inspect job details and failure states. Confirm history clearing requires an explicit confirmation, does not remove or truncate the sync log file, and retains sync state and media. While a sync is active, confirm the clear action is refused or unavailable and that the active job remains visible.

These steps describe expected behavior; they are not a record that the UI has passed manual acceptance.

## Remaining project acceptance

- **Cookie-protected real playlists:** using owner-authorized local credentials and disposable state, complete the four configured playlist imports, then repeat a sync. Expect complete snapshots to reconcile, shared IDs to reuse assets, unavailable entries to remain pending, suspicious shrinkage to require review, and no writes to the upstream playlists. For candidate approval, confirm that approving one suggestion atomically dismisses the other suggestions for the same original source. Keep cookie values out of logs and documentation.
- **Navidrome after transport is verified:** first establish the installed server version, account/playlist ownership, path mapping, and a safe file transport. In an isolated or explicitly authorized target, verify indexing before publication, ordering, duplicates, clearing, client edits, and preservation of existing artwork. Do not enable writes to the existing remote service before its transport and authorization are established.
- **Lyrics and remixes:** with selected real tracks and a target player, verify that matching lyrics are embedded/rendered and that remix, live, and alternate versions retain their identity. Expect ambiguous replacements to require explicit review.
- **Unattended operation:** on the owner's NixOS machine with disposable or backed-up state, verify the persisted `serve` schedule's interval, status and next run, restart recovery, and backup restore before relying on unattended runs. Separately verify standalone CLI systemd scheduling with the web scheduler disabled. Confirm failures remain visible and local assets are preserved.
