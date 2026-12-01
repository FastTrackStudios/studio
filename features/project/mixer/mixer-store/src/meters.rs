//! Meters, from the engine's measurement.
//!
//! (Moved from old `daw-ui`. The levels now come in as the `mixer`
//! contract's [`Levels`], a Measurement keyed by strip, handed to
//! [`MeterFeed`] by whoever reads the engine; the text below is the old
//! subscription's, whose shape the feed keeps.)
//!
//! There is no meter design in here, and that is the point. The backend
//! already publishes one argless subscription carrying the **whole mixer**
//! at ~30Hz — four floats per track, linear 0..1 — with peak-hold computed
//! publisher-side so both backends produce identical ballistics, gated on
//! subscriber count so a closed mixer costs the engine nothing, and dropping
//! frames rather than stalling under backpressure. So this is plumbing:
//! subscribe once, index the frame onto per-track levels, render.
//!
//! **One subscription for the whole mixer.** A per-strip subscription would
//! be N times the messages for the same bytes, and it would throw away the
//! thing that makes the frame cheap.
//!
//! # The alignment, which fails silently
//!
//! The frame is indexed by *track position*, not by guid. Anything that
//! reorders tracks — an add, a remove, a move — re-aims every index at a
//! different track, and the failure does not look like a failure: the meters
//! still move, they are just each showing somebody else's level. The
//! ordering therefore lives in [`TrackStore`][crate::TrackStore],
//! which is the thing that already hears about adds, removes and moves, and
//! a frame whose length disagrees with it is dropped rather than guessed at.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use dioxus::prelude::*;
use mixer::{Levels as TrackLevels, StripId};

/// Every strip's current levels, one signal per strip: a strip's meter
/// reads its own, so a reading that moved re-renders that meter alone, and
/// a frame where nothing moved re-renders none.
#[derive(Clone)]
pub struct Meters {
    /// Each strip's signal, by guid. Not itself a signal: finding a
    /// strip's subscribes to nothing.
    strips: Rc<RefCell<HashMap<String, Signal<TrackLevels>>>>,
    /// What owns every strip's signal: the scope the meters were made in,
    /// so a meter mounted before any frame mentions its strip has one too.
    owner: ScopeId,
}

impl PartialEq for Meters {
    fn eq(&self, other: &Meters) -> bool {
        Rc::ptr_eq(&self.strips, &other.strips)
    }
}

impl Meters {
    /// Must be called inside a component scope: it owns the strips' signals.
    pub fn new() -> Self {
        Self {
            strips: Rc::default(),
            owner: dioxus::dioxus_vdom::current_scope_id(),
        }
    }

    /// This strip's signal, made (at silence) if no frame has mentioned it.
    pub fn signal(&self, guid: &str) -> Signal<TrackLevels> {
        *self
            .strips
            .borrow_mut()
            .entry(guid.to_string())
            .or_insert_with(|| Signal::new_in_scope(TrackLevels::default(), self.owner))
    }

    /// This strip's levels, or silence if no frame has mentioned it; read
    /// in a component, it re-renders when that strip's reading moves.
    pub fn levels(&self, guid: &str) -> TrackLevels {
        self.signal(guid).cloned()
    }

    /// Index one frame onto `order`: each strip whose reading moved is set,
    /// the others aren't touched (a silent project still pumps thirty
    /// identical frames a second, and setting them would re-render every
    /// meter in the window each time). A strip the frame no longer has
    /// reads silence.
    ///
    /// A frame that does not have exactly one entry per known track is
    /// **dropped**. That happens for a beat after a track is added or
    /// removed, while the frame and the track list disagree about how many
    /// tracks exist — and showing a stale meter for that beat is much
    /// better than showing every strip its neighbour's level, which is what
    /// indexing a mismatched frame would do.
    pub fn apply(&mut self, order: &[String], frame: &[TrackLevels]) {
        if order.len() != frame.len() {
            return;
        }
        let set = |mut signal: Signal<TrackLevels>, levels: TrackLevels| {
            if *signal.peek() != levels {
                signal.set(levels);
            }
        };
        for (guid, levels) in order.iter().zip(frame) {
            set(self.signal(guid), *levels);
        }
        // A set, not `order.contains`: a scan per strip is quadratic in
        // the size of the mixer, thirty times a second.
        let live: HashSet<&str> = order.iter().map(String::as_str).collect();
        let gone: Vec<Signal<TrackLevels>> = self
            .strips
            .borrow()
            .iter()
            .filter(|(guid, _)| !live.contains(guid.as_str()))
            .map(|(_, signal)| *signal)
            .collect();
        for signal in gone {
            set(signal, TrackLevels::default());
        }
    }
}

impl Default for Meters {
    fn default() -> Self {
        Self::new()
    }
}

/// The meters from context, creating and providing one if this is the first
/// asker — same provide-or-consume shape as the track store, so a meter can
/// draw in a test with nothing behind it.
pub fn use_meters() -> Meters {
    use_hook(|| match try_consume_context::<Meters>() {
        Some(m) => m,
        None => provide_context(Meters::new()),
    })
}

/// Keep `meters` fed from the engine's measurement: every strip's levels,
/// read at the reader's pace (the mixer's host updates `levels` as often
/// as it reads them; ~30 Hz is what the old pump sent).
///
/// Mount **once**, high up: one feed serves every strip.
#[component]
pub fn MeterFeed(levels: ReadSignal<Vec<(StripId, TrackLevels)>>) -> Element {
    let meters = use_meters();

    use_effect(move || {
        let mut meters = meters.clone();
        let (order, frame): (Vec<String>, Vec<TrackLevels>) =
            mixer_view_model::levels_by_guid(&levels.read()).into_iter().unzip();
        meters.apply(&order, &frame);
    });

    rsx! {}
}

