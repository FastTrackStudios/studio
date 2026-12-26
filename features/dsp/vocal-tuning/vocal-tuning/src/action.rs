//! Everything anyone can do to a take's tuning, and when it's refused.

use alloc::vec::Vec;

use audio_item::comp;
use comping::Comping;
use item::{ItemAction, ItemId, Items, KindData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    MAX_AMOUNT, MAX_FORMANT, MAX_GAIN, MAX_MOVE, MAX_SHIFT, MIN_GAIN, MIN_NOTE, Note, NoteEdit, NoteId, SHORTEST, Snap, Tuning, clear,
    one_at_a_time,
};

/// Everything anyone can do to a take's tuning. `notes` left empty means
/// every note of the take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TuningAction {
    /// Write down the notes heard in a take (what analysing it answers), in
    /// place of any it had.
    SetTunedNotes { id: ItemId, notes: Vec<Note> },
    /// Move notes' pitch by so many semitones from where they are now
    /// (0.25 is 25 cents up).
    MoveTunedNotes {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        semitones: f64,
    },
    /// Put one note at a pitch: a MIDI note number with a fraction, 57.5
    /// being A3 and 50 cents.
    SetTunedPitch { id: ItemId, note: NoteId, pitch: f64 },
    /// Snap notes to a scale, by a strength. Without `snap`, natural
    /// settings on every semitone. With `notes` left empty the doubtful ones
    /// (`tuning_read.propose_tuning` says which) stay as they are, unless
    /// `doubtful`; one named is moved either way.
    SnapTunedNotes {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        #[serde(default)]
        snap: Snap,
        #[serde(default)]
        doubtful: bool,
    },
    /// Keep so much of notes' slow drift: 1 as sung, 0 none.
    SetTunedDrift {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        amount: f64,
    },
    /// Keep so much of notes' vibrato: 1 as sung, 0 none, up to 2.
    SetTunedVibrato {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        amount: f64,
    },
    /// Move notes' formants (the size of the voice), in semitones.
    SetTunedFormant {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        semitones: f64,
    },
    /// Smooth corrections into the next voiced note, in milliseconds per side.
    SetTunedTransition {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        milliseconds: f64,
    },
    /// Set notes' level, in decibels.
    SetTunedGain {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
        gain: f64,
    },
    /// Make a note start and end elsewhere, in seconds of the recording. Its
    /// neighbours keep their places.
    SetTunedTime { id: ItemId, note: NoteId, start: f64, end: f64 },
    /// Cut a note in two at a second of the recording. Each half keeps what
    /// was asked of the whole; `sung` gives the halves' own centres, when
    /// they're known.
    SplitTunedNote {
        id: ItemId,
        note: NoteId,
        at: f64,
        #[serde(default)]
        sung: Option<(f64, f64)>,
    },
    /// Join notes that follow one another into one, which keeps what was
    /// asked of the first.
    JoinTunedNotes { id: ItemId, notes: Vec<NoteId> },
    /// Play notes as sung again.
    ResetTunedNotes {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
    },
    /// Play the take as recorded and keep its edits (before), or play them
    /// again (after).
    BypassTuning { id: ItemId, bypass: bool },
    /// Forget the take's notes and everything asked of them.
    ClearTuning { id: ItemId },
}

