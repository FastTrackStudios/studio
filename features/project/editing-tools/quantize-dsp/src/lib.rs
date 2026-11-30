//! Editing a recorded performance's timing and dynamics, for any group of
//! tracks cut as one: which line each event goes to, what moves together,
//! where the fills are, a section's groove, the played part matched to the
//! written one, the takes ranked for a stretch, where two takes meet, and
//! leveling a stretch of a part.
//!
//! Ported from old Studio's `editing` crate (`crates/studio-engine/analysis/editing`
//! at `6985ad98f`, its tests restored from `b79cf3475^`), its algorithms
//! unchanged. Its drum knowledge is data now: a class's slot bank comes from
//! the preset ([`fills::Bank::of`]) and what makes a fill from
//! [`fills::FillRules`] ([`fills::FillRules::drums`] has the old rules).
//! The settings and scope are the `editing` contract's.
//!
//! Nothing here reads or writes a project: times are seconds (or beats,
//! for the groove), and the caller brings the grid (`line_of`).

#![forbid(unsafe_code)]

pub mod comp;
pub mod fills;
pub mod groove;
pub mod level;
pub mod quantize;
pub mod seam;
pub mod written;

#[cfg(test)]
mod plain_tests;
