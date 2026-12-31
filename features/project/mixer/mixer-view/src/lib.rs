//! The mixer: a channel strip for every track, drawn 100% by the look's
//! pack (`mcp.strip`, `mcp.step`: Frame pages), its values read from the
//! view model's rows (`mixer-view-model`, built from the project and the
//! timeline) and every press handed, as a contract action, to the one
//! `execute` it's given.
//!
//! This crate is the host: it hands each strip's page its fields
//! ([`USES`]), asks the page where its hit areas are, and turns a press on
//! one into what `mixer_view_model::hit` says it asks for; the inserts over
//! the strips likewise (`rack.row`…, `mixer_view_model::rack`). It names no
//! colour, size or font of either: a theme swap changes the whole strip.
//! (Old Studio drew the strip from a pack the same way: `skin::fields`,
//! `6985ad98f` `kit/daw-view-kit/src/skin/mod.rs`. The REAPER-shaped Rust
//! controls once ported from `daw-ui` are gone, by #852.)

// The kit, under the paths this code was written against (`crate::art`,
// `crate::theme`, `crate::core`, `crate::prelude`).
use audio_controls::core;

pub mod components;
pub mod controls;
pub mod remote;
pub mod views;

mod prelude {
    pub(crate) use dioxus::prelude::*;
}

pub use components::fingers::Fingers;
pub use components::learn::LearnHost;
pub use components::loudness::MasterLoudness;
pub use components::mixer::{ChannelStripPreview, MixerPanel};
pub use components::overview::{ClearSolo, MasterSwitch, use_bank, use_master_switch};
pub use components::rack::{EffectsOpen, FadersShown, InsertsHost, InsertsShown};
pub use components::touch::{Hands, PeerHand, RidesHost, TouchHost, Touching};
pub use remote::MixerRemote;

/// What the mixer draws with: the pages it asks a pack for and the fields
/// it hands them, held to the theme's spec by its test.
pub const USES: ::theme::view::Uses = ::theme::view::Uses {
    view: "mixer",
    tokens: &["mixer.strip", "tcp.selected", "rail.ground", "text"],
    parts: &[
        "mcp.strip",
        "mcp.step",
        "rack.column",
        "rack.add",
        "rack.row",
        "rack.originals",
        "rack.landing",
        "presence.tag",
    ],
    fields: FIELDS,
};

/// Every field the mixer hands its pages: a strip's ([`components::strip`]
/// lists it against the spec) and a folder step's.
const FIELDS: &[&str] = &[
    "track.name",
    "track.label",
    "track.label_size",
    "track.number",
    "track.color",
    "track.has_color",
    "track.selected",
    "track.folder",
    "track.collapsed",
    "track.depth",
    "track.input",
    "track.ground",
    "track.has_edge",
    "track.edge",
    "track.tint",
    "track.band",
    "track.parent_send",
    "ui.rack",
    "mixer.h",
    "ui.mixing",
    "ui.fingers",
    "ui.compact",
    "row.icon_kind",
    "ui.recording",
    "track.mute",
    "track.solo",
    "track.armed",
    "track.monitor",
    "track.phase",
    "track.fader",
    "track.volume",
    "track.pan",
    "track.fx",
    "track.sends",
    "track.receives",
    "track.volume_label",
    "track.volume_label_w",
    "meter.left",
    "meter.right",
    "meter.hold_left",
    "meter.hold_right",
    "meter.peak",
    "track.held_by",
    "track.held_color",
    "track.pan_holder",
    "track.pan_color",
    "track.trim_holder",
    "track.width_holder",
    "track.trim_color",
    "track.width_color",
    "track.send_holder",
    "track.send_color",
    "meter.correlation",
    "meter.clip",
    "ui.hover",
    "ui.pressed",
    "meter.rms_left",
    "meter.rms_right",
    "track.width",
    "track.pan_mode",
    "track.pan_left",
    "track.pan_right",
    "track.solo_safe",
    "track.recall_safe",
    "track.volume_locked",
    "track.vca_control",
    "track.vca_muted",
    "track.icon",
    "track.trim",
    "track.trim_label",
    "track.output",
    "track.send_name",
    "track.send_level",
    "track.send_quiet",
    "track.automation",
    "track.notes",
    "track.has_notes",
    "folder.tint",
    "folder.level",
    "track.group",
    "track.vca",
    "unit.name",
    "unit.label_size",
    "unit.bypassed",
    "unit.unloaded",
    "unit.missing",
    "unit.held",
    "unit.curve",
    "rack.side",
    "rack.kept",
];

/// The compiled Tailwind chrome classes the mixer panel uses. Exported so
/// a host window can embed it with `document::Style`: a linked stylesheet
/// never loads under Blitz. (The strip states its structure inline too, so
/// it draws without it.)
pub const TAILWIND_CSS: &str = include_str!("../assets/tailwind.css");

/// What can be pointed at in the mixer, by name: `(phrase, find)`, for a
/// script (`showcase`'s vocabulary); see `timeline_view::POINTING`. The
/// strips are one painted widget: they're found by the anchors the mixer
/// publishes (`headless_window::with_anchors`).
pub const POINTING: &[(&str, &str)] = &[
    ("the mixer", "[data-mixer]"),
    ("the strip of track {track}", "[data-anchor=strip][data-name={track}]"),
    (
        "the fader of track {track}",
        "[data-anchor=strip][data-name={track}] [data-area=fader]",
    ),
    (
        "the mixer mute of track {track}",
        "[data-anchor=strip][data-name={track}] [data-area=mute]",
    ),
    (
        "the mixer solo of track {track}",
        "[data-anchor=strip][data-name={track}] [data-area=solo]",
    ),
    ("the FX slot {name}", "[data-fx-slot-named={name}]"),
    ("the list button of the FX slot {name}", "[data-fx-slot-list={name}]"),
    ("the list's {item}", "[data-menu-item={item}]"),
];

#[cfg(test)]
mod tests;
