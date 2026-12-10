//! Sync use cases against synthetic ports: playlists, pacing, releases and replacements.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers fail the test with a panic"
)]
#![expect(
    clippy::too_many_lines,
    reason = "some tests follow one scenario from start to end"
)]

mod activity;
mod control;
mod covers;
mod enrichment;
mod pacing;
mod playlists;
mod releases;
mod replacements;
mod support;
