//! The MIDI editor: one MIDI item's piano roll, made new (old Studio's
//! editor was read for what it could do, not ported).
//!
//! - **The roll**: keys down the left, named by the `spelling` crate's rule
//!   in the item's key; a ruler of bars and beats that follows the item's
//!   ruler (the project's tempo map, or its own tempo and meter); notes as
//!   boxes coloured by pitch class, brighter the louder, each named; the
//!   grid; zoom and scroll on both axes.
//! - **The lanes under it**: velocity, a stem a note; and a lane for each
//!   controller and pitch bend the item's events have.
//! - **Every gesture is one `midi-item` action**, decided by a pure
//!   function in [`model::gesture`] and handed to the one `execute` the
//!   editor is given; the selection is this person's `midi_selection`
//!   (presence) and the grid, snap, lane and camera the window's
//!   `midi_editor` (view state), each change an action too. While a drag
//!   moves, the editor draws what letting go would leave, applied by the
//!   contract's own rule.
//! - **No key is the editor's**: the keymap binds them in the `Midi`
//!   context to `command.midi_*` (and `midi_editor.*`), which the window
//!   resolves through [`model::gesture::key`].
//!
//! **Every pixel is the look's**: each part is a page of the theme pack
//! (`editor.*`, in the theme spec), painted by `midi-editor-canvas`; the
//! view binds fields and fills the sheet. A pack lacking a page draws
//! FastTrackStudio's. Where a press takes hold of a note's start or end is
//! the `editor.note` page's `@start` and `@end`, so a pack that draws a
//! note differently is hit as it draws it.
//!
//! What it depends on: contracts (`midi-item`, `item`, `tempo-map`,
//! `timebase`, `spelling`) and the kit; never an engine or a store.

pub mod model;
mod open_items;
pub mod remote;
mod sounding;
pub mod view;

pub use model::beside::{Opened, entry_edits, in_front, key_edits, opened_all, opened_named, rgb_of, step_edits};
pub use model::inline::Inline;
pub use model::pointer::{Edit, Selected, send_edits};
pub use remote::MidiRemote;
pub use model::others::{Doing, Draft, Shows};
pub use view::{Incoming, MidiEditor, Other, Pointing};

