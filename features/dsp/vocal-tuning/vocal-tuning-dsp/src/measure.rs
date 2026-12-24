//! Measuring a tuned take: how far each note lands from where it was asked
//! to be, and how much of what wasn't asked for changed.

use vocal_tuning::{Note, NoteId, Tuning};

use crate::Heard;

/// One note, as the rendered take is heard again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landed {
    pub note: NoteId,
    /// Where it was asked to be, a MIDI note number.
    pub asked: f64,
    /// Where it's heard.
    pub heard: f64,
}

impl Landed {
    /// How far off it landed, in cents.
    pub fn off(&self) -> f64 {
        (self.heard - self.asked) * 100.0
    }
}

/// Where each of `tuning`'s notes is in `rendered`, the take heard again
/// after rendering. A note no longer heard as voiced is left out.
pub fn landed(tuning: &Tuning, rendered: &Heard) -> Vec<Landed> {
    tuning
        .notes
        .iter()
        .filter_map(|note: &Note| {
            let (from, to) = note.plays();
            Some(Landed { note: note.id, asked: note.pitch(), heard: rendered.centre(from, to)? })
        })
        .collect()
}
