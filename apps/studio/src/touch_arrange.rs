//! The desktop's arrangement on a phone's pages: the same view over the same
//! session. With its lanes ([`Arrange`]), and over them the two buttons a
//! thumb has for where it looks; or its track panel alone ([`Tracks`]).

use dioxus::prelude::*;
use timeline::TimelineAction;

use crate::screen::{ArrangementHere, Screen};

/// The track panel's width there, pixels: the lanes keep the rest.
const TRACKS: f32 = 150.0;

/// The arrangement by finger: opened, and each time the song starts, it
/// goes along with the playhead until a finger takes it elsewhere.
#[component]
pub fn Arrange() -> Element {
    let screen: Screen = use_context();
    let (transport, timeline) = (screen.transport, screen.timeline);
    let playing = use_memo(move || transport.read().playing);
    let follows = use_memo(move || timeline.read().view.follow);
    let follow = use_callback({
        let screen = screen.clone();
        move |()| {
            if !*follows.peek() {
                screen.run_action(TimelineAction::SetFollow { on: true }.into());
            }
        }
    });
    let mut opened = use_hook(|| CopyValue::new(false));
    use_effect(move || {
        if playing() || !opened() {
            opened.set(true);
            follow(());
        }
    });
    let look = "width:44px; height:44px; padding:0; border:1px solid #3a3d45; border-radius:22px; display:flex; \
                align-items:center; justify-content:center; background:#222327; color:#e8eaee;";
    rsx! {
        ArrangementHere { tcp: TRACKS, phone: true }
        div { style: "position:absolute; right:10px; bottom:10px; z-index:8; display:flex; flex-direction:column; gap:8px;",
            button {
                "data-touch-whole": "",
                aria_label: "The whole song across",
                style: look,
                onclick: move |_| screen.run_command(key_bindings::Command::ZoomSong),
                Sign { path: "M3 5v14M21 5v14M7 12h10M10 9l-3 3 3 3M14 9l3 3-3 3" }
            }
            if !follows() {
                button {
                    "data-touch-follow": "",
                    aria_label: "Follow the playhead",
                    style: look,
                    onclick: move |_| follow(()),
                    Sign { path: "M12 3v18M7 8l-4 4 4 4M17 8l4 4-4 4" }
                }
            }
        }
    }
}

/// The arrangement's track panel by finger, across the whole page: its rows,
/// folders and controls, with no lanes beside them. Record arm is among them
/// while `recording`, the frame's mode for it.
#[component]
pub fn Tracks(recording: ReadSignal<bool>) -> Element {
    rsx! {
        ArrangementHere { phone: true, only_tracks: true, arm: recording() }
    }
}

/// A button's picture, as lines.
#[component]
fn Sign(path: &'static str) -> Element {
    rsx! {
        svg {
            width: "22",
            height: "22",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            path { d: path }
        }
    }
}