/// Why a tuning action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TuningError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} isn't an audio item", id.0)]
    NotAudio { id: ItemId },
    #[error("item {} hasn't been analysed: its notes aren't known yet", id.0)]
    NotAnalysed { id: ItemId },
    #[error("there's no note {}", note.0)]
    NoSuchNote { note: NoteId },
    #[error("a shift of {semitones} semitones is outside ±{MAX_SHIFT}")]
    ShiftOutOfRange { semitones: f64 },
    #[error("a formant shift of {semitones} semitones is outside ±{MAX_FORMANT}")]
    FormantOutOfRange { semitones: f64 },
    #[error("a transition of {milliseconds} ms is outside 0 to 200 ms")]
    TransitionOutOfRange { milliseconds: f64 },
    #[error("an amount of {amount} is outside 0 to {MAX_AMOUNT}")]
    AmountOutOfRange { amount: f64 },
    #[error("a gain of {gain} dB is outside {MIN_GAIN} to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("that scale, strength or amount is out of range")]
    BadSnap,
    #[error("note {} can't go there: it would be too short, or cross the note beside it", note.0)]
    NotesOverlap { note: NoteId },
    #[error("a note's start and end move {MAX_MOVE} seconds at most: split the item and move that")]
    MovedTooFar { note: NoteId },
    #[error("a note is split inside it, leaving {MIN_NOTE} seconds either side")]
    SplitOutside { note: NoteId },
    #[error("join two notes or more that follow one another")]
    NotNeighbours,
    #[error("a note is out of range, or overlaps the one before it")]
    BadNotes,
}

/// Its notes, or why it has none to change.
fn tuning_of(data: &KindData, id: ItemId) -> Result<Tuning, TuningError> {
    Tuning::from_data(data).ok_or(TuningError::NotAnalysed { id })
}

fn within(value: f64, most: f64) -> bool {
    value.abs() <= most
}

impl TuningAction {
    /// The item it tunes.
    pub fn item(&self) -> ItemId {
        match self {
            TuningAction::SetTunedNotes { id, .. }
            | TuningAction::MoveTunedNotes { id, .. }
            | TuningAction::SetTunedPitch { id, .. }
            | TuningAction::SnapTunedNotes { id, .. }
            | TuningAction::SetTunedDrift { id, .. }
            | TuningAction::SetTunedVibrato { id, .. }
            | TuningAction::SetTunedFormant { id, .. }
            | TuningAction::SetTunedTransition { id, .. }
            | TuningAction::SetTunedGain { id, .. }
            | TuningAction::SetTunedTime { id, .. }
            | TuningAction::SplitTunedNote { id, .. }
            | TuningAction::JoinTunedNotes { id, .. }
            | TuningAction::ResetTunedNotes { id, .. }
            | TuningAction::BypassTuning { id, .. }
            | TuningAction::ClearTuning { id } => *id,
        }
    }

