//! Stand-in for the sampler's `engine_spec`: only [`VoiceConfig`], which the
//! voice engine takes (the rest of engine_spec is the hosting).

use facet::Facet;

/// Voice-manager configuration. Empty/default fields use the engine runtime's
/// default limits and release-first/quietest stealing behavior.
#[derive(Debug, Clone, Default, Facet)]
pub struct VoiceConfig {
    /// Maximum simultaneous voices. 0 = engine default.
    #[facet(default)]
    pub polyphony: u32,
    /// `"oldest"`, `"quietest"`, `"same-note-first"`, `"none"`. Empty string =
    /// engine default.
    #[facet(default)]
    pub voice_steal: String,
}
