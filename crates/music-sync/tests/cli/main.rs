//! The `music-sync` binary run as the owner runs it, in a sandbox per test.

#![cfg_attr(
    feature = "web",
    expect(
        clippy::too_many_lines,
        reason = "the web test follows one scenario from start to end"
    )
)]

mod commands;
mod support;
#[cfg(feature = "web")]
mod web;
