//! The chart open in Keyflow: its text, the one truth, read as the page the
//! engraved view draws and edited by the same rule Session's chart is
//! (`chart_editing::edit_text`). Typed text is kept whether it reads or
//! not; what doesn't read is said by line, for the Text panel.

use chart::{ChartAction, ChartPage, ChartRefusal};
use keyflow_lang::text::ide::{Severity, analyze};
use tempo_map::{TempoMap, TimeSignature};

/// A chart open for editing.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenChart {
    /// What it's called when the chart doesn't say.
    pub title: String,
    /// The chart as Keyflow text.
    pub text: String,
    /// Counts every change: the page's geometry is read again on each.
    pub revision: u64,
}

/// Something in the text that doesn't read, or should be looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// From 1.
    pub line: u32,
    pub message: String,
    /// An error: the chart doesn't read until it's fixed. Else a warning.
    pub error: bool,
}

impl OpenChart {
    #[must_use]
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> OpenChart {
        OpenChart {
            title: title.into(),
            text: text.into(),
            revision: 0,
        }
    }

    /// The tempo map its bars are timed on: the chart's own opening tempo
    /// and meter (a chart alone; joined, the song's).
    #[must_use]
    pub fn tempo(&self) -> TempoMap {
        let opening = chart_editing::page_of(&self.text, &TempoMap::default(), &self.title).ok();
        let bpm = opening.as_ref().and_then(|page| page.tempo).map_or(120.0, f64::from);
        let (numerator, denominator) = opening.map_or((4, 4), |page| page.meter);
        TempoMap::constant(
            bpm,
            TimeSignature {
                numerator: numerator.into(),
                denominator: denominator.into(),
            },
        )
    }

    /// The page the engraved view draws.
    ///
    /// # Errors
    ///
    /// The text doesn't read, as the parser says.
    pub fn page(&self) -> Result<ChartPage, String> {
        chart_editing::page_of(&self.text, &self.tempo(), &self.title)
    }

    /// `action` done to the chart: the engraved view's edits, the palette's.
    ///
    /// # Errors
    ///
    /// The rule refused it (no such bar, not a chord…); nothing changed.
    pub fn apply(&mut self, action: &ChartAction) -> Result<(), ChartRefusal> {
        let text = chart_editing::edit_text(&self.text, action)?;
        if text != self.text {
            self.text = text;
            self.revision += 1;
        }
        Ok(())
    }

    /// The Text panel's typing: kept as typed, read or not.
    pub fn type_text(&mut self, text: String) {
        if text != self.text {
            self.text = text;
            self.revision += 1;
        }
    }

    /// What doesn't read in the text, by line, errors first.
    #[must_use]
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems: Vec<Problem> = analyze(&self.text)
            .diagnostics
            .into_iter()
            .filter(|found| matches!(found.severity, Severity::Error | Severity::Warning))
            .map(|found| Problem {
                // From where it starts in the text: a whole-chart error says line 0.
                line: line_of(&self.text, found.range.start),
                message: found.message,
                error: found.severity == Severity::Error,
            })
            .collect();
        // What the page refuses (a section's bars against its header) the
        // forgiving analysis may not say: it's an error all the same.
        if let Err(why) = self.page()
            && !problems.iter().any(|problem| problem.error && problem.message == why)
        {
            problems.push(Problem {
                line: section_line(&self.text, &why),
                message: why,
                error: true,
            });
        }
        problems.sort_by_key(|problem| (!problem.error, problem.line));
        problems
    }
}

/// The line (from 1) byte `at` of `text` is on.
fn line_of(text: &str, at: usize) -> u32 {
    let at = at.min(text.len());
    let before = text.get(..at).unwrap_or(text);
    u32::try_from(before.matches('\n').count() + 1).unwrap_or(u32::MAX)
}

/// Where the section a refusal names (`Section Intro has …`) is headed,
/// else line 1.
fn section_line(text: &str, why: &str) -> u32 {
    let named = why
        .strip_prefix("Section ")
        .and_then(|rest| rest.split(" has ").next())
        .unwrap_or_default()
        .to_lowercase();
    let short = match named.as_str() {
        "intro" => "in",
        "verse" => "vs",
        "pre-chorus" | "prechorus" => "pre",
        "chorus" => "ch",
        "bridge" => "br",
        "instrumental" => "inst",
        "interlude" => "int",
        "outro" => "out",
        other => other,
    };
    text.lines()
        .position(|line| {
            let first = line.split_whitespace().next().unwrap_or_default().to_lowercase();
            !named.is_empty() && (first == short || first == named || line.to_lowercase().starts_with(&format!("[{named}")))
        })
        .map_or(1, |n| u32::try_from(n + 1).unwrap_or(u32::MAX))
}
