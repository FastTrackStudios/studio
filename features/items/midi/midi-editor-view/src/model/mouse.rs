//! The MIDI editor's mouse map, as data: where in the editor a gesture is
//! ([`Place`]: `midi.note`, `midi.note_edge`, `midi.empty`, `midi.velocity`…,
//! a click and a double click places of their own as REAPER keeps them),
//! what a gesture there with which keys held does ([`Does`]:
//! `midi.move_note`, `midi.draw_note`, `midi.marquee`,
//! `midi.paint_velocity`…). The vocabulary is REAPER's MIDI editor's mouse
//! modifiers, the part this editor does.
//!
//! The factory's bindings ([`MidiBindings::default`]) are what the editor
//! always did; a person's changes (`key_bindings.bind_mouse` on a `midi.`
//! place) go over them ([`MidiBindings::with`]), and the Action List lists
//! them with the arrangement's. Pure code.

use key_bindings::{Modifiers, MouseBinding, UNBOUND};

use super::gesture::Mods;

/// Where in the MIDI editor a gesture is: its name in the mouse map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// A note's body, dragged.
    Note,
    /// A note's body in an item of the arrangement, dragged; with keys not
    /// bound here, as [`Place::Note`].
    InlineNote,
    /// A note's body, clicked (pressed and let go where it was).
    NoteClick,
    /// A note, double-clicked.
    NoteDoubleClick,
    /// A note's start or end, dragged.
    NoteEdge,
    /// The empty roll, dragged (or clicked).
    Empty,
    /// The empty roll, double-clicked.
    EmptyDoubleClick,
    /// A stem in the velocity lane, dragged.
    Velocity,
    /// The controller lane, pressed (a point, or where one goes).
    Controller,
    /// A controller point, double-clicked.
    ControllerDoubleClick,
    /// A key of the keyboard, clicked (dragged: every key it goes to).
    Keys,
    /// The ruler, dragged.
    Ruler,
    /// The wheel over the roll.
    Wheel,
}

/// What a gesture in the MIDI editor does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Does {
    /// The notes moved with the pointer, on the grid (when it snaps).
    MoveNote,
    MoveNoteNoSnap,
    /// Copies of the notes moved with the pointer.
    CopyNote,
    CopyNoteNoSnap,
    /// The note louder as it's dragged up (the selected ones, by as much).
    Louder,
    /// That note selected alone.
    SelectNote,
    /// That note added to the selection.
    AddNote,
    /// That note in or out of the selection.
    ToggleNote,
    /// That note gone.
    EraseNote,
    /// Every note on its pitch selected.
    SelectSimilar,
    /// The edge follows the pointer.
    ResizeNote,
    ResizeNoteNoSnap,
    /// A rectangle selects what it crosses; a click selects none.
    Marquee,
    /// A rectangle adds what it crosses; a click keeps the selection.
    MarqueeAdd,
    /// A note drawn from the press, as long as the drag.
    DrawNote,
    DrawNoteNoSnap,
    /// A note a grid cell long in the cell.
    InsertNote,
    InsertNoteNoSnap,
    /// The stem's velocity follows the pointer (and the selected notes' by as much).
    PaintVelocity,
    /// A point moved, or one added where it's let go.
    EditController,
    EditControllerNoSnap,
    /// A box selects the points in it; a point goes in or out of the selection.
    SelectController,
    /// What the pointer draws, over what was there.
    DrawController,
    /// The point gone.
    EraseController,
    /// Every note on that row selected.
    SelectRow,
    /// Every note on that row added to the selection.
    AddRow,
    /// The notes starting in the time dragged over selected, or added.
    SelectTime,
    AddTime,
    /// What's under the pointer heard, as far as it's dragged.
    Scrub,
    /// The rows scrolled, moved across, zoomed across, made taller.
    ScrollRows,
    ScrollTime,
    ZoomTime,
    ZoomRows,
}

impl Place {
    /// Every place, in the order the Action List shows them.
    pub const ALL: [Place; 13] = [
        Place::Note,
        Place::InlineNote,
        Place::NoteClick,
        Place::NoteDoubleClick,
        Place::NoteEdge,
        Place::Empty,
        Place::EmptyDoubleClick,
        Place::Velocity,
        Place::Controller,
        Place::ControllerDoubleClick,
        Place::Keys,
        Place::Ruler,
        Place::Wheel,
    ];

