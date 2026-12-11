//! Old Studio's golden template, whole, as data, and preparing a project
//! with it.
//!
//! - [`golden.styx`](../golden.styx) is the template: the instrument
//!   vocabulary names are filed by (every group, pattern, exclusion, field
//!   and value of `dynamic_template::default_config()` at old Studio's
//!   `6985ad98f`), the bus tree they feed (`BUS_TREE`), each group's colour,
//!   icon and bus, and what preparing does past filing ([`file::Mix`]:
//!   chains, the kit's and vocals' returns, gates, levels found by
//!   listening). [`golden`] reads it, [`text::to_text`] writes it back.
//! - [`Golden::template`] is it as a `track_template::TrackTemplate`.
//! - [`effects`] maps old Studio's plug-ins and their parameters (by name
//!   and value text) onto the rewrite's effect ids and parameter indexes;
//!   what can't be mapped is marked unavailable, with why, never dropped.
//! - [`prepare`] is preparing a project: the project and the template in,
//!   one list of ordinary project actions out (one undo step), the same
//!   project prepared again giving none.

pub mod effects;
pub mod file;
pub mod guide;
pub mod listen;
pub mod prepare;
mod template;
pub mod text;

pub use file::Golden;
pub use prepare::{Heard, ItemAudio, PrepareError, Prepared, mute_guide, prepare, prepare_with};
pub use template::TemplateProblem;

/// The file as shipped.
pub const GOLDEN_STYX: &str = include_str!("../golden.styx");

/// The golden template as shipped. Whoever prepares reads it once, at
/// start, and keeps it.
pub fn golden() -> Golden {
    text::from_text(GOLDEN_STYX).expect("golden.styx is the crate's own and its test reads it")
}

#[cfg(test)]
mod tests;
