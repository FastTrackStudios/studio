//! What one window's note editor is set to. View state: never stored in the
//! project, sent to anyone, or undone.

use vocal_tuning::{Scale, Snap, best_scale};

use crate::Take;

/// What a drag on a note changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TuningTool {
    /// Up and down its pitch, sideways its place, an end its length.
    #[default]
    Main,
    Vibrato,
    Drift,
    Formant,
    Transition,
    Gain,
    /// Cuts where it's pressed.
    Split,
}

impl TuningTool {
    pub const ALL: [TuningTool; 7] = [
        TuningTool::Main,
        TuningTool::Vibrato,
        TuningTool::Drift,
        TuningTool::Formant,
        TuningTool::Transition,
        TuningTool::Gain,
        TuningTool::Split,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            TuningTool::Main => "Pitch",
            TuningTool::Vibrato => "Vibrato",
            TuningTool::Drift => "Drift",
            TuningTool::Formant => "Formant",
            TuningTool::Transition => "Transition",
            TuningTool::Gain => "Gain",
            TuningTool::Split => "Split",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TuningView {
    /// The notes on show, rather than the audio.
    pub open: bool,
    pub tool: TuningTool,
    /// The scale drawn and snapped to; none, the one the notes fit best.
    pub scale: Option<Scale>,
    /// Whether a drag up or down lands on the scale's notes.
    pub snaps: bool,
    /// What the Snap button asks, on the scale above.
    pub strength: f64,
    /// How far the Time button takes notes to the grid.
    pub timing: f64,
    /// Whether the view turns its page with the playhead.
    pub follows: bool,
}

impl Default for TuningView {
    fn default() -> Self {
        TuningView {
            open: false,
            tool: TuningTool::Main,
            scale: None,
            snaps: true,
            strength: Snap::NATURAL.strength,
            timing: 1.0,
            follows: true,
        }
    }
}

impl TuningView {
    /// The scale in force over `takes`: the one picked, else the song's own
    /// key, else what the notes make likely.
    #[must_use]
    pub fn scale_for(&self, takes: &[Take], song: Option<Scale>) -> Scale {
        self.scale.or(song).unwrap_or_else(|| {
            // What's heard: a recording's other verses may be in another key.
            let notes: Vec<_> = takes
                .iter()
                .filter_map(|take| Some((take, take.tuning.as_ref()?)))
                .flat_map(|(take, tuning)| tuning.notes.iter().filter(|note| take.shows(note)).copied())
                .collect();
            best_scale(&notes).unwrap_or(Scale::CHROMATIC)
        })
    }

    /// What the Snap button asks, on `scale`.
    #[must_use]
    pub fn snap(&self, scale: Scale) -> Snap {
        Snap {
            strength: self.strength,
            ..Snap::natural(scale)
        }
    }
}
