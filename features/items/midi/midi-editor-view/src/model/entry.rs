//! The chart's note input on a MIDI item (#1139): the same keys mean the
//! same thing (`keyflow_lang::edit::Op`), done to the item's notes instead
//! of a chart's text. With step input on and the staff shown:
//!
//! - **By note name**: a duration is chosen (`5` a quarter), then a letter
//!   enters the note, in the octave nearest the last one and the key's own
//!   accidental unless one is armed (`-` `+` `=`).
//! - **By duration**: the cursor is moved to a pitch, then the duration
//!   enters it.
//! - Either way: `.` a dot, `0` a rest, `T` a tie, a capital a note added to
//!   the chord, Alt and a digit an interval, ↑ ↓ the note just entered,
//!   Delete the last step taken back, Esc out.
//!
//! What's a chart's alone is left to the keymap: Keyflow's syntax, voices
//! and tuplets (the staff's own panel has voices), inserting and re-pitching.
//! An accidental lasts for its note, not to the end of the bar, and a letter
//! is the pitch that sounds, whatever the instrument transposes.

use key_bindings::CursorStep;
use keyflow_lang::edit::{Duration, Mode, Op, Pitch, TICKS_PER_WHOLE, Value};
use midi_editor::MidiView;
use midi_item::{Body, MidiItem, MidiItemAction, NewNote, Note, NoteId, TICKS_PER_QUARTER};

use super::{
    cursor::{here, moved, pitch_of, put, row_near, rows_on},
    gesture::{Done, Editing, VELOCITY, fresh_notes},
    step,
};

/// One person's note input: the way in and what the next note takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub mode: Mode,
    pub duration: Duration,
    /// The accidental armed for the next note.
    pub accidental: Option<i8>,
    /// By duration, the durations enter rests.
    pub rest: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            mode: Mode::NoteName,
            duration: Duration::new(Value::Quarter),
            accidental: None,
            rest: false,
        }
    }
}

/// What a letter is altered by in a key of `sharps` (flats below 0), C to B.
fn signature(sharps: i8) -> [i8; 7] {
    // The letters by their place in C D E F G A B, as sharps come.
    const SHARPS: [usize; 7] = [3, 0, 4, 1, 5, 2, 6];
    let mut key = [0; 7];
    for n in 0..usize::from(sharps.unsigned_abs().min(7)) {
        let (letter, alter) = if sharps > 0 { (SHARPS[n], 1) } else { (SHARPS[6 - n], -1) };
        key[letter] = alter;
    }
    key
}

/// The key in force at `at`.
fn key_at(content: &MidiItem, at: i64) -> [i8; 7] {
    let keys = content.events.values().filter_map(|event| match event.body {
        Body::Key { sharps, .. } if event.at <= at => Some((event.at, sharps)),
        _ => None,
    });
    signature(keys.max_by_key(|(at, _)| *at).map_or(0, |(_, sharps)| sharps))
}

fn altered(key: &[i8; 7], letter: char) -> i8 {
    "CDEFGAB".find(letter).map_or(0, |place| key[place])
}

fn sounds(pitch: Pitch) -> Option<u8> {
    u8::try_from(pitch.midi()).ok().filter(|pitch| *pitch <= 127)
}

/// The chord just entered: the notes that end at the cursor, lowest first.
fn entered(ed: &Editing<'_>, at: i64) -> Vec<(NoteId, Note)> {
    let ending = ed.content.notes.iter().filter(|(_, note)| note.end() == at);
    let mut notes: Vec<_> = ending.map(|(id, note)| (*id, *note)).collect();
    notes.sort_by_key(|(_, note)| note.pitch);
    notes
}

impl Entry {
    /// How long the next note is, in the item's ticks.
    #[must_use]
    pub fn ticks(&self) -> i64 {
        i64::from(self.duration.ticks()) * 4 * TICKS_PER_QUARTER / i64::from(TICKS_PER_WHOLE)
    }

