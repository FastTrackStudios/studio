//! The song's chart: the Keyflow text a song is charted in, kept with the
//! song and shared with everyone in it (old: the session doc's `chart`,
//! or a `.kf` beside the song), and what reading it says.
//!
//! - [`SongChart`] and [`SongChartAction`]: the text, set or cleared, as
//!   document state.
//! - [`ChartSummary`] and [`ChartSection`]: what the song shows (old
//!   `SESSION_CHART`): written, or generated from the song's markers when
//!   nobody has charted it.
//! - [`ChartBar`], [`ChartPlace`] and [`place_at`]: where the chart is at a
//!   time (old `SESSION_CHART_AT`).
//! - [`ChartApplied`]: what laying a chart over the song came to (old
//!   `CHART_APPLY`).
//!
//! Laying a chart over the song is this contract's `set_chart` and, in the
//! same step, the tempo map, meter and sections the chart says as
//! ordinary `tempo.replace_tempo_map` and `marker` region actions; the
//! click, count and cues it generates are ordinary item actions. Working
//! those out needs the Keyflow parser (`keyflow-lang`, `chord-chart`, both
//! `std`), so it's an implementation's: this contract holds the text and
//! the values. Text that doesn't parse is refused there, before
//! `set_chart` (old `CHART_APPLY`: "Text that does not parse changes
//! nothing").
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The song's chart, as Keyflow text. None: nobody has charted it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongChart {
    #[serde(default)]
    pub text: Option<String>,
}

impl SongChart {
    /// The chart after `action`, or why it's refused.
    pub fn apply(&self, action: &SongChartAction) -> Result<SongChart, SongChartError> {
        match action {
            SongChartAction::SetChart { text } => {
                if text.trim().is_empty() {
                    return Err(SongChartError::EmptyChart);
                }
                Ok(SongChart { text: Some(text.clone()) })
            }
            SongChartAction::ClearChart => Ok(SongChart { text: None }),
        }
    }
}

/// Everything anyone can do to the song's chart. As JSON
/// `{"action": "set_chart", "text": "..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SongChartAction {
    /// The chart is `text` (what the chart editor commits as typing
    /// pauses; old `CHART_APPLY`, with the tempo and sections in the same
    /// step). Blank text is refused: that's `clear_chart`.
    SetChart { text: String },
    /// The song has no chart of its own: it shows one generated from its
    /// markers.
    ClearChart,
}

/// Why a chart action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SongChartError {
    #[error("a chart with no text: clear the chart instead")]
    EmptyChart,
}

/// Whose the chart a song shows is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartSource {
    /// Written: [`SongChart::text`].
    Chart,
    /// Generated from the song's markers because it has none: its sections
    /// and measure numbers, every bar slashes.
    Generated,
}

/// One section of the chart shown, as it numbers its bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChartSection {
    /// As the song names it (`Verse 1`).
    pub name: String,
    /// Its first bar's measure number: 1 is the first after the count-in.
    pub first_bar: i32,
    pub bars: u32,
}

/// The chart a song shows (old `SESSION_CHART`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChartSummary {
    pub source: ChartSource,
    #[serde(default)]
    pub title: String,
    /// The bars before bar 1.
    pub count_in: u32,
    pub sections: Vec<ChartSection>,
    /// The chart in Keyflow's language.
    pub text: String,
}

/// One bar as played, from the chart: a repeat's second pass is the next
/// bars along.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChartBar {
    /// As played: 1 the first after the count-in.
    pub bar: u32,
    /// The written bar it plays and which pass of it, when a written chart
    /// says (a generated one doesn't).
    #[serde(default)]
    pub written: Option<u32>,
    #[serde(default)]
    pub pass: Option<u32>,
    pub section: String,
    /// Seconds.
    pub start: f64,
    pub end: f64,
}

/// Where the chart is at a time (old `SESSION_CHART_AT`). No bar in a
/// count-in or past the end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChartPlace {
    pub at: f64,
    pub source: ChartSource,
    #[serde(default)]
    pub bar: Option<ChartBar>,
}

/// Where the chart is at `at` seconds, given its played bars in time order:
/// the bar holding `at` (from its start, up to its end).
pub fn place_at(bars: &[ChartBar], source: ChartSource, at: f64) -> ChartPlace {
    let bar = bars.iter().find(|bar| bar.start <= at && at < bar.end).cloned();
    ChartPlace { at, source, bar }
}

/// What laying a chart over a song came to (old `CHART_APPLY`'s answer).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChartApplied {
    pub sections: u32,
    pub bpm: f64,
    /// Where the song starts, seconds: after the count-in.
    pub song_start: f64,
}

/// The JSON Schema of [`SongChartAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SongChartAction)
}

#[cfg(test)]
mod tests {
    use alloc::{string::ToString, vec};

    use super::*;

    #[test]
    fn set_chart_keeps_the_text() {
        let chart = SongChart::default()
            .apply(&SongChartAction::SetChart { text: "VS 8".to_string() })
            .unwrap();
        assert_eq!(chart.text.as_deref(), Some("VS 8"));
    }

    #[test]
    fn set_chart_is_refused_for_blank_text() {
        assert_eq!(
            SongChart::default().apply(&SongChartAction::SetChart { text: " \n".to_string() }),
            Err(SongChartError::EmptyChart)
        );
    }

    #[test]
    fn clear_chart_leaves_none() {
        let chart = SongChart {
            text: Some("VS 8".to_string()),
        };
        assert_eq!(chart.apply(&SongChartAction::ClearChart).unwrap(), SongChart::default());
        assert_eq!(
            SongChart::default().apply(&SongChartAction::ClearChart).unwrap(),
            SongChart::default()
        );
    }

    fn bars() -> alloc::vec::Vec<ChartBar> {
        let bar = |n: u32, start: f64| ChartBar {
            bar: n,
            written: Some(1),
            pass: Some(n),
            section: "Chorus".to_string(),
            start,
            end: start + 2.0,
        };
        vec![bar(1, 4.0), bar(2, 6.0)]
    }

    #[test]
    fn the_place_is_the_bar_holding_the_time() {
        let place = place_at(&bars(), ChartSource::Chart, 6.0);
        assert_eq!(
            place.bar.map(|bar| (bar.bar, bar.pass)),
            Some((2, Some(2))),
            "a bar holds its start"
        );
        assert_eq!(place_at(&bars(), ChartSource::Chart, 1.0).bar, None, "the count-in has no bar");
        assert_eq!(place_at(&bars(), ChartSource::Chart, 8.0).bar, None, "nor past the end");
    }

    #[test]
    fn actions_and_reads_read_as_json() {
        let action: SongChartAction = serde_json::from_str(r#"{"action": "clear_chart"}"#).unwrap();
        assert_eq!(action, SongChartAction::ClearChart);
        assert_eq!(serde_json::to_string(&ChartSource::Generated).unwrap(), r#""generated""#);
        assert!(action_schema().as_object().is_some());
    }
}
