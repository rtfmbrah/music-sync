# Project context

**Status:** scope agreed; implementation underway. The first complete deliverable includes all agreed functionality, including the optional Vue UI. It runs only on the owner's NixOS machine until complete. There are no V1/V2 release milestones.

## Purpose

Build a local music-library synchronization tool that manages YouTube track and playlist links, acquires and tags audio, maintains a Navidrome-compatible library, and provides a CLI plus optional Vue/shadcn-vue UI. The UI is part of the complete feature scope, not a later release. The service defaults to loopback and is for the owner's NixOS machine; no deployment elsewhere is planned before all features are complete.

## Vocabulary and invariants

- **Source item:** a YouTube video/track identity. A source ID is not a recording identity or a local file identity.
- **Playlist membership:** an ordered occurrence of a source item. The same item can occur more than once or in multiple playlists; keep positions distinct from deduplicated media assets.
- **Recording identity:** the underlying performance/version. Preserve remixes, live versions, and alternate edits. Similar titles and fingerprints alone cannot establish identity.
- **Release:** a named edition of an album or single. The same recording can occur on different releases with different artwork, disc and track positions, or album metadata. Keep release identity separate from recording identity and file reuse.
- **Library asset:** a managed local media file, with metadata and artwork provenance. Never automatically delete a local asset as a result of a playlist sync.
- **Complete snapshot:** a fully retrieved playlist state. Only a complete snapshot can establish intentional membership removal. Missing items, unavailable items, and partial retrieval are not removal evidence.
- **Sync:** reconcile a complete desired playlist snapshot against stored membership and library state. Removal means playlist membership removal only.
- **Candidate replacement:** a suggested recording for an unavailable source item. Require evidence and an explicit confidence/approval policy; uncertainty must not silently replace a recording.

## Proposed shape

Prefer a Rust modular monolith with SQLite and a CLI/library boundary. Keep domain and use cases independent of HTTP, CLI presentation, and persistence details. Use typed trait boundaries and explicit mapping in adapters; do not create a type for every layer without a reason. The `serve` REST process and optional Vue frontend are included in the complete scope and use the same application library. See [architecture](docs/architecture.md).

Plan for Proxmox LXC or Docker deployment, configurable paths and settings, and a Nix development environment. The actual deployment target, mount layout, and current-library migration are open questions.

The system should make sync progress and failures understandable with colored terminal output and rotating text logs, track library counts/tree/sync status, and support embedded tags, artwork, and lyrics. The existing Navidrome service is the owner's remote instance; there is no shared media mount. Its version, API behavior, and a safe transport for remote files must be verified before integration writes. No actual writes to that service are authorized by the scope decision. See [acceptance fixtures](docs/acceptance.md).

## Planning guardrails

Keep repository fixtures synthetic and offline by default. Owner-authorized live YouTube checks may be opt-in and use the local cookie file only; never commit or expose its contents. Keep the existing Git safeguards. Verify each behavior as implementation lands and update the roadmap; do not imply planned commands or checks already work.
