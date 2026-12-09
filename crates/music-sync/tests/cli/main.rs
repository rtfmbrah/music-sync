//! The `music-sync` binary run as the owner runs it, in a sandbox per test.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers fail the test with a panic"
)]
#![expect(
    clippy::too_many_lines,
    reason = "some tests follow one scenario from start to end"
)]

mod commands;
mod import;
mod support;
#[cfg(feature = "web")]
mod web;
