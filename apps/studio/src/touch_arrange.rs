//! The desktop's arrangement on a phone's pages: the same view over the same
//! session. Its lanes ([`Arrange`]) in the narrow style (`timeline_view::PhoneLook`):
//! no track panel, each track's name on its lane, and nothing over the lanes
//! but what they hold. Or its track panel alone ([`Tracks`]).

use dioxus::prelude::*;
use timeline::TimelineAction;

use crate::screen::{ArrangementHere, Screen};

/// The arrangement by finger: opened, and each time the song starts, it
/// goes along with the playhead until a finger takes it elsewhere.
#[component]
pub fn Arrange() -> Element {
    let screen: Screen = use_context();
    let (transport, timeline) = (screen.transport, screen.timeline);
    let playing = use_memo(move || transport.read().playing);
    let mut opened = use_hook(|| CopyValue::new(false));
    use_effect(move || {
        if (playing() || !opened()) && !timeline.peek().view.follow {
            screen.run_action(TimelineAction::SetFollow { on: true }.into());
        }
        opened.set(true);
    });
    rsx! {
        timeline_view::PhoneLook { ArrangementHere { tcp: 0.0, phone: true } }
    }
}

/// The arrangement's track panel by finger, across the whole page: its rows,
/// folders and controls, with no lanes beside them. Record arm is among them
/// while `recording`, the frame's mode for it.
#[component]
pub fn Tracks() -> Element {
    let recording = use_context::<session_touch::Frame>().mode() == session_touch::Mode::Record;
    rsx! {
        ArrangementHere { phone: true, only_tracks: true, arm: recording }
    }
}
