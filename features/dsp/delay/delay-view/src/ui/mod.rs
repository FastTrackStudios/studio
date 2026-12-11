//! FTS Delay's editor.
//!
//! Six families on a rail — Digital, Tape, Analog, Pitch, Rhythmic, Special —
//! each with its own panel and its own live picture of what the repeats are
//! doing. What a family *is* lives in `delay-profiles`; what it looks like
//! lives here.

pub mod faces;

/// The live picture of what the effect is doing — one widget, two painters:
/// WGSL where the renderer hands over a device, vectors where it does not.
/// Behind a feature because it wants a Blitz host for the custom-widget
/// mechanism, which a plain wasm remote has not got.
#[cfg(feature = "delay-viz")]
pub mod viz;

#[cfg(feature = "delay-native")]
pub mod control_view;
#[cfg(feature = "delay-native")]
pub(crate) use plugin_core::editor::param_adapter;
#[cfg(feature = "delay-native")]
pub mod params;
