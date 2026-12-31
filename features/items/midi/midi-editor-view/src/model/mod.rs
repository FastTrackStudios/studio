//! The editor with no window: what it draws and what each gesture sends,
//! as pure functions of plain values. Everything the view does is here, so
//! everything it does is tested here.

pub mod bar;
pub mod camera;
pub mod gesture;
pub mod grid;
pub mod index;
pub mod lane_draw;
pub mod lanes;
pub mod layout;
pub mod measure;
pub mod mouse;
pub mod pointer;
pub mod roll;
pub mod rows;
pub mod stroke;

use item::{Item, ItemId};

/// Ticks a quarter note, as a float for drawing.
pub const TPQ: f64 = midi_item::TICKS_PER_QUARTER as f64;

/// The item an editor opens on: the first MIDI item selected, else none.
/// `items` is the project's, in its order.
pub fn opened<'a>(items: impl IntoIterator<Item = &'a Item> + Copy, selected: &[ItemId]) -> Option<&'a Item> {
    selected
        .iter()
        .find_map(|id| items.into_iter().find(|item| item.id == *id && item.kind == midi_item::KIND))
}

#[cfg(test)]
mod tests;
