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
    /// Whose it is, when it glides from where it was drawn to where it is
    /// now (someone's pointer: heard a few dozen times a second, drawn
    /// every frame on its way) rather than jumping there.
    pub glide: Option<u64>,
}

impl Over {
    /// Whether the two are the same drawing, on the same row, of two spans
    /// of time.
    pub(crate) fn like(&self, other: &Over) -> bool {
        let spans = |over: &Over| over.end.is_some() && !over.full_width && over.glide.is_none();
        spans(self)
            && spans(other)
            && (self.page, self.key, self.layer) == (other.page, other.key, other.layer)
            && (self.top, self.height) == (other.top, other.height)
    }
}

/// A ride being written on a row: what the hand has said so far, drawn over
/// the curve it replaces up to the play cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Ride {
    /// The row's top and height, pixels, from the first row's top.
    pub top: f64,
    pub height: f64,
    /// (seconds, 0 at the row's foot to 1 at its top), in order.
    pub points: Rc<Vec<(f64, f64)>>,
    /// Where the hand holds it now, 0 to 1.
    pub held: f64,
}

/// How long a gliding page takes to get most of the way, seconds: the
/// time between two of someone's pointer updates, about.
const GLIDE_S: f64 = 0.05;

/// Where a gliding page is drawn, and when it was last drawn.
#[derive(Clone, Copy, Debug)]
struct Glide {
    shown: (f64, f64),
    at: web_time::Instant,
}

/// The pages over the lanes, in parts (one a feeder: the selections, the
/// pointers), shared between their feeders and the canvas, with a count of
/// changes.
#[derive(Clone, Default)]
pub struct Overlay {
    parts: Rc<RefCell<Vec<Vec<Over>>>>,
    changes: Rc<Cell<u64>>,
    /// Every page in the order they're drawn, put in it once a change: the
    /// canvas asks every frame.
    drawn: Rc<RefCell<Option<Rc<[Over]>>>>,
    /// Where each gliding page is drawn ([`Over::glide`]); none glide
    /// unless [`Overlay::glide`] says so (a window on the display's clock).
    glides: Rc<RefCell<std::collections::HashMap<u64, Glide>>>,
    gliding: Rc<Cell<bool>>,
    rides: Rc<RefCell<Vec<Ride>>>,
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
            self.drawn.take();
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    /// The rides being written now; a change moves [`Self::changes`].
    pub fn ride(&self, rides: Vec<Ride>) {
        if *self.rides.borrow() != rides {
            self.rides.replace(rides);
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    pub(crate) fn rides(&self) -> std::cell::Ref<'_, Vec<Ride>> {
        self.rides.borrow()
    }

    /// Every page, in the order they're drawn (by layer, then as given).
    #[must_use]
    pub fn pages(&self) -> Rc<[Over]> {
        self.drawn
            .borrow_mut()
            .get_or_insert_with(|| {
                let mut all: Vec<Over> = self.parts.borrow().iter().flatten().cloned().collect();
                all.sort_by_key(|over| over.layer);
                all.into()
            })
            .clone()
    }

    /// Gliding pages glide from now on (a window on the display's clock;
    /// one drawing frame for frame draws them where they are).
    pub fn glide(&self, on: bool) {
        self.gliding.set(on);
    }

    /// Where `over` is drawn now, `now`: where it is, or on its way there
    /// from where it was last drawn.
    #[must_use]
    pub fn placed(&self, over: &Over, now: web_time::Instant) -> (f64, f64) {
        let target = (over.start, over.top);
        let Some(who) = over.glide.filter(|_| self.gliding.get()) else {
            return target;
        };
        let mut glides = self.glides.borrow_mut();
        let glide = glides.entry(who).or_insert(Glide { shown: target, at: now });
        let dt = now.saturating_duration_since(glide.at).as_secs_f64();
        let k = 1.0 - (-dt / GLIDE_S).exp();
        glide.shown = (
            glide.shown.0 + (target.0 - glide.shown.0) * k,
            glide.shown.1 + (target.1 - glide.shown.1) * k,
        );
        glide.at = now;
        glide.shown
    }

    /// Whether a gliding page is still on its way (`px_per_second` across):
    /// the layer is drawn again until it's there.
    #[must_use]
    pub fn on_the_way(&self, px_per_second: f64) -> bool {
        if !self.gliding.get() {
            return false;
        }
        let glides = self.glides.borrow();
        // A big song's selected items are tens of thousands, none gliding.
        if glides.is_empty() {
            return false;
        }
        let parts = self.parts.borrow();
        parts
            .iter()
            .flatten()
            .filter_map(|over| Some((over, glides.get(&over.glide?)?)))
            .any(|(over, glide)| (over.start - glide.shown.0).abs() * px_per_second > 0.25 || (over.top - glide.shown.1).abs() > 0.25)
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
        Over {
            page: "selection.item",
            values: Values::new(),
            key: u64::from(layer),
            start: 1.0,
            end: Some(2.0),
            width: 2.0,
            top: 0.0,
            height: 10.0,
            full_width: false,
            layer,
            glide: None,
        }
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
        assert!(
            Rc::ptr_eq(&overlay.pages(), &overlay.pages()),
            "put in order once, however often it's drawn"
        );
        overlay.set(1, Vec::new());
        assert_eq!((overlay.changes(), overlay.pages().len()), (changes + 1, 2));
    }

    /// Someone's pointer, heard now and then and drawn every frame: always
    /// between where it was and where it is, there soon after the last word,
    /// and on another track by gliding down, not by a jump.
    #[test]
    fn a_pointer_glides_between_where_its_heard() {
        let overlay = Overlay::new();
        overlay.glide(true);
        let start = web_time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let heard = |seconds: f64, top: f64| Over {
            start: seconds,
            top,
            glide: Some(7),
            ..over(9)
        };
        assert_eq!(overlay.placed(&heard(0.0, 0.0), at(0)), (0.0, 0.0), "it comes where it is");
        let there = heard(10.0, 100.0);
        let mut last = (0.0, 0.0);
        for ms in (8..=400).step_by(8) {
            let now = overlay.placed(&there, at(ms));
            assert!(
                now.0 > last.0 && now.0 <= 10.0 && now.1 > last.1 && now.1 <= 100.0,
                "{ms} ms: {now:?}"
            );
            assert!(now.0 - last.0 < 2.0, "{ms} ms: no jump");
            last = now;
        }
        assert!((last.0 - 10.0).abs() < 0.01 && (last.1 - 100.0).abs() < 0.1, "there: {last:?}");
        overlay.glide(false);
        assert_eq!(
            overlay.placed(&heard(3.0, 5.0), at(401)),
            (3.0, 5.0),
            "a picture drawn alone has it where it is"
        );
    }
}
