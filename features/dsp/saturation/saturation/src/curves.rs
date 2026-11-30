//! The names of the curves and switches a profile is made of: which curve
//! the simple saturator clips with, which shaper sits on each half of the
//! preamp's wave, and which band the Bluebox feeds its saturation tube's
//! harmonics back into. Moved from `saturation-dsp` (`lib.rs`,
//! `preamp.rs`, `bluebox.rs`) as they were; what each one *does* to a
//! sample stays there (`saturation_dsp::preamp::Shape`).

/// Saturation transfer-curve family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaturationCurve {
    /// Smooth symmetric tanh soft clip — odd harmonics, the classic.
    #[default]
    Tanh,
    /// "Tape": tanh with a soft knee approach into the ceiling (x - x³/3
    /// region blended toward tanh) — gentler onset, stronger 3rd harmonic.
    Tape,
    /// "Tube": slightly asymmetric transfer (DC-biased tanh, bias removed
    /// post-shaping) — adds even harmonics like a single-ended triode stage.
    Tube,
    /// Hard clip at the drive ceiling — for parallel-crush duties.
    Hard,
}

/// Per-side transfer curves. All pass through the origin with unity
/// small-signal slope, so `Clean`/`Clean` at Q = 0 is transparent
/// (`saturation-dsp`'s `tests/shaper_contract.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum SideShaper {
    /// Wire — no shaping.
    #[default]
    Clean = 0,
    /// Op-amp / class-AB rail: firm tanh limiting.
    OpAmp = 1,
    /// Single-ended triode grid: soft rational compression
    /// (`x / (1 + |x|)` family) — early, gentle, strongly 2nd-order
    /// when paired asymmetrically.
    Tube = 2,
    /// Transformer core: polynomial soft knee blending into tanh
    /// (gentle onset, stronger 3rd) — the "iron" curve.
    Transformer = 3,
    /// Diode knee: faster-onset rational fold.
    Diode = 4,
    /// Hard rail clip.
    Hard = 5,
}

impl SideShaper {
    /// The shaper numbered `idx` (a choice parameter's value); anything
    /// past the last is [`SideShaper::Clean`].
    #[must_use]
    pub const fn from_index(idx: u32) -> Self {
        match idx {
            1 => Self::OpAmp,
            2 => Self::Tube,
            3 => Self::Transformer,
            4 => Self::Diode,
            5 => Self::Hard,
            _ => Self::Clean,
        }
    }
}

/// Which band the Bluebox's saturation tube feeds back (its Saturation
/// Frequency switch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SatFreq {
    Low,
    #[default]
    Flat,
    High,
}
