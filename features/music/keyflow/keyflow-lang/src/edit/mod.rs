//! Editing a chart on the chart: note input as MuseScore does it, as
//! operations on the chart's model.
//!
//! - [`music`]: the values an edit is made of: a [`Duration`] (a note value
//!   and its dots, in [`TICKS_PER_WHOLE`] ticks), a [`Pitch`] (letter,
//!   alteration, octave), and a bar's notes ([`Bar`]: events one after
//!   another, filling the bar).
//! - [`input`]: the note-input state ([`InputState`]: the mode, the
//!   duration chosen, the accidental armed, the cursor) and the operations
//!   ([`Op`]) that enter, re-pitch, tie, dot, rest and delete, applied to
//!   the bars ([`Score`]) as MuseScore's note input applies them
//!   (`handbook.musescore.org/basics/entering-notes-and-rests`,
//!   `…/input-by-duration-mode`, `…/editing-notes-and-rests`).
//! - [`notes`]: selected notes, rests and noteheads ([`Pick`]), and what
//!   changes them ([`Change`]), MuseScore's normal mode.
//! - `insert`: a note put in before what is there, the later ones moved.
//! - `voices`: notes moved to another voice, and voices exchanged.
//! - [`close_up`]: notes taken out, the later ones moved up into their place.
//! - [`rhythm`]: bars of chords from beat slashes into their rhythm and
//!   back, and a chord struck on a beat.
//! - [`degrees`]: duration mode, a length chosen and the key's degrees
//!   entered with it.
//! - `regroup`: a bar's note values as its meter groups them, and a note
//!   held to the next; [`slashes`]: notes made rhythmic slashes, and back.
//! - [`commit`]: the bars an operation changed written back into the
//!   chart's text, each bar's own text and nothing else (a bar knows its
//!   text by its `source_span`), and Keyflow's own syntax typed at the
//!   cursor ([`commit::splice_syntax`]): the third input mode, which parses
//!   into the same chart the other two edit.
//! - [`long_rests`]: a multi-measure rest (`R1*4`) broken into for an edit
//!   inside it, and rests side by side made one.
//!
//! The state is the person's (their cursor, their tools: presence); the
//! bars are the chart's. Nothing here keeps a copy of the chart between
//! operations: a [`Score`] is read from the chart, changed, written back,
//! and the chart is read again from what was written.

pub mod chords;
pub mod close_up;
pub mod commit;
pub mod degrees;
pub mod input;
mod insert;
pub mod long_rests;
pub mod music;
pub mod notes;
mod regroup;
pub mod respell;
pub mod rhythm;
pub mod select;
pub mod slashes;
mod stems;
pub mod symbols;
mod voices;

pub use chords::{ChordBar, ChordEvent, Slot};
pub use degrees::{Kind, Names, Scale};
pub use input::{InputState, Mode, Op, Outcome, Pos, Put, Score, Target, bars, replays, sections};
pub use music::{Bar, Duration, Event, EventKind, Pitch, TICKS_PER_WHOLE, Value};
pub use notes::{Change, Pick};
