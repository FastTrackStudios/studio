//! Keyflow text parsing and highlighting helpers.
//!
//! This crate provides the text parser and related utilities that were
//! split out of `chord-chart`.

pub mod chart;
pub mod chord {
    pub(crate) use chord_chart::chord::*;
}
pub mod key {
    pub(crate) use chord_chart::key::*;
}
pub mod metadata {
    pub(crate) use chord_chart::metadata::*;
}
pub mod parsing {
    pub(crate) use chord_chart::syntax::parsing::*;
}
pub mod primitives {
    pub(crate) use chord_chart::primitives::*;
}
pub mod sections {
    pub(crate) use chord_chart::sections::*;
}
pub mod time {
    pub(crate) use chord_chart::time::*;
}

#[cfg(feature = "highlighting")]
pub mod highlighting {
    pub(crate) use chord_chart::syntax::highlighting::*;
}

pub mod api;

/// When each bar is played, in seconds of the chart's recording.
pub mod bar_times;
/// Barlines a person puts on a bar: `\doubleBar`, `\finalBar`, `\dashedBar`.
pub mod barlines;
/// Layout breaks: `\break`, `\pageBreak`.
pub mod breaks;
/// Multi-measure rests: `R1*4`.
pub mod rests;

/// How far a first ending goes (`[1] C | D :|`): up to its repeat.
pub mod endings;
/// Put an LRC's lyrics into a chart as timed `[lyrics lrc]` lanes.
pub mod lyric_lane;

/// IDE engine: structured diagnostics, completion, hover.
///
/// See module docs for the design. Powers both the in-process Dioxus editor
/// and the future LSP server.
pub mod ide;
