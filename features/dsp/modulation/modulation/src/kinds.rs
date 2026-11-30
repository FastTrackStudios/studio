//! The enums that name the modulators' modes, moved from `modulation-dsp`
//! (`chorus::engine`, `trem::tremolo`, `wah::chain`, `wah::filter`). What
//! each one does to the sound (a mode's delay range, a filter's mix) stays
//! with the DSP, as extension traits there.

/// Chorus effect type — controls delay time ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectType {
    Chorus,
    Flanger,
    Vibrato,
}

/// Chorus engine type.
///
/// **Order is persisted**: presets store the index, so new engines are only
/// ever appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineType {
    Cubic,
    Bbd,
    Tape,
    Orbit,
    /// Juno-style chorus with triangle LFO + allpass interpolation.
    /// Based on TAL-NoiseMaker / `YKChorus` (`SpotlightKid`) algorithm.
    Juno,
    /// Boss CE-2: one MN3007 bucket brigade, rounded-triangle LFO, the warm
    /// filtered wet at a fixed 50/50.
    Ce2,
    /// Roland Dimension D (SDD-320): two BBDs on one slow triangle in
    /// antiphase, cross-mixed — width without an audible sweep.
    Dimension,
    /// Electro-Harmonix Small Clone: one deep, dark BBD voice — the swirl.
    Clone,
    /// Three-voice rack chorus (Dyno-My-Piano / TC 1210 style): three clean
    /// lines 120° apart, left / centre / right.
    TriChorus,
    /// TC Electronic SCF in pitch-modulation mode: depth is pitch, not
    /// delay, so it stays put as the speed changes; bright and wide.
    Scf,
    /// Walrus Julia: an analogue chorus whose LFO morphs sine → triangle →
    /// random, with the dry ↔ chorus ↔ vibrato blend on the mix.
    Julia,
}

impl EngineType {
    /// Every engine, in persisted index order.
    pub const ALL: [Self; 11] = [
        Self::Cubic,
        Self::Bbd,
        Self::Tape,
        Self::Orbit,
        Self::Juno,
        Self::Ce2,
        Self::Dimension,
        Self::Clone,
        Self::TriChorus,
        Self::Scf,
        Self::Julia,
    ];

    /// Index as persisted (the `engine` parameter).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// From the persisted index; out of range is the default (Cubic).
    #[must_use]
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Cubic)
    }

    /// Short display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cubic => "Cubic",
            Self::Bbd => "BBD",
            Self::Tape => "Tape",
            Self::Orbit => "Orbit",
            Self::Juno => "Juno",
            Self::Ce2 => "CE-2",
            Self::Dimension => "Dimension",
            Self::Clone => "Clone",
            Self::TriChorus => "Tri-Chorus",
            Self::Scf => "SCF",
            Self::Julia => "Julia",
        }
    }
}

/// Tremolo mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TremMode {
    /// Standard tremolo — same modulation on both channels.
    Mono,
    /// Stereo tremolo — L/R modulated with phase offset.
    Stereo,
    /// Harmonic tremolo — low and high bands modulated out of phase.
    Harmonic,
}

/// Saturation character applied to the tremolo output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalogStyle {
    /// No saturation — clean digital.
    #[default]
    Clean,
    /// Gentle low-frequency warmth.
    Fat,
    /// Compressed, smooth saturation.
    Squash,
    /// Broadband soft saturation.
    Dirt,
    /// Exaggerated high-end clipping with clean lows.
    Crunch,
    /// Asymmetric hard clipping.
    Shred,
    /// Extreme pumping compression with makeup gain.
    Pump,
}

/// Source driving the wah filter cutoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WahSource {
    /// Envelope follower (auto-wah) — input dynamics drive the filter.
    Envelope,
    /// Pattern/LFO from the modulation engine.
    Pattern,
    /// Both envelope and pattern mixed together.
    Both,
}

/// Wah filter mode — controls the LP/BP/HP mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WahMode {
    /// Classic wah — bandpass-dominant with some lowpass bleed.
    Classic,
    /// Mutron — bandpass-only, sharp vocal resonance.
    Mutron,
    /// Low-pass wah — darker sweep.
    Lowpass,
    /// Phase-like — mixed HP/BP for phaser-ish response.
    Phaser,
}
