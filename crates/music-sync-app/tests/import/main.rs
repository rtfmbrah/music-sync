//! Import and library-move use cases against synthetic ports.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers fail the test with a panic"
)]
#![expect(
    clippy::too_many_lines,
    reason = "some tests follow one scenario from start to end"
)]

mod files;
mod moves;
mod playlists;
mod replacements;
mod support;
mod tags;
