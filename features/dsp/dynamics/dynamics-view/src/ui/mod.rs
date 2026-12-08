//! Compressor GUI — Dioxus components for the FTS Comp plugin.
//!
//! Hosts the comp-specific Dioxus root component, the `nice_plug` parameter
//! tree, and the bridging glue from `nice_plug` parameters to
//! [`fts_audio_ui`] widgets. General-purpose widgets (knobs, meters, drag
//! provider) come from [`fts_audio_ui`]; layout primitives from [`architect_ui`].
//!
//! - [`control_view`]: the plugin editor shell — header, profile picker, and
//!   the face the selected profile swaps in
//! - [`faces`]: one front panel per profile — the FTS control surface, and the
//!   LA-2A / 1176 / SSL bus faceplates
//! - [`hardware`]: the parts a faceplate is made of (VU movement, pointer
//!   knobs, panel switches, chrome) plus their portable geometry
//! - [`profile_handle`]: a profile control → [`fts_audio_ui::ParamHandle`],
//!   including the macro fanout that lets one knob write several engine params
//! - [`sections`]: the labelled-section / knob / selector layout primitives
//! - [`profile_view`]: hardware-profile data model (1176, LA-2A, SSL bus)
//! - [`params`]: `nice_plug` parameter tree + shared UI state
//! - [`param_adapter`]: `nice_plug` `ParamPtr` → [`fts_audio_ui::ParamHandle`]

// ── Portable core (no plugin framework; compiles for wasm) ──
pub mod comp_graph_svg;

#[cfg(feature = "comp-native")]
pub mod preset_view;
pub mod profile_view;
/// The live picture of what the compressor is doing, as props — no parameter
/// tree, no context. One widget, two painters: WGSL where the renderer hands
/// over a device, vectors where it does not.
#[cfg(feature = "comp-viz")]
pub mod viz;

/// The hardware-faceplate kit — VU movements, pointer knobs, panel switches,
/// panel chrome — lives in `fts-audio-ui` now that the EQ wears faceplates
/// too. Re-exported so `crate::ui::hardware::…` still names it here.
pub(crate) use fts_audio_ui::hardware;

pub use profile_view::{
    ProfileControlGroup, ProfileControlKind, ProfileControlView, ProfileParamWrite, ProfileSkin, ProfileSkinGroup, ProfileView,
    profile_skin,
};

// ── The Blitz/vello plugin editor ──
#[cfg(feature = "comp-native")]
pub mod comp_graph;
#[cfg(feature = "comp-native")]
pub mod control_view;
#[cfg(feature = "comp-native")]
pub mod faces;
#[cfg(feature = "comp-native")]
pub mod focus;
#[cfg(feature = "comp-native")]
pub mod sc_eq_view;
#[cfg(feature = "comp-native")]
pub mod stack_strip;
#[cfg(feature = "comp-native")]
pub(crate) use plugin_core::editor::param_adapter;
#[cfg(feature = "comp-native")]
pub mod param_map;
#[cfg(feature = "comp-native")]
pub mod params;
#[cfg(feature = "comp-native")]
pub mod profile_handle;
#[cfg(feature = "comp-native")]
pub mod sections;

#[cfg(feature = "comp-native")]
pub mod limiter;