    /// What `op` does to `ed`'s item; None when it means nothing here.
    pub fn enter(&mut self, ed: &Editing<'_>, op: Op) -> Option<Done> {
        // A step is the duration chosen, whatever the grid is.
        let view = MidiView {
            grid: self.ticks().max(1),
            ..ed.view.clone()
        };
        let ed = &Editing { view: &view, ..*ed };
        let only = || Some(Done::default());
        match op {
            Op::Mode(Mode::Syntax) => return None,
            Op::Mode(mode) => {
                self.mode = mode;
                return only();
            }
            _ if !self.mode.is_input() => return None,
            Op::Escape => {
                self.mode = Mode::Normal;
                self.accidental = None;
            }
            Op::Duration(value) => {
                self.duration = Duration::new(value);
                if self.mode == Mode::Duration {
                    return Some(self.at_the_cursor(ed));
                }
            }
            Op::Dot => self.duration.dots = u8::from(self.duration.dots == 0),
            Op::Double | Op::Halve => self.duration = self.duration.doubled(op == Op::Double).unwrap_or(self.duration),
            Op::Longer | Op::Shorter => self.duration = self.duration.by_dot(op == Op::Longer).unwrap_or(self.duration),
            Op::Accidental(by) => self.accidental = (self.accidental != Some(by)).then_some(by),
            Op::Letter(letter) => return self.letter(ed, letter),
            Op::Rest if self.mode == Mode::Duration => self.rest = !self.rest,
            Op::Rest => return Some(step::rested(ed)),
            Op::Tie => return Some(step::tied(ed)),
            Op::Delete => return Some(step::back(ed)),
            Op::Semitone(up) => return Some(self.shifted(ed, if up { 1 } else { -1 })),
            Op::Octave(up) => return Some(self.shifted(ed, if up { 12 } else { -12 })),
            Op::AddToChord(letter) => {
                return self.above(ed, |key, top| {
                    let near = Pitch::nearest(letter, altered(key, letter), top);
                    if near.step() > top.step() { near } else { near.octave_shift(true) }
                });
            }
            Op::Interval(by) if by.unsigned_abs() >= 2 => return self.interval(ed, i32::from(by)),
            Op::Repeat => return Some(self.again(ed)),
            Op::Next | Op::Prev => return Some(moved(ed, CursorStep::Grid, if op == Op::Next { 1 } else { -1 }, false)),
            Op::NextBar | Op::PrevBar => return Some(moved(ed, CursorStep::Bar, if op == Op::NextBar { 1 } else { -1 }, false)),
            Op::First => return Some(Done::shows(put(ed, ed.ahead(), here(ed).row, None))),
            Op::Last => return Some(Done::shows(put(ed, ed.content.end(), here(ed).row, None))),
            _ => return None,
        }
        only()
    }

    /// The pitch cursor's note, or a rest, as long as the duration.
    fn at_the_cursor(&self, ed: &Editing<'_>) -> Done {
        // The duration's just been chosen: the step is its own.
        let view = MidiView {
            grid: self.ticks().max(1),
            ..ed.view.clone()
        };
        let ed = &Editing { view: &view, ..*ed };
        if self.rest {
            step::rested(ed)
        } else {
            step::written(ed, &[(pitch_of(ed, here(ed).row), VELOCITY)])
        }
    }

    fn letter(&mut self, ed: &Editing<'_>, letter: char) -> Option<Done> {
        let from = here(ed);
        let key = key_at(ed.real(), from.at);
        let near = Pitch::spelled(pitch_of(ed, from.row), &key);
        let alter = self.accidental.take().unwrap_or_else(|| altered(&key, letter));
        let pitch = sounds(Pitch::nearest(letter, alter, near))?;
        Some(if self.mode == Mode::Duration {
            // The pitch is chosen, and notes entered again.
            self.rest = false;
            Done::shows(put(ed, from.at, row_near(ed, pitch), None))
        } else {
            step::written(ed, &[(pitch, VELOCITY)])
        })
    }

    /// `by` semitones: the pitch cursor by duration, else the notes just
    /// entered (the cursor's row with them), or the cursor when there are none.
    fn shifted(&self, ed: &Editing<'_>, by: i32) -> Done {
        let from = here(ed);
        let row = rows_on(ed, from.row, by);
        let view = put(ed, from.at, row, None);
        let notes: Vec<NoteId> = entered(ed, from.at).into_iter().map(|(id, _)| id).collect();
        if self.mode == Mode::Duration || notes.is_empty() {
            return Done::shows(view);
        }
        let action = MidiItemAction::MoveNotes {
            id: ed.item,
            notes: notes.into(),
            ticks: 0,
            semitones: by,
        };
        Done {
            view: Some(view),
            ..ed.settled(Done::sends(action, None))
        }
    }

