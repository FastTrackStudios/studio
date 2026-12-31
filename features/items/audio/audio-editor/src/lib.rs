//! What one window's audio editor shows: where it looks ([`Camera`]), the
//! tool in hand, whether the edit or the recording under it is on show,
//! which tracks are edited on their own, and the quantise bar's settings.
//! **View state**, a window's own: never stored in the project, sent to
//! anyone, or undone.
//!
//! Every change is an [`AudioEditorAction`], decided by one pure
//! [`AudioView::apply`]: a button, a key and the wheel send the same
//! action. What an edit does to the audio is not here: that's ordinary
//! `item` actions and the `editing` contract's requests.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod camera;
mod keys;
#[cfg(test)]
mod tests;

use alloc::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

pub use camera::{Camera, Extent, GAIN, LANE, MAX_ZOOM};
pub use keys::AudioKey;

/// What the pointer does to the audio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditTool {
    /// Selects and moves hits, drags edges and fades.
    #[default]
    Pointer,
    /// Cuts where it's pressed.
    Slice,
    /// Slides the audio under a slice's edges.
    Slip,
    /// Drags a slice's nearest edge.
    Trim,
    /// Draws a fade in or out from a slice's nearest end, or a crossfade
    /// over a seam.
    Fade,
    /// Shapes an item's line ([`Line`]): its points moved, added and picked,
    /// or, on a volume with none, its gain.
    Level,
    /// Draws that line by hand.
    Draw,
    /// Pins the sound of an item and drags it into time.
    Stretch,
}

impl EditTool {
    pub const ALL: [EditTool; 8] = [
        EditTool::Pointer,
        EditTool::Slice,
        EditTool::Slip,
        EditTool::Trim,
        EditTool::Fade,
        EditTool::Level,
        EditTool::Draw,
        EditTool::Stretch,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            EditTool::Pointer => "Pointer",
            EditTool::Slice => "Slice",
            EditTool::Slip => "Slip",
            EditTool::Trim => "Trim",
            EditTool::Fade => "Fade",
            EditTool::Level => "Level",
            EditTool::Draw => "Draw",
            EditTool::Stretch => "Stretch markers",
        }
    }

    /// Whether it's the item's line it works on.
    #[must_use]
    pub const fn is_on_the_line(self) -> bool {
        matches!(self, EditTool::Level | EditTool::Draw)
    }
}

/// Which of an item's own envelopes the level and draw tools work on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// Its gain where it has no volume envelope.
    #[default]
    Volume,
    Pan,
    Mute,
    Pitch,
}

impl Line {
    pub const ALL: [Line; 4] = [Line::Volume, Line::Pan, Line::Mute, Line::Pitch];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Line::Volume => "Volume",
            Line::Pan => "Pan",
            Line::Mute => "Mute",
            Line::Pitch => "Pitch",
        }
    }
}

/// Which of a group's lanes its tracks play: what's heard is what's shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The edit, once there is one.
    #[default]
    Playing,
    /// What was recorded.
    Recorded,
}

/// How a quantise moves the audio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Cut before each hit, moved, crossfaded: every attack as recorded.
    #[default]
    Slice,
    /// Stretched between the hits: no cuts.
    Stretch,
}

/// The quantise bar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Quantise {
    /// A whole note's division: 16 a sixteenth, 12 an eighth triplet. None:
    /// the lines the playing itself is on, as the engine reads them.
    pub grid: Option<u32>,
    /// How late every other line is, percent of a step: 0 straight, 33 a
    /// triplet's shuffle.
    pub swing: f64,
    /// How much of each move is made, percent.
    pub strength: f64,
    /// A hit this near its line already stays, ms.
    pub leave_ms: f64,
    /// Play like this track instead of the grid.
    pub groove: Option<TrackId>,
    /// Use the selected track to choose lines instead of copying its feel.
    pub follow_reference: bool,
    pub method: Method,
}

impl Default for Quantise {
    fn default() -> Quantise {
        Quantise {
            grid: None,
            swing: 0.0,
            strength: 100.0,
            leave_ms: 3.0,
            groove: None,
            follow_reference: false,
            method: Method::Slice,
        }
    }
}

/// The grids the bar offers: straight and triplet, from a quarter to a
/// thirty-second.
pub const GRIDS: [(u32, &str); 8] = [
    (4, "1/4"),
    (6, "1/4T"),
    (8, "1/8"),
    (12, "1/8T"),
    (16, "1/16"),
    (24, "1/16T"),
    (32, "1/32"),
    (48, "1/32T"),
];

impl Quantise {
    fn fault(&self) -> Option<AudioEditorError> {
        let within = |value: f64, most: f64| (0.0..=most).contains(&value);
        if self.grid.is_some_and(|grid| grid == 0 || grid > 192) {
            Some(AudioEditorError::NoGrid)
        } else if !within(self.swing, 50.0) || !within(self.strength, 100.0) || !within(self.leave_ms, 100.0) {
            Some(AudioEditorError::OutOfRange)
        } else {
            None
        }
    }
}

/// What a recording is drawn as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Drawn {
    #[default]
    Waveform,
    /// Its frequencies, low to high, over time.
    Spectrum,
    /// The waveform over its frequencies.
    Both,
}

