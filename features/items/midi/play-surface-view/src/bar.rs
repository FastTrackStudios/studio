//! A value drawn as a short bar and dragged across it: the velocity, the
//! modulation, and the bend, which springs back.

use dioxus::prelude::*;
use play_surface::{BEND, Message, Surface, VELOCITY};

use crate::hands::{Hands, Held};

/// How far across a whole drag is, px.
const TRACK: f64 = 72.0;

/// What a bar turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turned {
    Velocity,
    Modulation,
    Bend,
}

impl Turned {
    /// Set on `surface` to `to` (0 to 1), and what that sends.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 1 of a small range")]
    pub fn set(self, surface: &mut Surface, to: f64) -> Option<Message> {
        let to = to.clamp(0.0, 1.0);
        match self {
            Turned::Velocity => {
                surface.set_velocity((to * 127.0).round() as u8);
                None
            }
            Turned::Modulation => surface.set_modulation((to * 127.0).round() as u8),
            Turned::Bend => surface.set_bend(((to * 2.0 - 1.0) * f64::from(BEND)).round() as i16),
        }
    }

    /// Where a double-click puts it.
    fn rest(self) -> f64 {
        match self {
            Turned::Velocity => f64::from(VELOCITY) / 127.0,
            Turned::Modulation => 0.0,
            Turned::Bend => 0.5,
        }
    }
}

/// `from` dragged `by` px across.
pub(crate) fn turned(from: f64, by: f64) -> f64 {
    (from + by / TRACK).clamp(0.0, 1.0)
}

/// `name`'s bar, standing `at` (0 to 1).
#[component]
pub(crate) fn Bar(name: &'static str, #[props(default)] says: String, at: f64, turns: Turned, hands: Hands) -> Element {
    // A bend is drawn from the middle.
    let (left, width) = if turns == Turned::Bend {
        (at.min(0.5), (at - 0.5).abs())
    } else {
        (0.0, at)
    };
    rsx! {
        div { class: "fts-ps-bar", "data-bar": "{name}", "data-at": "{at:.3}", "data-pointer-capture": "", role: "slider", aria_label: "{name}",
            aria_valuemin: 0, aria_valuemax: 100, aria_valuenow: "{at * 100.0:.0}",
            onpointerdown: move |event: PointerEvent| {
                let on = event.client_coordinates();
                hands.hold(event.pointer_id(), Held::Bar { turns, from: at, x: on.x }, (on.x, on.y));
            },
            ondoubleclick: move |_| hands.turn(turns, turns.rest()),
            i { style: "left:{left * 100.0}%; width:{width * 100.0}%;" }
            span { "{name}" }
            if !says.is_empty() { span { "{says}" } }
        }
    }
}
