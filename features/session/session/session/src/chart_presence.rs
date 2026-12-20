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
    /// Their pointer over the page; none while it's elsewhere.
    #[serde(default)]
    pub pointer: Option<ChartPointer>,
}

/// Where someone's pointer is over a chart's page, in the chart's units:
/// the bar it's nearest and how far across and down that bar, in
/// thousandths (0 to 1000 inside it; beyond, between systems). The same
/// place on every screen, at any zoom or width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ChartPointer {
    pub bar: u32,
    pub across: i32,
    pub down: i32,
}

/// A stretch of the chart's text, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct TextRange {
    pub from: u32,
    pub to: u32,
}
