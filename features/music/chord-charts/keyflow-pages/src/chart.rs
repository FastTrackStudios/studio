//! The chart open in Keyflow, read as the page the engraved view draws and
//! edited by the same rule Session's chart is. Typed text is kept whether
//! it reads or not; what doesn't read is said by line, for the Text panel.
//!
//! - **A chart alone** (a `.kf`): its text is the chart.
//! - **A song's chart** (a `.session`): the song is the truth. Its chart is
//!   the typed document (`session_chart`), its sections the song's
//!   regions, its bars timed on the song's tempo map; an edit is the
//!   song's own actions, and saving writes the song.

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
    /// The song it's the chart of, when it came from a session.
    pub song: Option<Box<project::ProjectState>>,
    /// Where it came from (a file's path), where it's saved.
    pub from: String,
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
            song: None,
            from: String::new(),
        }
    }

    /// The chart of `song` (a session), as its typed chart writes it.
    #[must_use]
    pub fn of_song(title: impl Into<String>, song: project::ProjectState) -> OpenChart {
        let text = session_chart::open(&song)
            .map(|document| session_chart::text_of(&song, &document))
            .unwrap_or_default();
        OpenChart {
            title: title.into(),
            text,
            revision: 0,
            song: Some(Box::new(song)),
            from: String::new(),
        }
    }

    /// The tempo map its bars are timed on: the chart's own opening tempo
    /// and meter (a chart alone; joined, the song's).
    #[must_use]
    pub fn tempo(&self) -> TempoMap {
        if let Some(song) = &self.song {
            return song.tempo.clone();
        }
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
        if let Some(song) = &self.song {
            let actions = session_chart::edit(song, action)?;
            let after = song
                .apply_all(&actions)
                .map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
            let text = session_chart::open(&after)
                .map(|document| session_chart::text_of(&after, &document))
                .unwrap_or_default();
            self.song = Some(Box::new(after));
            self.text = text;
            self.revision += 1;
            return Ok(());
        }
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
            // A song's chart takes the text when it reads (its typed chart
            // read again, its ids kept); what's typed stays as typed.
            if let Some(song) = &self.song
                && chart_editing::page_of(&text, &song.tempo, &self.title).is_ok()
                && let Ok(actions) = session_chart::edit(song, &ChartAction::SetChartText { text: text.clone() })
                && let Ok(after) = song.apply_all(&actions)
            {
                self.song = Some(Box::new(after));
            }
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
