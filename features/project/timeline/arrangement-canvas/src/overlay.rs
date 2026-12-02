//! What's drawn over the lanes for the people here (presence: selections,
//! razor areas, someone's edit cursor, what each is in the middle of, their
//! pointers): pages placed in time and rows, fed between renders by leaves
//! of their own, so presence changing redraws the canvas alone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use theme::pages::Values;

/// A page over the lanes.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    /// The page that draws it (`selection.item`, `cursor.other`…), its
    /// fields, and what its drawing depends on besides its size.
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
    /// Where it starts across, seconds; where it ends, if it spans time
    /// (else it's `width` pixels wide), and its least width, pixels.
    pub start: f64,
    pub end: Option<f64>,
    pub width: f64,
    /// Its top and height, pixels, from the first row's top.
    pub top: f64,
    pub height: f64,
    /// Across the whole view whatever the time (a selected track's row).
    pub full_width: bool,
    /// Drawn in this order, lowest first.
    pub layer: u8,
}

/// The pages over the lanes, in parts (one a feeder: the selections, the
/// pointers), shared between their feeders and the canvas, with a count of
/// changes.
#[derive(Clone, Default)]
pub struct Overlay {
    parts: Rc<RefCell<Vec<Vec<Over>>>>,
    changes: Rc<Cell<u64>>,
}

impl PartialEq for Overlay {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.parts, &other.parts)
    }
}

impl Overlay {
    #[must_use]
    pub fn new() -> Overlay {
        Overlay::default()
    }

    /// Part `part`'s pages now; a change moves [`Self::changes`].
    pub fn set(&self, part: usize, pages: Vec<Over>) {
        let mut parts = self.parts.borrow_mut();
        if parts.len() <= part {
            parts.resize(part + 1, Vec::new());
        }
        if parts[part] != pages {
            parts[part] = pages;
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    /// Every page, in the order they're drawn (by layer, then as given).
    #[must_use]
    pub fn pages(&self) -> Vec<Over> {
        let mut all: Vec<Over> = self.parts.borrow().iter().flatten().cloned().collect();
        all.sort_by_key(|over| over.layer);
        all
    }

    /// How many times the pages have changed.
    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(layer: u8) -> Over {
        Over { page: "selection.item", values: Values::new(), key: u64::from(layer), start: 1.0, end: Some(2.0), width: 2.0, top: 0.0, height: 10.0, full_width: false, layer }
    }

    #[test]
    fn parts_are_kept_apart_drawn_by_layer_and_only_a_change_is_counted() {
        let overlay = Overlay::new();
        overlay.set(1, vec![over(30)]);
        overlay.set(0, vec![over(8), over(4)]);
        assert_eq!(overlay.pages().iter().map(|over| over.layer).collect::<Vec<_>>(), [4, 8, 30]);
        let changes = overlay.changes();
        overlay.set(1, vec![over(30)]);
        assert_eq!(overlay.changes(), changes, "the same pages again: no change");
        overlay.set(1, Vec::new());
        assert_eq!((overlay.changes(), overlay.pages().len()), (changes + 1, 2));
    }
}