    /// What it comes to as an action on items, or why it's refused: on the
    /// take heard in the item, by the comping of its takes (`takes`, the
    /// item's own if it has one).
    pub fn to_item_action<'c>(&self, items: &Items, takes: impl Fn(ItemId) -> Option<&'c Comping>) -> Result<ItemAction, TuningError> {
        let id = self.item();
        let item = audio(items, id)?;
        let takes = takes(id);
        let was = comp::played_data(item, takes);
        let data = match self {
            // The two that don't need notes to be there.
            TuningAction::SetTunedNotes { notes, .. } => heard(notes)?.write_into(was),
            TuningAction::ClearTuning { .. } => clear(was),
            _ => self.apply(&tuning_of(was, id)?)?.write_into(was),
        };
        Ok(comp::with_data(item, takes, data))
    }

    /// `tuning` with this done to it: the whole rule, for whoever holds a
    /// tuning without an item (a file and its tuning beside it).
    pub fn apply(&self, tuning: &Tuning) -> Result<Tuning, TuningError> {
        let mut next = tuning.clone();
        match self {
            TuningAction::SetTunedNotes { notes, .. } => return heard(notes),
            TuningAction::ClearTuning { .. } => return Ok(Tuning::default()),
            TuningAction::BypassTuning { bypass, .. } => next.bypass = *bypass,
            TuningAction::MoveTunedNotes { notes, semitones, .. } => {
                edit(&mut next, notes, |note| {
                    let shift = note.edit.shift + semitones;
                    within(shift, MAX_SHIFT)
                        .then_some(NoteEdit { shift, ..note.edit })
                        .ok_or(TuningError::ShiftOutOfRange { semitones: shift })
                })?;
            }
            TuningAction::SetTunedPitch { note, pitch, .. } => {
                edit(&mut next, &[*note], |note| {
                    let shift = pitch - note.sung;
                    within(shift, MAX_SHIFT)
                        .then_some(NoteEdit { shift, ..note.edit })
                        .ok_or(TuningError::ShiftOutOfRange { semitones: shift })
                })?;
            }
            TuningAction::SnapTunedNotes { notes, snap, doubtful, .. } => {
                if !snap.is_valid() {
                    return Err(TuningError::BadSnap);
                }
                let all = *doubtful || !notes.is_empty();
                edit(&mut next, notes, |note| {
                    let proposed = snap.propose(note);
                    Ok(if all || proposed.doubt.is_none() {
                        proposed.edit
                    } else {
                        note.edit
                    })
                })?;
            }
            TuningAction::SetTunedDrift { notes, amount, .. } => {
                let drift = amount_in_range(*amount)?;
                edit(&mut next, notes, |note| Ok(NoteEdit { drift, ..note.edit }))?;
            }
            TuningAction::SetTunedVibrato { notes, amount, .. } => {
                let vibrato = amount_in_range(*amount)?;
                edit(&mut next, notes, |note| Ok(NoteEdit { vibrato, ..note.edit }))?;
            }
            TuningAction::SetTunedTransition { notes, milliseconds, .. } => {
                if !(0.0..=200.0).contains(milliseconds) {
                    return Err(TuningError::TransitionOutOfRange {
                        milliseconds: *milliseconds,
                    });
                }
                edit(&mut next, notes, |note| {
                    Ok(NoteEdit {
                        transition_ms: *milliseconds,
                        ..note.edit
                    })
                })?;
            }
            TuningAction::SetTunedFormant { notes, semitones, .. } => {
                let formant = *semitones;
                if !within(formant, MAX_FORMANT) {
                    return Err(TuningError::FormantOutOfRange { semitones: formant });
                }
                edit(&mut next, notes, |note| Ok(NoteEdit { formant, ..note.edit }))?;
            }
            TuningAction::SetTunedGain { notes, gain, .. } => {
                let gain = *gain;
                if !(MIN_GAIN..=MAX_GAIN).contains(&gain) {
                    return Err(TuningError::GainOutOfRange { gain });
                }
                edit(&mut next, notes, |note| Ok(NoteEdit { gain, ..note.edit }))?;
            }
            TuningAction::SetTunedTime { note, start, end, .. } => set_time(&mut next, *note, *start, *end)?,
            TuningAction::SplitTunedNote { note, at, sung, .. } => split(&mut next, *note, *at, *sung)?,
            TuningAction::JoinTunedNotes { notes, .. } => join(&mut next, notes)?,
            TuningAction::ResetTunedNotes { notes, .. } => {
                edit(&mut next, notes, |_| Ok(NoteEdit::NONE))?;
                // A neighbour stretched into where it was sung keeps its place.
                one_at_a_time(&mut next.notes);
            }
        }
        Ok(next)
    }
}

fn audio(items: &Items, id: ItemId) -> Result<&item::Item, TuningError> {
    let item = items.get(id).ok_or(TuningError::NoSuchItem { id })?;
    if item.kind == audio_item::KIND {
        Ok(item)
    } else {
        Err(TuningError::NotAudio { id })
    }
}

/// The notes as a tuning, when they're ones a take could hold.
fn heard(notes: &[Note]) -> Result<Tuning, TuningError> {
    let mut notes = notes.to_vec();
    notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    let apart = notes.windows(2).all(|pair| pair[1].start >= pair[0].end - 1e-6);
    let named = notes
        .iter()
        .enumerate()
        .all(|(n, note)| notes[..n].iter().all(|before| before.id != note.id));
    if notes.iter().all(Note::is_valid) && apart && named && !notes.is_empty() {
        Ok(Tuning { notes, bypass: false })
    } else {
        Err(TuningError::BadNotes)
    }
}

fn amount_in_range(amount: f64) -> Result<f64, TuningError> {
    if (0.0..=MAX_AMOUNT).contains(&amount) {
        Ok(amount)
    } else {
        Err(TuningError::AmountOutOfRange { amount })
    }
}

