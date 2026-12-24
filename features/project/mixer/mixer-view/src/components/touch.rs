//! A held fader or pan heard, and written, while the song plays: every move
//! goes to the host's automation writer ([`TouchHost`]), which plays the
//! hand's value and, on a strip in touch, latch or write, writes it down.

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::hit::Drag;

/// What a hand on the strips does.
#[derive(Debug, Clone, PartialEq)]
pub enum Touching {
    /// These controls held at these values (the one held and its group).
    Held(Vec<(StripId, Drag, f64)>),
    /// Let go of all of them.
    LetGo,
}

/// Where a held control's moves go: answers whether they're being written
/// to envelopes, when letting go writes no new level of its own. Without a
/// host (a test, a web page) a control is heard once it's let go.
#[derive(Clone, Copy, PartialEq)]
pub struct TouchHost(pub Callback<Touching, bool>);

/// `what` told to the host, if there is one: whether it's being written.
pub(super) fn touch(host: Option<TouchHost>, what: Touching) -> bool {
    host.is_some_and(|host| host.0.call(what))
}
