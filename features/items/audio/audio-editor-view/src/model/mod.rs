//! The editor's pure half: which tracks are shown, what plays on each, and
//! what every gesture does.

pub mod asking;
pub mod cuts;
#[cfg(test)]
mod cuts_tests;
pub mod hits;
pub mod judging;
pub mod lines;
pub mod look;
pub mod overview;
pub mod pins;
pub mod pointer;
pub mod quantise;
pub mod shown;
#[cfg(test)]
mod tests;
pub mod touch;

pub use shown::{Mic, Shown, playing, shown, sounding};
