//! The values the UI owns while a finger is on them.
//!
//! A fader cannot wait for the engine. Round-tripping every pixel of a drag
//! through a service — over a WebSocket, in the browser's case — puts the
//! cap behind the pointer by however long the trip takes, and the user feels
//! it as the control being loose. So the in-flight value belongs to the UI:
//! the drag writes a **draft**, the control renders the draft, and the
//! engine is told once, when the drag ends.
//!
//! **Press and release.** A drag is one gesture, so it is one edit (one undo
//! step), written on release with the value the user let go at
//! ([`commit`][crate::commit]). Nothing runs on a timer: what the
//! engine is told, and when, follows the pointer's events alone, so a
//! scripted drag lands the same way every run.
//!
//! **The engine echoes.** The released draft is still drawn until the
//! project's rows next change (the change that write made, or a later one):
//! retiring it at release would show the old value for the frame between the
//! write and its echo. A write that's refused drops the draft at once.
//!
//! Nothing here knows what a fader is. A draft is "a value the UI is holding
//! for this track", and volume is simply the first control that needs one.

use std::collections::HashMap;

use dioxus::prelude::*;

/// One value the UI is holding, and whether its gesture is over.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Draft {
    value: f64,
    /// The gesture is over and its value written; drawn until the rows
    /// move on.
    released: bool,
}

/// Which of a track's continuous values a draft is for.
///
/// One map keyed by both, rather than a map per field: a control holding a
/// value is the same mechanism whatever the value is, and the sync loop
/// should not grow a branch each time a control learns to drag.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Held {
    Volume,
    Pan,
    Width,
    /// The input trim, dB.
    Trim,
    /// A send's level.
    Send(mixer_view_model::SendId),
}

impl Held {
    /// The value a drag of `drag` holds.
    #[must_use]
    pub fn of(drag: mixer_view_model::hit::Drag) -> Held {
        use mixer_view_model::hit::Drag;
        match drag {
            Drag::Volume => Held::Volume,
            Drag::Pan => Held::Pan,
            Drag::Width => Held::Width,
            Drag::Trim => Held::Trim,
            Drag::Send(id) => Held::Send(id),
        }
    }
}

/// Every value the UI is currently holding, by track guid and field.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Drafts {
    held: Signal<HashMap<(String, Held), Draft>>,
}

impl Drafts {
    /// Must be called inside a component scope — it owns a Signal.
    pub fn new() -> Self {
        Self {
            held: Signal::new(HashMap::new()),
        }
    }

    /// The value to render for this track's `what`, if the UI is holding one.
    pub fn get(&self, guid: &str, what: Held) -> Option<f64> {
        self.held.read().get(&(guid.to_string(), what)).map(|d| d.value)
    }

    /// Is this value being held — and so should an inbound event for it be
    /// ignored?
    pub fn holds(&self, guid: &str, what: Held) -> bool {
        self.held.read().contains_key(&(guid.to_string(), what))
    }

    /// Is this value in the hand now: not let go and waiting for its rows.
    pub fn in_hand(&self, guid: &str, what: Held) -> bool {
        self.held.read().get(&(guid.to_string(), what)).is_some_and(|draft| !draft.released)
    }

    /// The value to render for this track's volume, if held.
    pub fn volume(&self, guid: &str) -> Option<f64> {
        self.get(guid, Held::Volume)
    }

    /// The value to render for this track's pan, if held.
    pub fn pan(&self, guid: &str) -> Option<f64> {
        self.get(guid, Held::Pan)
    }

    /// Record where the user has just dragged to. Grabbing a released
    /// draft again is a new gesture on it.
    pub fn set(&mut self, guid: &str, what: Held, value: f64) {
        self.held.write().insert((guid.to_string(), what), Draft { value, released: false });
    }

    /// Record where the user has just dragged this track's volume to.
    pub fn set_volume(&mut self, guid: &str, value: f64) {
        self.set(guid, Held::Volume, value);
    }

    /// Record where the user has just dragged this track's pan to.
    pub fn set_pan(&mut self, guid: &str, value: f64) {
        self.set(guid, Held::Pan, value);
    }

    /// The gesture ended: the value to write, if it moved. The draft stays
    /// drawn until [`Drafts::landed`].
    pub fn release(&mut self, guid: &str, what: Held) -> Option<f64> {
        let mut held = self.held.write();
        let draft = held.get_mut(&(guid.to_string(), what))?;
        draft.released = true;
        Some(draft.value)
    }

    /// The write of a released draft was refused: the engine's value is the
    /// one to draw.
    pub fn forget(&mut self, guid: &str, what: Held) {
        self.held.write().remove(&(guid.to_string(), what));
    }

    /// The gesture was called off: what it held is the project's again,
    /// nothing written. A draft let go before it still waits for its rows.
    pub fn cancel(&mut self) {
        if self.held.peek().values().any(|draft| !draft.released) {
            self.held.write().retain(|_, draft| draft.released);
        }
    }

    /// The project's rows moved on: every released draft has been written
    /// and its write is in them (or was refused), so the controls draw the
    /// project again.
    pub fn landed(&mut self) {
        if self.held.peek().values().any(|draft| draft.released) {
            self.held.write().retain(|_, draft| !draft.released);
        }
    }

    /// How many values the UI is holding. Zero means every control on
    /// screen is showing the engine's own state.
    pub fn count(&self) -> usize {
        self.held.read().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `body` with a runtime to own the drafts' signal.
    fn with_drafts(body: impl FnOnce(Drafts)) {
        let mut dom = VirtualDom::new(|| rsx! {});
        dom.rebuild_in_place();
        dom.in_scope(ScopeId::ROOT, || body(Drafts::new()));
    }

    #[test]
    fn a_drag_is_drawn_while_held_and_its_last_value_is_written_once_on_release() {
        with_drafts(|mut drafts| {
            assert_eq!(drafts.release("t", Held::Volume), None, "no drag, nothing to write");
            drafts.set_volume("t", 0.4);
            drafts.set_volume("t", 0.7);
            assert_eq!(drafts.volume("t"), Some(0.7), "drawn from the draft");
            assert!(drafts.in_hand("t", Held::Volume));
            assert_eq!(drafts.release("t", Held::Volume), Some(0.7), "the value let go at");
            assert!(!drafts.in_hand("t", Held::Volume), "let go");
            assert_eq!(drafts.volume("t"), Some(0.7), "still drawn until the rows move on");
            drafts.landed();
            assert_eq!(drafts.count(), 0, "the project's value is drawn again");
        });
    }

    #[test]
    fn a_drag_called_off_draws_the_project_again_and_leaves_one_let_go_before_it() {
        with_drafts(|mut drafts| {
            drafts.set_volume("t", 0.4);
            drafts.release("t", Held::Volume);
            drafts.set_pan("t", 0.2);
            drafts.set_pan("its group", 0.3);
            drafts.cancel();
            assert_eq!(
                (drafts.pan("t"), drafts.pan("its group"), drafts.volume("t")),
                (None, None, Some(0.4))
            );
        });
    }

    #[test]
    fn rows_moving_mid_drag_leave_it_held_and_a_refused_write_drops_it() {
        with_drafts(|mut drafts| {
            drafts.set_pan("t", 0.2);
            drafts.landed();
            assert_eq!(drafts.pan("t"), Some(0.2), "someone else's change doesn't end my drag");
            drafts.release("t", Held::Pan);
            drafts.forget("t", Held::Pan);
            assert_eq!(drafts.pan("t"), None);
        });
    }
}
