//! Preparing a song by its template: its tracks filed into the template's
//! folders and buses, their chains, the levels found by listening, the
//! guide over its sections, and the chart beside it laid first; the guide
//! written again, or muted; tracks coloured by their names.
//!
//! - [`PrepareOptions`]: how to prepare (the chart, the guide's placement,
//!   the song's title).
//! - [`PrepareReport`] and [`ChartNote`]: what preparing did, as JSON too.
//! - [`SongTemplate`]: the service an app that prepares songs holds
//!   (Session's, not Ignition's); a test hands over `FakeSongTemplate`.
//!
//! Moved out of the engine (`studio-engine`'s `parts/template.rs` and
//! `parts/recolour.rs`) so an app without templates links none of it: the
//! chart reader, the guide, the template's effect chains.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use project::ProjectError;
use serde::Serialize;
use track::TrackId;

/// Where preparing finds the song's chart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ChartSource {
    /// None: the song is prepared as it is.
    #[default]
    None,
    /// The one `.kf` beside the file or session folder opened (its path).
    Beside(String),
    /// This Keyflow text.
    Text(String),
}

/// How to prepare: the chart, the guide's placement, the song's title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrepareOptions {
    pub chart: ChartSource,
    /// Old Studio's early MIDI placement for the guide, to match its
    /// renders: only the reference comparison asks for it.
    pub old_placement: bool,
    /// The song's title, for its region when the chart has none (the
    /// session folder's name); empty takes the chart file's name.
    pub title: String,
}

impl PrepareOptions {
    /// Prepared with the chart beside `opened` (a file, or a session
    /// folder), if there's one.
    pub fn beside(opened: impl Into<String>) -> PrepareOptions {
        PrepareOptions {
            chart: ChartSource::Beside(opened.into()),
            ..PrepareOptions::default()
        }
    }

    /// The same, for the song called `title`.
    #[must_use]
    pub fn titled(self, title: impl Into<String>) -> PrepareOptions {
        PrepareOptions {
            title: title.into(),
            ..self
        }
    }
}

/// What preparing did: how many actions it ran as one step, what became
/// of the song's chart, and what it found and couldn't carry.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PrepareReport {
    pub actions: usize,
    pub chart: ChartNote,
    pub notes: Vec<String>,
}

/// What became of the song's chart when it was prepared. As JSON
/// `{"chart": "applied", "file": ..., "sections": 2, ...}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "chart", rename_all = "snake_case")]
pub enum ChartNote {
    /// No chart: none asked for, or no `.kf` beside the song.
    NoChart,
    /// More than one `.kf` beside the song: none laid.
    SeveralCharts { files: Vec<String> },
    /// Laid over the song before its guide; with the synced lyrics
    /// beside it, when there's one `.lrc` there (`lyrics`).
    Applied {
        file: Option<String>,
        sections: u32,
        bpm: f64,
        song_start: f64,
        #[serde(default)]
        lyrics: Option<String>,
    },
    /// The song keeps this chart already (laid when it was prepared
    /// before): not laid again, so its sections and tempo as edited since
    /// stand.
    AlreadyLaid { file: Option<String> },
    /// The chart didn't read, or read with no bars (Keyflow reads almost
    /// any text, so a file that isn't a chart reads as one with no bars):
    /// nothing of it laid, the song prepared as it is.
    NotApplied { file: Option<String>, why: String },
}

/// Why preparing failed: the template's rule, or the project refusing a step.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TemplateError {
    #[error("{why}")]
    Template { why: String },
    #[error(transparent)]
    Refused(#[from] ProjectError),
}

impl TemplateError {
    /// Why, as a span's and a metric's field: which rule refused.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            TemplateError::Template { .. } => "template",
            TemplateError::Refused(_) => "project_refused",
        }
    }
}

/// A song prepared by its template, for the project open now.
// conformance:none. One implementation (the golden template's), its rules
// tested where they are (`golden-template`, `golden-prepare`) and through
// the engine's prepare tests; the fake only answers what it's told.
#[architect::service(fake)]
pub trait SongTemplate {
    /// Prepare the project open now, as `options` say, as one step (one
    /// undo takes it back). A project prepared already takes no step.
    fn prepare(&self, options: PrepareOptions) -> Result<PrepareReport, TemplateError>;

    /// The guide written again for the song as it is now (after its
    /// sections or tempo changed), as one step: how many actions it took.
    fn regenerate_guide(&self) -> Result<usize, TemplateError>;

    /// The guide's generated tracks muted, or heard again, as one step:
    /// how many changed.
    fn mute_guide(&self, muted: bool) -> Result<usize, TemplateError>;

    /// Tracks renamed since `before` (their names then) take their new
    /// name's colour from the template, unless it was chosen by hand;
    /// with `new_too`, every track with no colour is coloured by its name.
    /// One step: how many tracks were recoloured.
    fn recolour(&self, before: Vec<(TrackId, String)>, new_too: bool) -> Result<usize, ProjectError>;
}