    /// Its name in the mouse map.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Place::Note => "midi.note",
            Place::InlineNote => "midi.inline.note",
            Place::NoteClick => "midi.note.click",
            Place::NoteDoubleClick => "midi.note.double_click",
            Place::NoteEdge => "midi.note_edge",
            Place::Empty => "midi.empty",
            Place::EmptyDoubleClick => "midi.empty.double_click",
            Place::Velocity => "midi.velocity",
            Place::Controller => "midi.cc",
            Place::ControllerDoubleClick => "midi.cc.double_click",
            Place::Keys => "midi.keys",
            Place::Ruler => "midi.ruler",
            Place::Wheel => "midi.wheel",
        }
    }

    /// The place a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|place| place.name() == name)
    }

    /// What a gesture here can do.
    #[must_use]
    pub fn offers(self) -> &'static [Does] {
        use Does::*;
        match self {
            Place::Note => &[MoveNote, MoveNoteNoSnap, CopyNote, CopyNoteNoSnap],
            Place::InlineNote => &[Louder],
            Place::NoteClick => &[SelectNote, AddNote, ToggleNote],
            Place::NoteDoubleClick => &[EraseNote, SelectSimilar],
            Place::NoteEdge => &[ResizeNote, ResizeNoteNoSnap],
            Place::Empty => &[Marquee, MarqueeAdd, DrawNote, DrawNoteNoSnap],
            Place::EmptyDoubleClick => &[InsertNote, InsertNoteNoSnap],
            Place::Velocity => &[PaintVelocity],
            Place::Controller => &[EditController, EditControllerNoSnap, SelectController, DrawController],
            Place::ControllerDoubleClick => &[EraseController],
            Place::Keys => &[SelectRow, AddRow],
            Place::Ruler => &[SelectTime, AddTime, Scrub],
            Place::Wheel => &[ScrollRows, ScrollTime, ZoomTime, ZoomRows],
        }
    }
}

impl Does {
    /// Every behaviour.
    pub const ALL: [Does; 33] = [
        Does::MoveNote,
        Does::MoveNoteNoSnap,
        Does::CopyNote,
        Does::CopyNoteNoSnap,
        Does::Louder,
        Does::SelectNote,
        Does::AddNote,
        Does::ToggleNote,
        Does::EraseNote,
        Does::SelectSimilar,
        Does::ResizeNote,
        Does::ResizeNoteNoSnap,
        Does::Marquee,
        Does::MarqueeAdd,
        Does::DrawNote,
        Does::DrawNoteNoSnap,
        Does::InsertNote,
        Does::InsertNoteNoSnap,
        Does::PaintVelocity,
        Does::EditController,
        Does::EditControllerNoSnap,
        Does::SelectController,
        Does::DrawController,
        Does::EraseController,
        Does::SelectRow,
        Does::AddRow,
        Does::SelectTime,
        Does::AddTime,
        Does::Scrub,
        Does::ScrollRows,
        Does::ScrollTime,
        Does::ZoomTime,
        Does::ZoomRows,
    ];

    /// Its name in the mouse map.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Does::MoveNote => "midi.move_note",
            Does::MoveNoteNoSnap => "midi.move_note_no_snap",
            Does::CopyNote => "midi.copy_note",
            Does::CopyNoteNoSnap => "midi.copy_note_no_snap",
            Does::Louder => "midi.louder",
            Does::SelectNote => "midi.select_note",
            Does::AddNote => "midi.add_note",
            Does::ToggleNote => "midi.toggle_note",
            Does::EraseNote => "midi.erase_note",
            Does::SelectSimilar => "midi.select_similar",
            Does::ResizeNote => "midi.resize_note",
            Does::ResizeNoteNoSnap => "midi.resize_note_no_snap",
            Does::Marquee => "midi.marquee",
            Does::MarqueeAdd => "midi.marquee_add",
            Does::DrawNote => "midi.draw_note",
            Does::DrawNoteNoSnap => "midi.draw_note_no_snap",
            Does::InsertNote => "midi.insert_note",
            Does::InsertNoteNoSnap => "midi.insert_note_no_snap",
            Does::PaintVelocity => "midi.paint_velocity",
            Does::EditController => "midi.edit_cc",
            Does::EditControllerNoSnap => "midi.edit_cc_no_snap",
            Does::SelectController => "midi.select_cc",
            Does::DrawController => "midi.draw_cc",
            Does::EraseController => "midi.erase_cc",
            Does::SelectRow => "midi.select_row",
            Does::AddRow => "midi.add_row",
            Does::SelectTime => "midi.select_time",
            Does::AddTime => "midi.add_time",
            Does::Scrub => "midi.scrub",
            Does::ScrollRows => "midi.scroll_rows",
            Does::ScrollTime => "midi.scroll_time",
            Does::ZoomTime => "midi.zoom_time",
            Does::ZoomRows => "midi.zoom_rows",
        }
    }

    /// The behaviour a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Does> {
        Does::ALL.into_iter().find(|does| does.name() == name)
    }

    /// Whether it leaves the grid alone (its `_no_snap` twin).
    #[must_use]
    pub fn free(self) -> bool {
        matches!(
            self,
            Does::MoveNoteNoSnap
                | Does::CopyNoteNoSnap
                | Does::ResizeNoteNoSnap
                | Does::DrawNoteNoSnap
                | Does::InsertNoteNoSnap
                | Does::EditControllerNoSnap
        )
    }
}

