//! What the lanes draw, as an accessibility client sees it: each row on
//! screen, and each item on it, where it is drawn, so a screen reader or an
//! automation tool can read the arrangement and click an item by name.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blitz_dom::{AccessibleBounds, AccessibleChild};

use crate::model::{Camera, LANE_MIN_PX, Lanes, Plan, Shown};

/// The rows and items `camera` shows of `lanes`, in the widget's own CSS
/// pixels (the track panel at its left, the ruler above), each item
/// selected when its guid is in `selected`. Each is cut to the lanes' box,
/// so its middle is where a click reaches it.
#[must_use]
pub fn accessible(lanes: &Lanes, camera: &Camera, selected: &HashSet<Arc<str>>) -> Vec<AccessibleChild> {
    let plan = Plan::of(lanes, camera.rows);
    let view = Box2 {
        left: lanes.panel,
        top: lanes.top,
        right: lanes.panel + camera.width,
        bottom: camera.height,
    };
    let y0 = lanes.top - camera.top;
    let mut shown = Vec::new();
    for index in plan.between(camera.top, camera.top + (camera.height - lanes.top).max(0.0)) {
        let (top, height) = plan.span(index);
        let whole_row = Box2 {
            left: view.left,
            top: y0 + top,
            right: view.right,
            bottom: y0 + top + height,
        };
        let Some(bounds) = whole_row.within(view) else { continue };
        let track = track_name(lanes, index);
        shown.push(AccessibleChild {
            key: row_key(index),
            role: "row",
            label: track.clone(),
            bounds,
            ..AccessibleChild::default()
        });
        let row = RowDrawn {
            index,
            track: &track,
            top: y0 + top,
            height,
            share: plan.share(index),
            folded: folded(lanes, index, plan.share(index)),
        };
        shown.extend(
            lanes.items[lanes.items_on(index)]
                .iter()
                .filter_map(|item| item_child(item, &row, (camera, view), selected)),
        );
    }
    shown
}

/// A row as it is drawn: what an item on it needs to be placed.
struct RowDrawn<'a> {
    index: usize,
    track: &'a str,
    top: f64,
    height: f64,
    share: f64,
    /// Its take lanes are too thin to read: what plays fills the row.
    folded: bool,
}

/// An item as a cell of its row's grid, when any of it is on screen.
fn item_child(item: &Shown, row: &RowDrawn<'_>, (camera, view): (&Camera, Box2), selected: &HashSet<Arc<str>>) -> Option<AccessibleChild> {
    if row.folded && !item.plays {
        return None;
    }
    let (top, height) = item
        .band
        .filter(|_| !row.folded)
        .map_or((1.0, row.height - 3.0), |(top, height)| (top * row.share, height * row.share));
    let drawn = Box2 {
        left: view.left + camera.x_of(item.start),
        top: row.top + top,
        right: view.left + camera.x_of(item.start + item.length).max(camera.x_of(item.start) + 2.0),
        bottom: row.top + top + height.max(1.0),
    };
    let bounds = drawn.within(view)?;
    Some(AccessibleChild {
        key: item_key(row.index, item),
        parent: Some(row_key(row.index)),
        role: "gridcell",
        label: item_label(item, row.track),
        selected: (!item.id.is_empty()).then(|| selected.contains(&item.id)),
        name: Some(format!("{}@{:.3}", row.track, item.start)),
        bounds,
        ..AccessibleChild::default()
    })
}

/// "Kick 1, Drums, 0:04.000 to 0:06.500": its name (or its kind), its
/// track, and where it is in the song.
fn item_label(item: &Shown, track: &str) -> String {
    let kind = match item.page {
        "item.audio" => "Audio item",
        "item.midi" => "MIDI item",
        "item.score" => "Score item",
        "comp.area" => "Comp area",
        _ => "Item",
    };
    let name = if item.name.is_empty() { kind } else { &item.name };
    format!("{name}, {track}, {} to {}", clock(item.start), clock(item.start + item.length))
}

/// Seconds as minutes and seconds to the millisecond: `1:04.250`.
fn clock(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", millis / 60_000, millis / 1000 % 60, millis % 1000)
}

/// Its track's name, from its head in the panel; a row with none (an
/// envelope's) by its number.
fn track_name(lanes: &Lanes, index: usize) -> String {
    lanes.rows[index]
        .head
        .as_ref()
        .and_then(|head| head.values.text_of("track.name"))
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Row {}", index + 1), str::to_owned)
}

fn folded(lanes: &Lanes, index: usize, share: f64) -> bool {
    lanes.rows[index]
        .layers
        .first()
        .is_some_and(|layer| layer.height * share < LANE_MIN_PX)
}

/// A row's key: its place, which is what a client reads it by.
fn row_key(index: usize) -> u64 {
    (1 << 48) | index as u64
}

/// An item's key: its row, start and name, the same while it is selected,
/// muted or redrawn (its drawing key changes with each).
fn item_key(row: usize, item: &Shown) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (row, item.start.to_bits(), item.length.to_bits(), &*item.name, item.page).hash(&mut hasher);
    hasher.finish() & !(1 << 48)
}

/// A box by its edges, CSS pixels.
#[derive(Clone, Copy)]
struct Box2 {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Box2 {
    /// What of it is inside `view`, when any is.
    fn within(self, view: Box2) -> Option<AccessibleBounds> {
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