    fn interval(&self, ed: &Editing<'_>, by: i32) -> Option<Done> {
        let chord = entered(ed, here(ed).at);
        let from = if by > 0 { chord.last() } else { chord.first() }?.1;
        self.joined(ed, from, |key, from| {
            let to = Pitch::from_step(from.step() + by - by.signum());
            Pitch::new(to.letter, altered(key, to.letter), to.octave)
        })
    }

    /// A note put on the chord just entered, over its top one.
    fn above(&self, ed: &Editing<'_>, pitch: impl FnOnce(&[i8; 7], Pitch) -> Pitch) -> Option<Done> {
        let top = entered(ed, here(ed).at).last()?.1;
        self.joined(ed, top, pitch)
    }

    fn joined(&self, ed: &Editing<'_>, by: Note, pitch: impl FnOnce(&[i8; 7], Pitch) -> Pitch) -> Option<Done> {
        let key = key_at(ed.real(), by.start);
        let pitch = sounds(pitch(&key, Pitch::spelled(pitch_of(ed, by.pitch), &key)))?;
        let note = Note {
            pitch: row_near(ed, pitch),
            ..Note::new(by.start, by.length, 0, by.velocity)
        };
        let action = MidiItemAction::AddNotes {
            id: ed.item,
            notes: vec![NewNote {
                id: fresh_notes(ed.content, ed.ids),
                note,
            }],
        };
        Some(ed.settled(Done::sends(action, None)))
    }

