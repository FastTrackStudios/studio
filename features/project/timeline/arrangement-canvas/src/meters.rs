//! The strips' meters, for the heads that show them: levels set as often as
//! they're measured, read by the painter, with a count that moves on each
//! change so the canvas asks for its next frame (no render, no element).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// A temporary track control position while dragging.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Knob {
    Volume { gain: f64, fader: f64 },
    Pan(f64),
}

/// Each strip's levels, left and right, each 0 to 1 of its meter's height,
/// by the strip's guid; shared between whoever feeds them and the canvas.
#[derive(Clone, Default)]
pub struct Levels {
    by_strip: Rc<RefCell<HashMap<String, (f32, f32)>>>,
    changes: Rc<Cell<u64>>,
    held: Rc<RefCell<HashMap<String, Knob>>>,
    /// The knobs their envelopes move, where they are now.
    played: Rc<RefCell<HashMap<String, Vec<Knob>>>>,
    turns: Rc<Cell<u64>>,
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

    /// Replace the whole hand, including any other strips moving with it.
    pub fn hold(&self, positions: HashMap<String, Knob>) {
        if *self.held.borrow() != positions {
            self.held.replace(positions);
            self.turns.set(self.turns.get().wrapping_add(1));
        }
    }

    /// Where envelopes put the strips' knobs now: under a hand's own.
    pub fn play(&self, positions: HashMap<String, Vec<Knob>>) {
        if *self.played.borrow() != positions {
            self.played.replace(positions);
            self.turns.set(self.turns.get().wrapping_add(1));
        }
    }

    pub(crate) fn turns(&self) -> u64 {
        self.turns.get()
    }

    pub(crate) fn preview(&self, head: &crate::Head) -> Option<crate::Head> {
        use std::hash::{Hash, Hasher};
        let strip = head.strip.as_ref()?;
        let (held, played) = (self.held.borrow(), self.played.borrow());
        let knobs: Vec<Knob> = played.get(strip).into_iter().flatten().chain(held.get(strip)).copied().collect();
        if knobs.is_empty() {
            return None;
        }
        let mut preview = head.clone();
        for knob in knobs {
            preview.values = match knob {
                Knob::Volume { gain, fader } => preview.values.num("track.volume", gain).num("track.fader", fader),
                Knob::Pan(value) => preview.values.num("track.pan", value),
            };
        }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        preview.values.key().hash(&mut hash);
        preview.key = hash.finish();
        Some(preview)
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

#[test]
fn a_turn_repaints_only_the_held_controls_and_release_reveals_the_original() {
    let levels = Levels::new();
    let head = crate::Head {
        strip: Some("4".into()),
        page: "tcp.row",
        key: 1,
        values: theme::pages::Values::new().num("track.volume", 1.).num("track.pan", 0.),
        meter: None,
        at_height: None,
    };
    let other = crate::Head {
        strip: Some("5".into()),
        ..head.clone()
    };
    let gain = Knob::Volume { gain: 0.5, fader: 0.4 };
    levels.hold(HashMap::from([("4".into(), gain)]));
    levels.hold(HashMap::from([("4".into(), gain)]));
    assert_eq!(levels.turns(), 1);
    let shown = levels.preview(&head).unwrap();
    assert_eq!(shown.values.num_of("track.volume"), Some(0.5));
    assert_eq!(shown.values.num_of("track.fader"), Some(0.4));
    assert!(levels.preview(&other).is_none());
    levels.hold(HashMap::from([("4".into(), Knob::Pan(-0.7))]));
    let pan = levels.preview(&head).unwrap();
    assert_ne!(shown.key, pan.key);
    assert_eq!(pan.values.num_of("track.pan"), Some(-0.7));
    // The envelopes' own places show under it, and stay once it's let go.
    levels.play(HashMap::from([("4".into(), vec![gain, Knob::Pan(0.25)])]));
    let both = levels.preview(&head).unwrap();
    assert_eq!(both.values.num_of("track.pan"), Some(-0.7), "the hand's");
    assert_eq!(both.values.num_of("track.volume"), Some(0.5));
    levels.hold(HashMap::new());
    assert_eq!(levels.preview(&head).unwrap().values.num_of("track.pan"), Some(0.25));
    levels.play(HashMap::new());
    assert!(levels.preview(&head).is_none());
    assert_eq!(head.values.num_of("track.volume"), Some(1.));
    assert_eq!(levels.turns(), 5);
}
