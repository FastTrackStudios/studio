//! A tuning proposed for a take, before anything is changed: every note,
//! how far off it is, and where it would go.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::text::short;
use crate::{Note, NoteEdit, NoteId, Scale};

/// How a take is tuned to a scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Snap {
    pub scale: Scale,
    /// How far each note goes towards its place: 0 not at all, 1 all the way.
    pub strength: f64,
    /// Notes this near their place already, in cents, are left alone.
    pub within: f64,
    /// How much of each note's drift is kept: 1 as sung.
    pub drift: f64,
    /// How much of each note's vibrato is kept: 1 as sung.
    pub vibrato: f64,
}

impl Snap {
    /// What a singer isn't heard to have had done: most of the way there,
    /// what's near enough left alone, a little drift taken out, the vibrato
    /// kept whole.
    pub const NATURAL: Snap = Snap {
        scale: Scale::CHROMATIC,
        strength: 0.8,
        within: 8.0,
        drift: 0.7,
        vibrato: 1.0,
    };

    pub fn natural(scale: Scale) -> Snap {
        Snap { scale, ..Snap::NATURAL }
    }

    pub(crate) fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.strength)
            && (0.0..=100.0).contains(&self.within)
            && (0.0..=crate::MAX_AMOUNT).contains(&self.drift)
            && (0.0..=crate::MAX_AMOUNT).contains(&self.vibrato)
            && self.scale.root < 12
    }

    /// What it would do to `note`.
    pub fn propose(&self, note: &Note) -> Proposed {
        let place = self.scale.nearest(note.sung);
        let off = (note.sung - f64::from(place)) * 100.0;
        let near = off.abs() <= self.within;
        let shift = if near { 0.0 } else { short(-off / 100.0 * self.strength) };
        // The drift of a note left alone is left alone too.
        let drift = if near { 1.0 } else { self.drift };
        let edit = NoteEdit {
            shift,
            drift,
            vibrato: self.vibrato,
            ..note.edit
        };
        Proposed {
            note: note.id,
            sung: note.sung,
            place,
            off,
            edit,
            doubt: self.doubt(note, place, off),
        }
    }

    /// Why a person should look at the note before it's moved.
    fn doubt(&self, note: &Note, place: i32, off: f64) -> Option<Doubt> {
        let nearest = Scale::CHROMATIC.nearest(note.sung);
        if note.confidence < SURE {
            Some(Doubt::Unsure)
        } else if nearest != place {
            Some(Doubt::OutsideScale)
        } else if off.abs() > BETWEEN {
            Some(Doubt::BetweenNotes)
        } else if note.seconds() < SHORT {
            Some(Doubt::Short)
        } else {
            None
        }
    }
}

impl Default for Snap {
    fn default() -> Self {
        Snap::NATURAL
    }
}

/// A note heard with less confidence than this is doubtful.
const SURE: f64 = 0.8;
/// Further than this from its place, in cents, a note could be either of two.
const BETWEEN: f64 = 38.0;
/// A note shorter than this, in seconds, is as likely a slide as a note.
const SHORT: f64 = 0.08;

/// Why a note's proposal should be looked at by a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// The listener wasn't sure of its pitch.
    Unsure,
    /// It was sung nearest a note that isn't in the scale: meant, or missed?
    OutsideScale,
    /// It's about as near one note as the next.
    BetweenNotes,
    /// It's so short it may be part of a slide.
    Short,
}

/// What's proposed for one note.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Proposed {
    pub note: NoteId,
    pub sung: f64,
    /// The note of the scale it's for.
    pub place: i32,
    /// How far it was sung from there, in cents: sharp is positive.
    pub off: f64,
    pub edit: NoteEdit,
    #[serde(default)]
    pub doubt: Option<Doubt>,
}

/// `snap` over `notes`, nothing changed.
pub fn propose(notes: &[Note], snap: &Snap) -> Vec<Proposed> {
    notes.iter().map(|note| snap.propose(note)).collect()
}