/// What can be pointed at in the MIDI editor, by name: `(phrase, find)`,
/// for a script (`showcase`'s vocabulary). `find` is attribute selectors
/// over the `data-` attributes the editor draws; a `{hole}` in the phrase
/// fills the same hole in `find`. A phrase starting `… ` is a place along
/// the roll that ends another phrase ("the row of C4 in bar 3").
///
/// A note is named by its name and the bar it starts in ("the note E4 of
/// bar 2"); a key and a row by their name ("C4", "Db4").
pub const POINTING: &[(&str, &str)] = &[
    ("the MIDI editor", "[data-midi-editor]"),
    ("the piano roll", "[data-roll]"),
    ("the keys", "[data-keys]"),
    ("the staff", "[data-staff]"),
    ("the staff note {n}", "[data-staff-note={n}]"),
    ("the key {key}", "[data-key][data-key-name={key}]"),
    ("the row of {key}", "[data-roll-row][data-key-name={key}]"),
    (
        "the note {note} of bar {bar}",
        "[data-note][data-note-name={note}][data-note-bar={bar}]",
    ),
    (
        "the selected note {note} of bar {bar}",
        "[data-note][data-note-name={note}][data-note-bar={bar}][data-selected=true]",
    ),
    (
        "the start of the note {note} of bar {bar}",
        "[data-note][data-note-name={note}][data-note-bar={bar}] @ 0.03,0.5",
    ),
    (
        "the end of the note {note} of bar {bar}",
        "[data-note][data-note-name={note}][data-note-bar={bar}] @ 0.97,0.5",
    ),
    ("the note {note}", "[data-note][data-note-name={note}]"),
    ("the selected note {note}", "[data-note][data-note-name={note}][data-selected=true]"),
    ("the selected notes", "[data-note][data-selected=true]"),
    ("the notes", "[data-note]"),
    ("the velocity lane", "[data-velocity-lane]"),
    (
        "the velocity of the note {note} of bar {bar}",
        "[data-stem][data-note-name={note}][data-note-bar={bar}] @ 0.5,0.05",
    ),
    ("the controller lane", "[data-cc-lane]"),
    ("point {n} of the controller lane", "[data-cc-lane] [data-point-index={n}]"),
    ("point {n} of the {lane} lane", "[data-cc-lane={lane}] [data-point-index={n}]"),
    ("the selected points", "[data-point][data-point-selected=true]"),
    ("the {lane} lane button", "[data-midi-lane={lane}]"),
    ("the top of the {lane} lane", "[data-lane-top={lane}]"),
    ("the {lane} lane", "[data-cc-lane={lane}]"),
    ("the grid {division}", "[data-grid={division}]"),
    ("the snap button", "[data-control=snap]"),
    ("the hear button", "[data-control=hear]"),
    ("the full editor button", "[data-control=full]"),
    ("the leave button", "[data-control=leave]"),
    ("the solo button", "[data-control=solo]"),
    ("the {tool} tool", "[data-midi-tool={tool}]"),
    ("the {panel} panel", "[data-midi-panel={panel}]"),
    ("the {dial} dial", "[data-dial={dial}]"),
    ("the apply button", "[data-control=apply]"),
    ("the keep button", "[data-control=keep]"),
    ("the note map {map}", "[data-note-map={map}]"),
    ("the group {group}", "[data-row-group={group}]"),
    ("the mute of {key}", "[data-key][data-key-name={key}] @ 0.75,0.5"),
    ("the solo of {key}", "[data-key][data-key-name={key}] @ 0.91,0.5"),
    ("the chosen row {key}", "[data-key][data-key-name={key}][data-chosen=true]"),
    ("the colour {colour}", "[data-row-colour={colour}]"),
    ("the chosen colour {colour}", "[data-row-colour={colour}][data-on=true]"),
    ("the row's name being typed", "[data-control=row-typed]"),
    // Its name: its eye and lock are to the right.
    ("the open item {item}", "[data-open-item={item}] @ 0.2,0.5"),
    ("the front item {item}", "[data-open-item={item}][data-on=true]"),
    ("the eye of {item}", "[data-item-eye={item}]"),
    ("the lock of {item}", "[data-item-lock={item}]"),
    ("the shut lock of {item}", "[data-item-lock={item}][data-on=true]"),
    ("the ghosts of {item}", "[data-ghost-of={item}]"),
    ("the chord {chord} over the roll", "[data-song-chord={chord}]"),
    ("the marker {marker} over the roll", "[data-song-marker={marker}]"),
    ("the ruler", "[data-roll-ruler]"),
    ("the lane button", "[data-control=lane]"),
    ("the marquee", "[data-marquee]"),
    ("the edit cursor", "[data-edit-cursor]"),
    ("the edit cursor at {beat}", "[data-edit-cursor={beat}]"),
    ("the pointer of {person}", "[data-pointer={person}]"),
    ("… in bar {bar}", "[data-roll-ruler] [data-roll-bar={bar}]"),
    ("… at beat {beat}", "[data-roll-ruler] [data-roll-beat={beat}]"),
];