/// Every one of `ids` (all of them when it's empty) asked for what `with`
/// answers; none changed when one is refused.
fn edit(tuning: &mut Tuning, ids: &[NoteId], with: impl Fn(&Note) -> Result<NoteEdit, TuningError>) -> Result<(), TuningError> {
    if let Some(missing) = ids.iter().find(|id| tuning.note(**id).is_none()) {
        return Err(TuningError::NoSuchNote { note: *missing });
    }
    for note in &mut tuning.notes {
        if ids.is_empty() || ids.contains(&note.id) {
            note.edit = with(note)?;
        }
    }
    Ok(())
}

fn place_of(tuning: &Tuning, id: NoteId) -> Result<usize, TuningError> {
    tuning
        .notes
        .iter()
        .position(|note| note.id == id)
        .ok_or(TuningError::NoSuchNote { note: id })
}

fn set_time(tuning: &mut Tuning, id: NoteId, start: f64, end: f64) -> Result<(), TuningError> {
    let at = place_of(tuning, id)?;
    let before = at.checked_sub(1).map_or(0.0, |before| tuning.notes[before].plays().1);
    let after = tuning.notes.get(at + 1).map_or(f64::MAX, |after| after.plays().0);
    let fits = start >= before - 1e-6 && end <= after + 1e-6 && end - start >= SHORTEST;
    if !fits {
        return Err(TuningError::NotesOverlap { note: id });
    }
    let note = &mut tuning.notes[at];
    if (start - note.start).abs().max((end - note.end).abs()) > MAX_MOVE + 1e-6 {
        return Err(TuningError::MovedTooFar { note: id });
    }
    note.edit.start = start - note.start;
    note.edit.end = end - note.end;
    Ok(())
}

fn split(tuning: &mut Tuning, id: NoteId, at: f64, sung: Option<(f64, f64)>) -> Result<(), TuningError> {
    let place = place_of(tuning, id)?;
    let whole = tuning.notes[place];
    if !(whole.start + MIN_NOTE..=whole.end - MIN_NOTE).contains(&at) {
        return Err(TuningError::SplitOutside { note: id });
    }
    let (first, second) = sung.unwrap_or((whole.sung, whole.sung));
    // Where the cut plays: as far along the note as it is sung.
    let (from, to) = whole.plays();
    let cut = from + (to - from) * (at - whole.start) / whole.seconds() - at;
    // Each half stays where it plays now, so a cut alone changes nothing.
    let right = Note {
        id: tuning.split_off(whole.id),
        start: at,
        sung: second,
        edit: NoteEdit { start: cut, ..whole.edit },
        ..whole
    };
    let left = &mut tuning.notes[place];
    left.end = at;
    left.sung = first;
    left.edit.end = cut;
    if !(left.is_valid() && right.is_valid()) {
        return Err(TuningError::BadNotes);
    }
    tuning.notes.insert(place + 1, right);
    Ok(())
}

fn join(tuning: &mut Tuning, ids: &[NoteId]) -> Result<(), TuningError> {
    let mut places = ids.iter().map(|id| place_of(tuning, *id)).collect::<Result<Vec<_>, _>>()?;
    places.sort_unstable();
    if places.len() < 2 || places.windows(2).any(|pair| pair[1] != pair[0] + 1) {
        return Err(TuningError::NotNeighbours);
    }
    let (first, last) = (places[0], places[places.len() - 1]);
    let joined = &tuning.notes[first..=last];
    let seconds: f64 = joined.iter().map(Note::seconds).sum();
    let mean = |of: fn(&Note) -> f64| joined.iter().map(|note| of(note) * note.seconds()).sum::<f64>() / seconds;
    let end = tuning.notes[last];
    let whole = Note {
        end: end.end,
        sung: mean(|note| note.sung),
        confidence: mean(|note| note.confidence),
        edit: NoteEdit {
            end: end.edit.end,
            ..tuning.notes[first].edit
        },
        ..tuning.notes[first]
    };
    tuning.notes.splice(first..=last, [whole]);
    Ok(())
}

/// The JSON Schema of [`TuningAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TuningAction)
}
