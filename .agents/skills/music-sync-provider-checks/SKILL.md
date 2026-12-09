---
name: music-sync-provider-checks
description: Checks changes to yt-dlp, FFmpeg, Navidrome, metadata providers, and cookie import in Music Sync with synthetic inputs and controlled external calls.
---

# Music Sync Provider Checks

Read the relevant sections of the [security rules](../../../docs/security.md) and the [architecture](../../../docs/architecture.md). Check version-dependent claims against the linked primary sources, and record the version you checked.

- In tests, use a replacement process or a local HTTP stub for each adapter. For yt-dlp, keep a complete list, a partial result, a timeout, and a rate limit as separate results. For Navidrome, check scan delay, order, and empty playlists against the chosen API behaviour.
- For changes to errors and logs, run a test with synthetic values in the cookie, in URL parameters, and in provider output. Check that stdout, stderr, and the log file stay free of those test values.
- For an approved live test, use only a track or playlist that the owner chose and local credential files. Keep the number of requests small, and record times, exit status, and sanitised error categories. Do not copy target values for YouTube limits or real provider responses into fixtures.