/// Every gesture the editor has, and its binding: what the showcase's page
/// lists, so a gesture with no clip is a visible gap.
pub const GESTURES: &[(&str, &str)] = &[
    ("draw a note", "alt+drag on empty roll"),
    ("insert a note", "double-click empty roll"),
    ("select a note", "click a note"),
    ("add a note to the selection", "shift+click a note"),
    ("toggle a note in the selection", "ctrl+click a note"),
    ("marquee selection", "drag on empty roll (shift: added)"),
    ("select none", "click empty roll, or Escape"),
    ("select a row", "click a key"),
    ("select every note", "ctrl+A"),
    ("select notes like this one", "shift+double-click a note"),
    ("invert the selection", "ctrl+I"),
    ("move notes", "drag a note"),
    ("move notes off the grid", "shift+drag a note"),
    ("copy notes", "alt+drag or ctrl+drag a note"),
    ("resize a note's start", "drag a note's left edge"),
    ("resize a note's end", "drag a note's right edge"),
    ("erase a note", "double-click a note"),
    ("delete notes", "Delete"),
    ("duplicate notes", "ctrl+D"),
    ("transpose notes", "↑ ↓ (shift: an octave)"),
    ("nudge notes", "← →"),
    ("quantize notes", "Q"),
    ("mute notes", "M"),
    ("write notes with sharps", "#"),
    ("write notes with flats", "B"),
    ("let the rule spell notes", "N"),
    ("set a velocity", "drag a stem in the velocity lane"),
    ("add a controller point", "click a controller lane"),
    ("move a controller point", "drag a point"),
    ("remove a controller point", "double-click a point"),
    ("show another lane", "Shift+C, then the lane"),
    ("resize a lane", "drag its top edge"),
    ("draw in a lane", "alt+drag a lane"),
    ("draw a line in a lane", "Drag draws Line, then drag"),
    ("draw a curve in a lane", "Drag draws Curve, then drag"),
    ("draw a shape in a lane", "Drag draws Sine, then drag"),
    ("erase in a lane", "Erase (4), then drag a lane"),
    ("select points", "ctrl+drag a lane"),
    ("move points together", "drag a selected point"),
    ("bend a note", "Note bend, then drag the lane under it"),
    ("zoom across", "ctrl+wheel"),
    ("zoom the rows", "alt+wheel"),
    ("scroll the rows", "wheel"),
    ("scroll across", "shift+wheel"),
    ("change the grid", "click a division"),
    ("snap on and off", "the snap button"),
    ("draw with the pen", "Draw (2), then drag"),
    ("paint notes", "Paint (3), then drag"),
    ("erase along a stroke", "Erase (4), then drag"),
    ("cut notes", "Split (5), then drag"),
    ("join notes", "Glue (6), then click"),
    ("mute along a stroke", "Mute (7), then drag"),
    ("drag a note louder", "Louder (8), then drag up"),
    ("select along a line", "Lasso (9), then drag"),
    ("select a stretch of time", "drag the ruler"),
    ("select rows", "drag the keys"),
    ("quantize with swing", "Shift+Q, turn, Enter"),
    ("humanize notes", "Shift+H, turn, Enter"),
    ("strum chords", "Shift+R, turn, Enter"),
    ("change note lengths", "Shift+L, turn, Enter"),
    ("shape velocities", "Shift+V, turn, Enter"),
    ("transpose in the scale", "Shift+T, turn, Enter"),
    ("show a scale", "Shift+S"),
    ("find notes", "Shift+F, turn, Enter"),
    ("keep a panel's settings", "Keep"),
    ("name the rows", "Shift+N, then a set of names"),
    ("fold a group of rows", "click its header"),
    ("draw on a named row", "alt+drag it, or double-click"),
    ("move a note to another row", "drag it there"),
    ("mute a row", "its M"),
    ("hear a row alone", "its S"),
    ("name a row", "double-click it, type, Enter"),
    ("colour a row", "Rows, the row, a colour"),
    ("reorder the rows", "Rows, then drag a row"),
    ("show only the rows with notes", "Rows, then Used"),
    ("bring an item to the front", "click one of its notes, or its name"),
    ("move notes to another item", "Items, Move notes to it, then its name"),
    ("copy notes to another item", "Items, Copy notes to it, then its name"),
    ("edit several items together", "Items, All together, then as one"),
    ("hide an item", "its eye"),
    ("lock an item", "its lock"),
    (
        "move the edit cursor",
        "← → ↑ ↓ with nothing selected (ctrl: a beat; page up, page down: a bar)",
    ),
    ("write a note at the cursor", "I"),
    ("go from note to note", "Tab, shift+Tab"),
    ("go from chord to chord", "] ["),
    ("select from the cursor", "shift+← →"),
    ("change notes' length by key", "alt+← →"),
    ("change notes' velocity by key", "ctrl+↑ ↓"),
    ("hear a note", "click it, draw it, move it"),
    ("play a key", "press it (harder to its right), and drag"),
    ("scrub", "alt+drag the ruler"),
    ("hear a chord", "H: the selected notes, or those under the cursor"),
    ("hear the open items alone", "Solo"),
    ("edit in silence", "Hear"),
];

/// The gestures only an item edited in the arrangement has: each has a
/// clip there.
pub const INLINE_GESTURES: &[(&str, &str)] = &[
    ("edit an item where it lies", "shift+E with it selected, or Edit notes here"),
    ("draw a note in the arrangement", "alt+drag, as in the editor"),
    ("move a note in the arrangement", "drag it: the item stays"),
    ("make a note louder in the arrangement", "alt+drag it up"),
    ("open the full editor", "Editor, or double-click the item's name"),
];

#[cfg(test)]
mod tests;
