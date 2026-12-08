//! What the surface screen draws and what each gesture asks for, pure:
//! where an element sits in the pane ([`Cells`]), a fader's value at a
//! point ([`fader_value`]), a desk entry's and a song's press, and the
//! readings a fader's move runs with.

use action_call::{Call, Value};
use screen_surface::{
    document::{Grid, Place, Surface, Variable},
    press::reading,
    readings::{Reading, Readings, Record},
};

/// The gap between elements, pixels.
pub const GAP: f64 = 4.0;

/// The pane's size, and the grid stretched over it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cells {
    pub width: f64,
    pub height: f64,
    pub grid: Grid,
}

/// A rectangle in the pane, pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Cells {
    /// Where `at` is drawn: its cells, less half a gap each side.
    pub fn rect(&self, at: Place) -> Rect {
        let (w, h) = (self.width / f64::from(self.grid.columns), self.height / f64::from(self.grid.rows));
        let half = GAP / 2.0;
        Rect {
            left: f64::from(at.x) * w + half,
            top: f64::from(at.y) * h + half,
            width: (f64::from(at.w) * w - GAP).max(1.0),
            height: (f64::from(at.h) * h - GAP).max(1.0),
        }
    }

    /// The cell under a point of the pane, inside the grid.
    pub fn cell_at(&self, x: f64, y: f64) -> (u16, u16) {
        let column = (x / self.width * f64::from(self.grid.columns))
            .floor()
            .clamp(0.0, f64::from(self.grid.columns - 1));
        let row = (y / self.height * f64::from(self.grid.rows))
            .floor()
            .clamp(0.0, f64::from(self.grid.rows - 1));
        (column as u16, row as u16)
    }
}

/// A vertical fader's value with the pointer `from_top` pixels down a
/// track `height` tall: `max` at the top, `min` at the bottom.
pub fn fader_value(from_top: f64, height: f64, min: f32, max: f32) -> f32 {
    let up = if height > 0.0 {
        (1.0 - from_top / height).clamp(0.0, 1.0)
    } else {
        0.0
    };
    min + (max - min) * up as f32
}

/// How full a fader showing `value` is, 0 to 1.
pub fn fader_fill(value: f64, min: f32, max: f32) -> f64 {
    let span = f64::from(max - min);
    if span.abs() < f64::EPSILON {
        0.0
    } else {
        ((value - f64::from(min)) / span).clamp(0.0, 1.0)
    }
}

/// The surface's variables as they start, read as `var.<name>`.
pub fn starting(variables: &[Variable]) -> Readings {
    let mut readings = Readings::default();
    for variable in variables {
        readings.set(
            format!("var.{}", variable.name),
            variable.initial.as_deref().map_or(Reading::Number(0.0), reading),
        );
    }
    readings
}

/// The readings a fader's move runs with: `value`, and each record's
/// fields as `each.<field>` (one set per record; one with no records
/// when the fader has no `each`).
pub fn move_readings(readings: &Readings, value: f32, each: Option<&str>) -> Vec<Readings> {
    let mut base = readings.clone();
    base.set("value", Reading::Number(f64::from(value)));
    let Some(each) = each else { return vec![base] };
    readings
        .list(each)
        .iter()
        .map(|record| {
            let mut one = base.clone();
            for (field, reading) in record {
                one.set(format!("each.{field}"), reading.clone());
            }
            one
        })
        .collect()
}

fn whole(record: &Record, field: &str) -> Option<u64> {
    match record.get(field)? {
        Reading::Number(n) if *n >= 0.0 => Some(*n as u64),
        _ => None,
    }
}

fn on(record: &Record, field: &str) -> bool {
    record.get(field).is_some_and(Reading::truthy)
}

/// What pressing (`down`) or letting go of a desk entry asks for: a latch
/// selects on the press; a flash is held from the press to the letting go
/// (`desk_view::model::EntryButton::press`'s rule, by name).
pub fn entry_press(entry: &Record, down: bool) -> Option<Call> {
    let (column, id) = (whole(entry, "column")?, whole(entry, "entry")?);
    let call = |name: &str| Call::new(name).with("column", Value::Uint(column)).with("entry", Value::Uint(id));
    match (on(entry, "flash"), down) {
        (true, down) => Some(call("playback.flash_entry").with("down", Value::Bool(down))),
        (false, true) => Some(call("playback.select_entry")),
        (false, false) => None,
    }
}

/// Loading a song of the set.
pub fn song_press(song: &Record) -> Option<Call> {
    Some(Call::new("perform.go_to_song").with("entry", Value::Uint(whole(song, "entry")?)))
}

/// Going to `fraction` of the song.
pub fn seek_press(readings: &Readings, fraction: f64) -> Option<Call> {
    let (start, length) = (readings.number("song.start").unwrap_or(0.0), readings.number("song.length")?);
    Some(Call::new("transport.seek").with("seconds", Value::Float(start + length * fraction.clamp(0.0, 1.0))))
}

/// One column of the desk and its entries.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskColumn {
    pub column: Record,
    pub entries: Vec<Record>,
}

/// The desk's columns the `families` filter keeps (all, when empty), each
/// with its entries, in the desk's order.
pub fn columns(columns: &[Record], entries: &[Record], families: &[String]) -> Vec<DeskColumn> {
    let kept = |record: &Record| {
        families.is_empty()
            || record
                .get("family")
                .is_some_and(|family| families.iter().any(|f| *f == family.text()))
    };
    let mut by_column: std::collections::BTreeMap<Option<u64>, Vec<Record>> = std::collections::BTreeMap::new();
    for entry in entries {
        by_column.entry(whole(entry, "column")).or_default().push(entry.clone());
    }
    columns
        .iter()
        .filter(|column| kept(column))
        .map(|column| DeskColumn {
            column: column.clone(),
            entries: by_column.remove(&whole(column, "column")).unwrap_or_default(),
        })
        .collect()
}

/// The surface's own variables over Studio's readings.
pub fn all(readings: &Readings, variables: &Readings) -> Readings {
    readings.with(variables)
}

/// A surface's variables' readings, kept if it still has them and started
/// afresh for those it gained (after an edit or a reload).
pub fn carried(surface: &Surface, kept: &Readings) -> Readings {
    let mut readings = starting(&surface.variables);
    for variable in &surface.variables {
        let path = format!("var.{}", variable.name);
        if let Some(reading) = kept.get(&path) {
            readings.set(path, reading.clone());
        }
    }
    readings
}
