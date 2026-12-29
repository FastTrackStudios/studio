//! What the cells stand in: it holds the pointer that is on one, and tells
//! what it does.

use std::time::Duration;

use dioxus::prelude::*;

use crate::gesture::{Did, Hand, Press, Turn};

/// A second press this soon after the first puts a knob back to rest.
const TWICE: Duration = Duration::from_millis(300);

/// What a cell reaches of the [`MacroCells`] it is in.
#[derive(Clone, Copy)]
pub(crate) struct Cells {
    hand: Signal<Hand>,
    down: Callback<Press>,
    gone: Callback<()>,
    /// The page under them does, up and down.
    pub(crate) scrolls: bool,
}

impl Cells {
    pub(crate) fn press(self, press: Press) {
        self.down.call(press);
    }

    /// Where a pointer has the knob `id`, while it turns it.
    pub(crate) fn turning(self, id: &str) -> Option<f64> {
        self.hand.read().turning(id)
    }

    /// The cell of the knob `id` goes away: a drag on it is over.
    pub(crate) fn leaves(self, id: &str) {
        if self.hand.try_peek().is_ok_and(|hand| hand.is_on(id)) {
            self.gone.call(());
        }
    }
}

/// One press on a cell, for a page that hears the pointer over its whole
/// window: told of it from there, a drag goes on outside the cells.
#[derive(Clone, Copy)]
pub struct Follow {
    number: u32,
    hand: Signal<Hand>,
    moved: Callback<(f64, f64)>,
    up: Callback<()>,
}

impl Follow {
    /// Whether it is this pointer's.
    #[must_use]
    pub fn is_of(self, pointer: i32) -> bool {
        self.holds() && self.hand.peek().pointer() == Some(pointer)
    }

    /// Whose press it is.
    #[must_use]
    pub fn pointer(self) -> Option<i32> {
        self.hand.try_peek().ok()?.pointer()
    }

    /// The pointer is at `x` and `y` in the window. False once there is
    /// nothing to follow: it scrolls the page, or the cells are gone.
    #[must_use]
    pub fn to(self, x: f64, y: f64) -> bool {
        if self.holds() {
            self.moved.call((x, y));
        }
        self.holds()
    }

    /// The pointer let go.
    pub fn up(self) {
        if self.holds() {
            self.up.call(());
        }
    }

    fn holds(self) -> bool {
        self.hand.try_peek().is_ok_and(|hand| hand.holds(self.number))
    }
}

/// The cells of a page, [`MacroCell`](crate::MacroCell)s laid out as `class`
/// and `style` say.
#[component]
pub fn MacroCells(
    #[props(default)] class: String,
    #[props(default)] style: String,
    /// The page under them scrolls: a finger that goes up or down is the
    /// page's. As it is when they first show.
    #[props(default)]
    scrolls: bool,
    /// Which knob, by its id, and what turning it comes to.
    on_turn: EventHandler<(String, Turn)>,
    /// Told once a second press would be too late: two taps are never one.
    #[props(default)]
    on_tap: Option<EventHandler<String>>,
    /// Two taps with Alt: the knob's value is to be typed, at `x` and `y` in
    /// the window. Without it they are two taps.
    #[props(default)]
    on_type: Option<EventHandler<(String, f64, f64)>>,
    /// Given each press, to be told where it goes: the cells then don't
    /// listen for that themselves.
    #[props(default)]
    on_follow: Option<EventHandler<Follow>>,
    children: Element,
) -> Element {
    let mut hand = use_signal(Hand::default);
    let tell = use_callback(move |did: Option<(String, Did)>| match did {
        None => {}
        Some((id, Did::Turn(turn))) => on_turn.call((id, turn)),
        Some((id, Did::Tap)) => {
            if let Some(on_tap) = on_tap {
                on_tap.call(id);
            }
        }
        Some((id, Did::Type(x, y))) => match on_type {
            Some(on_type) => on_type.call((id, x, y)),
            None => on_turn.call((id, Turn::Rest)),
        },
    });
    let moved = use_callback(move |at: (f64, f64)| {
        let did = hand.write().moved(at);
        tell.call(did);
    });
    let up = use_callback(move |()| {
        let did = hand.write().up();
        tell.call(did);
    });
    let gone = use_callback(move |()| {
        let did = hand.write().gone();
        tell.call(did);
    });
    let down = use_callback(move |press: Press| {
        let held = hand.peek().pointer();
        if held.is_some_and(|pointer| pointer != press.pointer) {
            return;
        }
        // The same one again: it let go where nothing heard it.
        gone.call(());
        let did = hand.write().down(press);
        let number = hand.peek().number();
        if hand.peek().holds(number) {
            spawn(async move {
                futures_timer::Delay::new(TWICE).await;
                let did = hand.write().late(number);
                tell.call(did);
            });
            if let Some(on_follow) = on_follow {
                on_follow.call(Follow { number, hand, moved, up });
            }
        }
        tell.call(did);
    });
    use_context_provider(|| Cells { hand, down, gone, scrolls });
    // Gone with a pointer still on one: that drag is over.
    use_drop(move || {
        let did = hand.peek().clone().gone();
        if did.is_some() {
            tell.call(did);
        }
    });
    let holds = move |event: &PointerEvent| hand.peek().pointer() == Some(event.pointer_id());
    let alone = on_follow.is_none();
    rsx! {
        div {
            class: "{class}",
            style: "{style}",
            onpointermove: move |event: PointerEvent| {
                if !alone || !holds(&event) {
                    return;
                }
                let at = event.client_coordinates();
                moved.call((at.x, at.y));
                // The page stays where it is under a finger that turns.
                if hand.peek().is_turning() {
                    event.prevent_default();
                }
            },
            onpointerup: move |event: PointerEvent| {
                if !holds(&event) {
                    return;
                }
                // Nor is the end of a turn a press on what's under it.
                if hand.peek().is_turning() {
                    event.prevent_default();
                }
                up.call(());
            },
            // Heard here even where the page follows it, which may take it for
            // letting go: a finger that scrolls in a browser is taken away.
            onpointercancel: move |event: PointerEvent| {
                if holds(&event) {
                    gone.call(());
                }
            },
            onpointerleave: move |event: PointerEvent| {
                if alone && holds(&event) {
                    gone.call(());
                }
            },
            {children}
        }
    }
}
