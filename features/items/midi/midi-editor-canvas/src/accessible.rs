//! What the editor draws, as an accessibility client sees it: the tool
//! bar's buttons and each note on screen, named for a person ("C4, bar 3
//! beat 2"), where it is drawn, so a screen reader or an automation tool
//! can read a part and click a note.

use blitz_dom::{AccessibleBounds, AccessibleChild};

use crate::{ButtonKind, Camera, Note, NoteKind, Sheet};

/// The buttons and the notes `camera` shows of `sheet` in a widget of
/// `size` CSS pixels. Each note is cut to the roll, so its middle is where
/// a click reaches it.
#[must_use]
pub fn accessible(sheet: &Sheet, camera: &Camera, size: (f64, f64)) -> Vec<AccessibleChild> {
    if sheet.empty.is_some() {
        return Vec::new();
    }
    let s = sheet.sizes;
    let top = s.bar + s.ruler + s.band * sheet.bands.len() as f64;
    let roll = Edges {
        left: s.keys,
        top,
        right: size.0,
        bottom: (size.1 - s.velocity - sheet.lanes.iter().map(|lane| lane.height).sum::<f64>()).max(top),
    };
    let buttons = sheet.bar.iter().filter_map(|button| {
        let dial = button.kind == ButtonKind::Dial;
        let name = if dial { "dial.label" } else { "button.label" };
        let label = button.values.text_of(name).filter(|label| !label.is_empty())?;
        Some(AccessibleChild {
            key: BUTTON | button.key >> 1,
            role: if dial { "slider" } else { "button" },
            label: label.to_owned(),
            value: button.values.text_of("dial.value").map(str::to_owned),
            bounds: AccessibleBounds {
                x: button.x,
                y: button.row,
                width: button.width,
                height: super::BAR_ROW,
            },
            ..AccessibleChild::default()
        })
    });
    let notes = sheet.notes.iter().filter_map(|note| note_child(sheet, note, camera, roll));
    buttons.chain(notes).collect()
}

/// A note as a cell of the roll, when any of it is on screen.
fn note_child(sheet: &Sheet, note: &Note, camera: &Camera, roll: Edges) -> Option<AccessibleChild> {
    let (x0, x1) = (camera.x_of(note.start, sheet.tpq), camera.x_of(note.end, sheet.tpq));
    let y = camera.y_of(note.pitch);
    let half = (camera.row - 1.0).max(1.0) / 2.0;
    let (from, to) = if note.kind == NoteKind::Mark {
        (x0 - half, x0 + half)
    } else {
        (x0, x0 + (x1 - x0).max(2.0))
    };
    let drawn = Edges {
        left: roll.left + from,
        top: roll.top + y,
        right: roll.left + to,
        bottom: roll.top + y + (camera.row - 1.0).max(1.0),
    };
    let bounds = drawn.within(roll)?;
    // A run of notes too narrow to tell apart is one cell.
    let several = if note.kind == NoteKind::Run { "Notes on " } else { "" };
    let velocity = note.values.num_of("note.velocity").map(|v| (v * 127.0).round());
    Some(AccessibleChild {
        key: note_key(note),
        role: "gridcell",
        label: format!(
            "{several}{}, {}",
            note.name.clone().unwrap_or_else(|| pitch_name(note.pitch)),
            place(sheet, note.start)
        ),
        value: velocity.map(|v| format!("velocity {v}")),
        selected: Some(note.values.flag_of("note.selected")),
        name: Some(format!("note:{}@{}", note.pitch, note.start)),
        bounds,
        ..AccessibleChild::default()
    })
}

/// Set on a button's key, never on a note's.
const BUTTON: u64 = 1 << 63;

/// A note's key: its pitch and start, the same while it is selected or
/// its velocity changes.
fn note_key(note: &Note) -> u64 {
    (u64::from(note.pitch) << 48 | (note.start.max(0.0) as u64 & ((1 << 48) - 1))) & !BUTTON
}

/// `C4` for 60, `F#2` for 42.
fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[usize::from(pitch % 12)], i32::from(pitch / 12) - 1)
}

/// Where `ticks` is, by the ruler's bars: "bar 3 beat 2", or "beat 2.5"
/// off the beat; by quarter notes when the ruler has no bars.
fn place(sheet: &Sheet, ticks: f64) -> String {
    let bar = sheet.marks.iter().rfind(|mark| mark.bar && mark.ticks <= ticks);
    let (label, from) = bar.map_or(("", 0.0), |mark| (mark.label.as_str(), mark.ticks));
    let beat = (ticks - from) / sheet.tpq.max(f64::EPSILON) + 1.0;
    let beat = if (beat - beat.round()).abs() < 1e-6 {
        format!("{}", beat.round())
    } else {
        format!("{:.2}", beat).trim_end_matches('0').to_owned()
    };
    if label.is_empty() {
        format!("beat {beat}")
    } else {
        format!("bar {label} beat {beat}")
    }
}

/// A box by its edges, CSS pixels.
#[derive(Clone, Copy)]
struct Edges {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Edges {
    /// What of it is inside `view`, when any is.
    fn within(self, view: Edges) -> Option<AccessibleBounds> {
        let (left, top) = (self.left.max(view.left), self.top.max(view.top));
        let (right, bottom) = (self.right.min(view.right), self.bottom.min(view.bottom));
        (right > left && bottom > top).then_some(AccessibleBounds {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }
}
