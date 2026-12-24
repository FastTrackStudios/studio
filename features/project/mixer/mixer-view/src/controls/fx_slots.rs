//! The embedded-GUI seam: an insert's own controls, shown in the strip under
//! its row (`components::rack`).
//!
//! REAPER's MCP grows an FX list above the strip, and since REAPER 6 a
//! plugin can *embed* a small GUI right in its slot. Ours works the same
//! way with one structural difference: the FTS plugins' GUIs are Dioxus
//! components already, so "embedding" is composition, not window
//! re-parenting.
//!
//! # The seam
//!
//! `daw-ui` must not depend on the plugin crates (their DSP, their
//! GUIs) — the mixer would drag the whole FX suite into every panel
//! build. So embedding is a **registry in context**:
//! [`EmbeddedFxGuis`] maps a plugin-name fragment to a plain
//! `fn(EmbeddedFx) -> Element`, the app that owns the plugin GUI crates
//! registers its providers at startup, and a slot whose plugin matches a
//! provider can expand and render it. No provider: nothing is drawn there.
//!
//! Parameter traffic is the provider's business: a real plugin GUI talks
//! to its FX over whatever wire it already has (the fx params RPC, the
//! plugin's own vox link). This module only gives it the cell.

use mixer_view_model::FxRow as Fx;

use crate::prelude::*;

/// What an embedded GUI is given: the FX it renders and the cell it must
/// fill. Everything else it finds itself.
#[derive(Clone, PartialEq)]
pub struct EmbeddedFx {
    pub fx: Fx,
    pub width: f32,
    pub height: f32,
}

/// A provider: draws one plugin's embedded GUI.
pub type EmbeddedFxRenderer = fn(EmbeddedFx) -> Element;

/// The registry of embedded FX GUIs, carried in context.
///
/// Keys are matched as case-blind substrings of the FX's `plugin_name`,
/// so `"FTS EQ"` catches `"VST3: FTS EQ (FastTrackStudio)"` however the
/// host decorates it. First match wins; register the specific before the
/// general.
#[derive(Clone, Copy, Default)]
pub struct EmbeddedFxGuis {
    providers: Signal<Vec<(String, EmbeddedFxRenderer)>>,
}

impl EmbeddedFxGuis {
    /// Register a provider. Called by the app that owns the GUI crate.
    pub fn register(&mut self, plugin: impl Into<String>, renderer: EmbeddedFxRenderer) {
        self.providers.write().push((plugin.into(), renderer));
    }

    /// The provider for a plugin, if one is registered.
    pub fn provider_for(&self, plugin_name: &str) -> Option<EmbeddedFxRenderer> {
        let name = plugin_name.to_ascii_lowercase();
        self.providers
            .read()
            .iter()
            .find(|(key, _)| name.contains(&key.to_ascii_lowercase()))
            .map(|(_, r)| *r)
    }
}

/// The registry from context, created empty on first use so a test or a
/// window without providers still renders plain slots.
pub fn use_embedded_fx_guis() -> EmbeddedFxGuis {
    use_hook(|| match try_consume_context::<EmbeddedFxGuis>() {
        Some(registry) => registry,
        None => provide_context(EmbeddedFxGuis::default()),
    })
}
