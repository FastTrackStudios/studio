//! Where someone is in a song's chart (Keyflow's page and its text):
//! what they've selected on the engraved page and where their caret is in
//! the chart's text. Part of their [`crate::Presence`]: sent live, drawn
//! in their colour on everyone else's chart and text, never saved.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What's selected on a chart's page, in the chart's own units (bars and
/// beats from 1, sections from 1), never pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChartSelection {
    #[default]
    Nothing,
    Bar {
        bar: u32,
    },
    /// A beat of a bar, where a chord is typed.
    Beat {
        bar: u32,
        beat: u32,
    },
    /// Bars `from` to `to`, both in.
    Bars {
        from: u32,
        to: u32,
    },
    /// A section, by its label.
    Section {
        section: u32,
    },
}

/// Where someone is in the chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ChartPresence {
    #[serde(default)]
    pub selected: ChartSelection,
    /// Their caret in the chart's text, as a byte range (`from == to`: a
    /// caret, no selection); none while they aren't in the text.
    #[serde(default)]
    pub caret: Option<TextRange>,
}

/// A stretch of the chart's text, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct TextRange {
    pub from: u32,
    pub to: u32,
}