/// The keys as the mouse map holds them (Cmd is Ctrl).
#[must_use]
pub fn modifiers(held: Mods) -> Modifiers {
    Modifiers {
        ctrl: held.ctrl,
        alt: held.alt,
        shift: held.shift,
        meta: false,
    }
}

/// The keys a binding holds, as the gestures read them.
#[must_use]
pub fn mods(held: Modifiers) -> Mods {
    Mods {
        shift: held.shift,
        ctrl: held.ctrl || held.meta,
        alt: held.alt,
    }
}

/// One binding: a gesture on `place` with exactly `held` does `does`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub place: Place,
    pub held: Mods,
    pub does: Does,
}

/// A change of yours that didn't apply to the MIDI editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unapplied {
    pub change: MouseBinding,
    pub why: &'static str,
}

/// The MIDI editor's bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiBindings {
    pub bindings: Vec<Binding>,
}

const NONE: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ctrl: false,
    alt: false,
};
const CTRL: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: false,
};
const ALT: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: true,
};

impl Default for MidiBindings {
    /// The factory's: what the editor always did.
    ///
    /// | Place | Plain | Shift | Ctrl | Alt |
    /// |---|---|---|---|---|
    /// | `midi.note` | move | move, no snap | copy | copy |
    /// | `midi.inline.note` | (as `midi.note`) | | | louder, softer |
    /// | `midi.note.click` | select it | add it | toggle it | select it |
    /// | `midi.note.double_click` | erase | select similar | erase | erase |
    /// | `midi.note_edge` | resize | resize, no snap | resize | resize |
    /// | `midi.empty` | marquee | marquee, added | marquee | draw a note |
    /// | `midi.empty.double_click` | insert a note | no snap | insert | insert |
    /// | `midi.velocity` | paint velocity (any keys) | | | |
    /// | `midi.cc` | edit a point | no snap | select points | draw |
    /// | `midi.cc.double_click` | erase the point (any keys) | | | |
    /// | `midi.keys` | select the row | add the row | select | select |
    /// | `midi.ruler` | select a time | add a time | select | scrub: hear it |
    /// | `midi.wheel` | scroll the rows | scroll across | zoom across | zoom the rows |
    ///
    /// And Ctrl+Shift on a note copies without snapping (a click toggles),
    /// Alt+Shift on the empty roll draws without snapping.
    fn default() -> MidiBindings {
        use Does::*;
        let ctrl_shift = Mods {
            shift: true,
            ctrl: true,
            alt: false,
        };
        let alt_shift = Mods {
            shift: true,
            ctrl: false,
            alt: true,
        };
        let every = |does: Does| [(NONE, does), (SHIFT, does), (CTRL, does), (ALT, does)];
        let table: [(Place, &[(Mods, Does)]); 13] = [
            (
                Place::Note,
                &[
                    (NONE, MoveNote),
                    (SHIFT, MoveNoteNoSnap),
                    (CTRL, CopyNote),
                    (ALT, CopyNote),
                    (ctrl_shift, CopyNoteNoSnap),
                ],
            ),
            (Place::InlineNote, &[(ALT, Louder)]),
            (
                Place::NoteClick,
                &[
                    (NONE, SelectNote),
                    (SHIFT, AddNote),
                    (CTRL, ToggleNote),
                    (ALT, SelectNote),
                    (ctrl_shift, ToggleNote),
                ],
            ),
            (
                Place::NoteDoubleClick,
                &[(NONE, EraseNote), (SHIFT, SelectSimilar), (CTRL, EraseNote), (ALT, EraseNote)],
            ),
            (
                Place::NoteEdge,
                &[(NONE, ResizeNote), (SHIFT, ResizeNoteNoSnap), (CTRL, ResizeNote), (ALT, ResizeNote)],
            ),
            (
                Place::Empty,
                &[
                    (NONE, Marquee),
                    (SHIFT, MarqueeAdd),
                    (CTRL, Marquee),
                    (ALT, DrawNote),
                    (alt_shift, DrawNoteNoSnap),
                ],
            ),
            (
                Place::EmptyDoubleClick,
                &[(NONE, InsertNote), (SHIFT, InsertNoteNoSnap), (CTRL, InsertNote), (ALT, InsertNote)],
            ),
            (Place::Velocity, &every(PaintVelocity)),
            (
                Place::Controller,
                &[
                    (NONE, EditController),
                    (SHIFT, EditControllerNoSnap),
                    (CTRL, SelectController),
                    (ALT, DrawController),
                ],
            ),
            (Place::ControllerDoubleClick, &every(EraseController)),
            (
                Place::Keys,
                &[(NONE, SelectRow), (SHIFT, AddRow), (CTRL, SelectRow), (ALT, SelectRow)],
            ),
            (
                Place::Ruler,
                &[(NONE, SelectTime), (SHIFT, AddTime), (CTRL, SelectTime), (ALT, Scrub)],
            ),
            (
                Place::Wheel,
                &[(NONE, ScrollRows), (SHIFT, ScrollTime), (CTRL, ZoomTime), (ALT, ZoomRows)],
            ),
        ];
        let bindings = table
            .iter()
            .flat_map(|(place, rows)| {
                rows.iter().map(|(held, does)| Binding {
                    place: *place,
                    held: *held,
                    does: *does,
                })
            })
            .collect();
        MidiBindings { bindings }
    }
}

