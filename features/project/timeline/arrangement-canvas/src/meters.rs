//! The strips' meters, for the heads that show them: levels set as often as
//! they're measured, read by the painter, with a count that moves on each
//! change so the canvas asks for its next frame (no render, no element).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Each strip's levels, left and right, each 0 to 1 of its meter's height,
/// by the strip's guid; shared between whoever feeds them and the canvas.
#[derive(Clone, Default)]
pub struct Levels {
    by_strip: Rc<RefCell<HashMap<String, (f32, f32)>>>,
    changes: Rc<Cell<u64>>,
}

impl PartialEq for Levels {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.by_strip, &other.by_strip)
    }
}

impl Levels {
    #[must_use]
    pub fn new() -> Levels {
        Levels::default()
    }

    /// Strip `strip`'s levels now; a change moves [`Self::changes`].
    pub fn set(&self, strip: &str, levels: (f32, f32)) {
        let mut by_strip = self.by_strip.borrow_mut();
        if by_strip.get(strip) != Some(&levels) {
            by_strip.insert(strip.to_owned(), levels);
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    /// Strip `strip`'s levels, when it has any.
    #[must_use]
    pub fn get(&self, strip: &str) -> Option<(f32, f32)> {
        self.by_strip.borrow().get(strip).copied()
    }

    /// How many times the levels have changed.
    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_counted_and_the_same_levels_again_are_not() {
        let levels = Levels::new();
        levels.set("1", (0.5, 0.25));
        levels.set("1", (0.5, 0.25));
        assert_eq!((levels.changes(), levels.get("1")), (1, Some((0.5, 0.25))));
        levels.set("1", (0.6, 0.25));
        assert_eq!(levels.changes(), 2);
        assert_eq!(levels.get("2"), None);
    }
}