impl Drawn {
    #[must_use]
    pub const fn waveform(self) -> bool {
        matches!(self, Drawn::Waveform | Drawn::Both)
    }

    #[must_use]
    pub const fn spectrum(self) -> bool {
        matches!(self, Drawn::Spectrum | Drawn::Both)
    }
}

/// What part of the spectrum is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SpectralRange {
    /// The frequencies at a lane's bottom and top, Hz.
    pub low_hz: f64,
    pub high_hz: f64,
    /// As quiet as this isn't drawn, dB.
    pub floor_db: f64,
}

impl Default for SpectralRange {
    fn default() -> SpectralRange {
        SpectralRange {
            low_hz: 40.0,
            high_hz: 16_000.0,
            floor_db: -90.0,
        }
    }
}

impl SpectralRange {
    fn is_drawable(&self) -> bool {
        self.low_hz >= 10.0 && self.high_hz <= 96_000.0 && self.high_hz >= self.low_hz * 2.0 && (-120.0..=-20.0).contains(&self.floor_db)
    }
}

/// What a window's audio editor shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AudioView {
    pub tool: EditTool,
    /// Which line of the items the level and draw tools shape.
    pub line: Line,
    /// A track's take lanes shown under what it plays.
    pub takes: bool,
    /// What recordings are drawn as, and what part of their spectrum.
    pub drawn: Drawn,
    pub spectral: SpectralRange,
    /// The folder opened, when one was: every audio track in it.
    pub folder: Option<TrackId>,
    /// Tracks edited on their own; every other is edited with its group.
    pub alone: BTreeSet<TrackId>,
    pub quantise: Quantise,
    /// The quantise bar open, and its moves drawn.
    pub quantising: bool,
    /// The list of what to look at open.
    pub judging: bool,
    /// Whether auditioning a hit plays round it until stopped.
    pub looping: bool,
    /// Whether the view turns its page with the playhead.
    pub following: bool,
}

/// As JSON `{"action": "set_edit_tool", "tool": "slice"}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AudioEditorAction {
    /// The tool in hand.
    SetEditTool { tool: EditTool },
    /// Which of the items' envelopes the level and draw tools shape.
    SetItemLine { line: Line },
    /// A track's take lanes shown under what it plays, to swipe takes into
    /// its comp, or put away.
    ShowTakes { on: bool },
    /// Recordings drawn as waveforms, as their frequencies over time, or both.
    SetDrawn { drawn: Drawn },
    /// The frequencies drawn, and how quiet the quietest is.
    SetSpectralRange { range: SpectralRange },
    /// A folder's tracks shown together; none: the selected item's.
    OpenFolder {
        #[serde(default)]
        folder: Option<TrackId>,
    },
    /// Edit a track on its own, or with its group again.
    SetTrackAlone { track: TrackId, alone: bool },
    /// What the quantise bar is set to; its preview follows.
    SetQuantise { quantise: Quantise },
    /// The quantise bar open, its moves drawn, or put away.
    ShowQuantise { on: bool },
    /// The list of places worth a listen open, or put away.
    ShowJudge { on: bool },
    /// Whether a place heard plays round until stopped.
    SetAuditionLoop { on: bool },
    /// Whether the view turns its page with the playhead.
    SetViewFollow { on: bool },
}

/// Why an audio editor action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AudioEditorError {
    #[error("a grid is 1 to 192 of a whole note")]
    NoGrid,
    #[error("swing goes to 50 %, strength to 100 %, and hits within at most 100 ms are left")]
    OutOfRange,
    #[error("the spectrum is drawn from 10 Hz at the lowest, over an octave at least, down to between -120 and -20 dB")]
    NoSpectrum,
    #[error("no audio editor is shown: select an audio item and open the Editor panel")]
    NotShown,
}

impl AudioView {
    /// The view after `action`.
    ///
    /// # Errors
    ///
    /// Quantise settings, or a spectrum, out of range.
    pub fn apply(&self, action: &AudioEditorAction) -> Result<AudioView, AudioEditorError> {
        let mut next = self.clone();
        match *action {
            AudioEditorAction::SetEditTool { tool } => next.tool = tool,
            AudioEditorAction::SetItemLine { line } => next.line = line,
            AudioEditorAction::ShowTakes { on } => next.takes = on,
            AudioEditorAction::SetDrawn { drawn } => next.drawn = drawn,
            AudioEditorAction::SetSpectralRange { range } => {
                if !range.is_drawable() {
                    return Err(AudioEditorError::NoSpectrum);
                }
                next.spectral = range;
            }
            AudioEditorAction::OpenFolder { folder } => next.folder = folder,
            AudioEditorAction::SetTrackAlone { track, alone: true } => {
                next.alone.insert(track);
            }
            AudioEditorAction::SetTrackAlone { track, alone: false } => {
                next.alone.remove(&track);
            }
            AudioEditorAction::SetQuantise { quantise } => {
                if let Some(fault) = quantise.fault() {
                    return Err(fault);
                }
                next.quantise = quantise;
            }
            AudioEditorAction::ShowQuantise { on } => next.quantising = on,
            AudioEditorAction::ShowJudge { on } => next.judging = on,
            AudioEditorAction::SetAuditionLoop { on } => next.looping = on,
            AudioEditorAction::SetViewFollow { on } => next.following = on,
        }
        Ok(next)
    }
}