    /// The chord just entered once more, as long as it is.
    fn again(&self, ed: &Editing<'_>) -> Done {
        let chord = entered(ed, here(ed).at);
        let Some(length) = chord.iter().map(|(_, note)| note.length).max() else {
            return Done::default();
        };
        let view = MidiView {
            grid: length,
            ..ed.view.clone()
        };
        let struck: Vec<step::Struck> = chord.iter().map(|(_, note)| (pitch_of(ed, note.pitch), note.velocity)).collect();
        step::written(&Editing { view: &view, ..*ed }, &struck)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use item::ItemId;
    use midi_item::{Event, EventId};

    use super::*;

    /// An item and one person's input, each key done as the editor does it.
    struct Desk {
        content: MidiItem,
        view: MidiView,
        entry: Entry,
    }

    impl Desk {
        fn new(sharps: i8) -> Desk {
            let mut content = MidiItem::new();
            let key = Body::Key { sharps, minor: false };
            content.events.insert(EventId(1), Event { at: 0, body: key });
            Desk {
                content,
                view: MidiView::default(),
                entry: Entry::default(),
            }
        }

        fn enters(&mut self, ops: &[Op]) -> &mut Desk {
            for op in ops {
                assert!(self.is_taken(*op), "{op:?} means something here");
            }
            self
        }

        fn is_taken(&mut self, op: Op) -> bool {
            let (none, points) = (BTreeSet::new(), BTreeSet::new());
            let ed = Editing {
                item: ItemId(7),
                content: &self.content,
                rows: None,
                selection: &none,
                points: &points,
                lanes: &[],
                view: &self.view,
                ids: 0,
                index: None,
                mouse: &crate::model::mouse::MidiBindings::default(),
                measure: None,
            };
            let Some(done) = self.entry.enter(&ed, op) else { return false };
            if let Some(action) = &done.action {
                self.content = self.content.apply(action).expect("it's taken");
            }
            if let Some(view) = &done.view {
                self.view = self.view.apply(view).expect("a cursor");
            }
            true
        }

        /// (start, length, pitch), in time and up.
        fn notes(&self) -> Vec<(i64, i64, u8)> {
            let mut notes: Vec<_> = self
                .content
                .notes
                .values()
                .map(|note| (note.start, note.length, note.pitch))
                .collect();
            notes.sort_unstable();
            notes
        }
    }

    #[test]
    fn by_note_name_a_letter_enters_at_the_duration_near_the_last_and_moves_on() {
        let mut desk = Desk::new(0);
        desk.enters(&[
            Op::Letter('G'),
            Op::Letter('C'),
            Op::Duration(Value::Eighth),
            Op::Dot,
            Op::Letter('B'),
        ]);
        // From middle C the G under it, a fourth away, then back up to it.
        let notes = desk.notes();
        assert_eq!(
            notes.iter().map(|note| (note.0, note.1)).collect::<Vec<_>>(),
            [(0, 960), (960, 960), (1920, 720)]
        );
        assert_eq!(notes[2].2 + 1, notes[1].2, "the B under the C: {notes:?}");
    }

    #[test]
    fn a_letter_has_the_keys_accidental_unless_one_is_armed() {
        let mut desk = Desk::new(1);
        desk.enters(&[Op::Letter('F'), Op::Accidental(0), Op::Letter('F'), Op::Letter('F')]);
        assert_eq!(
            desk.notes().iter().map(|note| note.2 % 12).collect::<Vec<_>>(),
            [6, 5, 6],
            "F♯, F♮ once, F♯"
        );
        let mut flats = Desk::new(-2);
        flats.enters(&[Op::Letter('B'), Op::Letter('E'), Op::Letter('A')]);
        assert_eq!(flats.notes().iter().map(|note| note.2 % 12).collect::<Vec<_>>(), [10, 3, 9]);
    }

    #[test]
    fn by_duration_the_cursor_has_the_pitch_and_the_duration_enters_it() {
        let mut desk = Desk::new(0);
        desk.enters(&[Op::Mode(Mode::Duration), Op::Letter('E'), Op::Semitone(true)]);
        assert_eq!(desk.notes(), [], "only chosen");
        desk.enters(&[Op::Duration(Value::Half), Op::Rest, Op::Duration(Value::Quarter), Op::Rest]);
        desk.enters(&[Op::Duration(Value::Eighth)]);
        assert_eq!(
            desk.notes(),
            [(0, 1920, 65), (2880, 480, 65)],
            "a half, a quarter's rest, an eighth"
        );
    }

    #[test]
    fn a_chord_is_built_on_the_note_entered() {
        let mut desk = Desk::new(0);
        desk.enters(&[Op::Letter('C'), Op::AddToChord('E'), Op::Interval(3), Op::Interval(-3)]);
        let low = desk.notes()[0].2;
        let up: Vec<u8> = desk.notes().iter().map(|note| note.2 - low).collect();
        assert_eq!(up, [0, 3, 7, 10], "A under C, E and G over it");
        assert!(desk.notes().iter().all(|note| (note.0, note.1) == (0, 960)));
        desk.enters(&[Op::Octave(true), Op::Repeat]);
        assert_eq!(desk.notes().len(), 8, "and again after it");
        assert_eq!(desk.notes()[4].0, 960);
        assert_eq!(desk.notes()[4].2, low + 12);
    }

    #[test]
    fn a_tie_lengthens_and_delete_takes_the_last_step_back() {
        let mut desk = Desk::new(0);
        desk.enters(&[Op::Letter('D'), Op::Tie]);
        assert_eq!((desk.notes()[0].0, desk.notes()[0].1), (0, 1920));
        desk.enters(&[Op::Delete]);
        assert_eq!(desk.notes()[0].1, 960);
        desk.enters(&[Op::Delete]);
        assert_eq!(desk.notes(), []);
    }

    #[test]
    fn out_of_the_mode_and_for_what_is_a_charts_alone_the_key_is_the_keymaps() {
        let mut desk = Desk::new(0);
        assert!(!desk.is_taken(Op::Mode(Mode::Syntax)));
        assert!(!desk.is_taken(Op::Tuplet(3)));
        desk.enters(&[Op::Escape]);
        assert!(!desk.is_taken(Op::Letter('C')));
        assert_eq!(desk.notes(), []);
        desk.enters(&[Op::Mode(Mode::NoteName), Op::Letter('C')]);
        assert_eq!(desk.notes().len(), 1);
    }
}
