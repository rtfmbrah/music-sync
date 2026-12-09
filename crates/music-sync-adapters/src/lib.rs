mod artwork;
pub mod local;
mod lyrics;
pub mod navidrome;
mod scan;
pub mod store;
mod youtube;

pub use youtube::rejection_marker;

/// Rounds a number from a tool's JSON to a whole `u32`. Anything that is not a number in
/// that range is `None`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the range is checked before the cast"
)]
pub(crate) fn whole(value: f64) -> Option<u32> {
    let value = value.round();
    (0.0..=f64::from(u32::MAX))
        .contains(&value)
        .then_some(value as u32)
}
