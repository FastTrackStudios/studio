//! The notes a voice is tuned to.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A scale's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScaleKind {
    /// Every semitone.
    #[default]
    Chromatic,
    Major,
    Minor,
    HarmonicMinor,
    MelodicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 13] = [
        ScaleKind::Chromatic,
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::HarmonicMinor,
        ScaleKind::MelodicMinor,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
        ScaleKind::Blues,
        ScaleKind::Dorian,
        ScaleKind::Phrygian,
        ScaleKind::Lydian,
        ScaleKind::Mixolydian,
        ScaleKind::Locrian,
    ];

    /// Its steps, in semitones above the root.
    pub fn steps(self) -> &'static [u8] {
        match self {
            ScaleKind::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            // Both ways of its sixth and seventh, as it's sung up and down.
            ScaleKind::MelodicMinor => &[0, 2, 3, 5, 7, 8, 9, 10, 11],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
            ScaleKind::Blues => &[0, 3, 5, 6, 7, 10],
            ScaleKind::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            ScaleKind::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            ScaleKind::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            ScaleKind::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            ScaleKind::Locrian => &[0, 1, 3, 5, 6, 8, 10],
        }
    }
}

/// A scale on a root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
pub struct Scale {
    /// Its root's pitch class: 0 is C, 11 is B.
    #[serde(default)]
    pub root: u8,
    #[serde(default)]
    pub kind: ScaleKind,
}

impl Scale {
    /// Every semitone.
    pub const CHROMATIC: Scale = Scale { root: 0, kind: ScaleKind::Chromatic };

    pub const fn new(root: u8, kind: ScaleKind) -> Scale {
        Scale { root: root % 12, kind }
    }

    /// Whether MIDI note `note` is in it.
    pub fn has(&self, note: i32) -> bool {
        let above = (note - i32::from(self.root)).rem_euclid(12);
        self.kind.steps().iter().any(|step| i32::from(*step) == above)
    }

    /// The scale's note nearest `pitch`, the lower of two as near.
    pub fn nearest(&self, pitch: f64) -> i32 {
        let around = pitch as i32;
        // The widest gap in any scale here is three semitones.
        (around - 3..=around + 4)
            .filter(|note| self.has(*note))
            .min_by(|a, b| (f64::from(*a) - pitch).abs().total_cmp(&(f64::from(*b) - pitch).abs()))
            .unwrap_or(around)
    }
}

/// The scale the notes fit best, each weighed by its length: the major or
/// minor key whose notes they're nearest. `None` without notes. Relative
/// keys share their notes; the one whose root and fifth are sung more wins.
pub fn best_scale(notes: &[crate::Note]) -> Option<Scale> {
    // How long each pitch class is sung.
    let mut sung = [0.0f64; 12];
    for note in notes {
        let class = Scale::CHROMATIC.nearest(note.sung).rem_euclid(12);
        sung[class as usize] += note.seconds().min(1.0) * note.confidence;
    }
    let total: f64 = sung.iter().sum();
    if total <= 0.0 {
        return None;
    }
    let fit = |scale: &Scale| -> f64 {
        let at = |step: u8| sung[usize::from((scale.root + step) % 12)];
        let third = if scale.kind == ScaleKind::Major { 4 } else { 3 };
        let inside: f64 = scale.kind.steps().iter().map(|step| at(*step)).sum();
        inside + 0.3 * at(0) + 0.2 * at(7) + 0.1 * at(third)
    };
    let keys: Vec<Scale> = (0..12).flat_map(|root| [ScaleKind::Major, ScaleKind::Minor].map(|kind| Scale::new(root, kind))).collect();
    keys.into_iter().max_by(|a, b| fit(a).total_cmp(&fit(b)))
}

/// A MIDI note's name: 60 is `C4`.
pub fn note_name(note: i32) -> alloc::string::String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    alloc::format!("{}{}", NAMES[note.rem_euclid(12) as usize], note.div_euclid(12) - 1)
}
