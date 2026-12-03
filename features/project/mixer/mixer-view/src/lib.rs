//! The mixer: a channel strip for every track, drawn in REAPER's shape, its
//! values read from the view model's rows (`mixer-view-model`, built from
//! the project and the timeline) and every press and drag handed, as a
//! contract action, to the one `execute` it's given.
//!
//! Moved from old Studio's `daw-ui` (`6985ad98f`, `kit/daw-ui/src`): the
//! strip's controls (`controls`) and the mixer panel (`components::mixer`).
//! What changed is only where the data comes from (the view model, not a
//! live `daw_control::Daw`) and where the edits go (`controls::Execute`,
//! not the engine's track handle). The art the controls draw is the kit's
//! (`strip-art`).
//!
//! **Not moved yet**: old `views/mixer/view`, the painted (Blitz widget)
//! mixer with its Tone racks, FX view and close-ups. It stands on
//! daw-view-kit's canvas (skin, tcp, palette, text, pointer) and the Signal
//! engine; see the port's report.

// The kit, under the paths this code was written against (`crate::art`,
// `crate::theme`, `crate::core`, `crate::prelude`).
use audio_controls::core;
use strip_art::{art, theme};

pub mod components;
pub mod controls;

mod prelude {
    pub(crate) use dioxus::prelude::*;
}

pub use components::mixer::{ChannelStripPreview, MixerPanel};
/// What the mixer costs, measured (its canvas's), for a host's report.
pub use mixer_canvas::{Meter as MixerMeter, MixerReport};

/// The compiled Tailwind chrome classes the mixer panel uses. Exported so
/// a host window can embed it with `document::Style`: a linked stylesheet
/// never loads under Blitz. (The strip states its structure inline too, so
/// it draws without it.)
pub const TAILWIND_CSS: &str = include_str!("../assets/tailwind.css");

/// What can be pointed at in the mixer, by name: `(phrase, find)`, for a
/// script (`showcase`'s vocabulary); see `timeline_view::POINTING`. The
/// strips are one painted widget: they're found by the anchors the mixer
/// publishes (`showcase_kit::point::with_anchors`).
pub const POINTING: &[(&str, &str)] = &[
    ("the mixer", "[data-mixer]"),
    ("the strip of track {track}", "[data-anchor=strip][data-name={track}]"),
    ("the fader of track {track}", "[data-anchor=strip][data-name={track}] [data-area=fader]"),
    ("the mixer mute of track {track}", "[data-anchor=strip][data-name={track}] [data-area=mute]"),
    ("the mixer solo of track {track}", "[data-anchor=strip][data-name={track}] [data-area=solo]"),
    ("the FX slot {name}", "[data-fx-slot-named={name}]"),
];