impl MidiBindings {
    /// Whether a mouse map name is the MIDI editor's.
    #[must_use]
    pub fn owns(place: &str) -> bool {
        Place::named(place).is_some()
    }

    /// These with your `changes` over them, those naming one of these
    /// places (the others are another surface's): each in place of the
    /// binding on its place and keys, an unbinding taking it away; and the
    /// changes that didn't apply.
    #[must_use]
    pub fn with(mut self, changes: &[MouseBinding]) -> (MidiBindings, Vec<Unapplied>) {
        let mut unapplied = Vec::new();
        for change in changes {
            let Some(place) = Place::named(&change.place) else { continue };
            let held = mods(change.held);
            self.bindings.retain(|binding| !(binding.place == place && binding.held == held));
            if change.does == UNBOUND {
                continue;
            }
            match Does::named(&change.does) {
                Some(does) if place.offers().contains(&does) => self.bindings.push(Binding { place, held, does }),
                Some(_) => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "that place in the MIDI editor can't do that",
                }),
                None => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "no such behaviour in the MIDI editor",
                }),
            }
        }
        (self, unapplied)
    }

    /// What a gesture on `place` with `held` does, if anything.
    #[must_use]
    pub fn find(&self, place: Place, held: Mods) -> Option<Does> {
        self.bindings
            .iter()
            .find(|binding| binding.place == place && binding.held == held)
            .map(|binding| binding.does)
    }

    /// The bindings as the contract writes them, one row each.
    #[must_use]
    pub fn rows(&self) -> Vec<MouseBinding> {
        self.bindings
            .iter()
            .map(|binding| MouseBinding {
                place: binding.place.name().into(),
                held: modifiers(binding.held),
                does: binding.does.name().into(),
            })
            .collect()
    }

    /// Every place with what it offers, by name: what the Action List lists.
    #[must_use]
    pub fn places() -> Vec<(String, Vec<String>)> {
        Place::ALL
            .iter()
            .map(|place| {
                (
                    place.name().to_owned(),
                    place.offers().iter().map(|does| does.name().to_owned()).collect(),
                )
            })
            .collect()
    }
}

/// The window's MIDI mouse map, shared with what changes it: `.0` moves on
/// at each change. A context the app provides; none is the factory's.
#[derive(Debug, Clone, Default)]
pub struct MidiMap(pub std::rc::Rc<std::cell::RefCell<(u64, MidiBindings)>>);
