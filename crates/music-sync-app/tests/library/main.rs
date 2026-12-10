//! Library use cases against synthetic ports: moves, uploads, playlist files and tag refreshes.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers fail the test with a panic"
)]

mod moves;
mod playlists;
mod replacements;
mod support;
mod tags;
