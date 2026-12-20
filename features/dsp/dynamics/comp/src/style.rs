//! The compressor's detector and ballistics styles: the `style` parameter's
//! values. Each style is a set of data-driven parameters applied to the shared
//! components in `dynamics-dsp`.

/// Compression style selector (12 Pro-C 3 parity styles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CompressionStyle {
    /// Clean: all-round transparent compression.
    #[default]
    Clean = 0,
    /// Classic: vintage analog feedback compression with soft knee.
    Classic = 1,
    /// Opto: optical cell response with smooth, program-dependent dual-stage release.
    Opto = 2,
    /// Vocal: lead vocal leveling with smooth knee and musical release.
    Vocal = 3,
    /// Mastering: ultra-transparent RMS-weighted compression.
    Mastering = 4,
    /// Bus: mix and drum bus glue.
    Bus = 5,
    /// Punch: transient-forward punchy analog response.
    Punch = 6,
    /// Pumping: deep, obvious rhythmic pumping.
    Pumping = 7,
    /// Versatile: balanced all-round adaptive compression.
    Versatile = 8,
    /// Smash: aggressive fast-attack FET-style crush.
    Smash = 9,
    /// Upward: upward compression lifting quiet details below threshold.
    Upward = 10,
    /// TTM (To The Max): simultaneous downward + upward compression.
    Ttm = 11,
}

impl CompressionStyle {
    /// Total number of compression styles.
    pub const COUNT: usize = 12;

    /// Every compression style, in wire/parameter order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Clean,
        Self::Classic,
        Self::Opto,
        Self::Vocal,
        Self::Mastering,
        Self::Bus,
        Self::Punch,
        Self::Pumping,
        Self::Versatile,
        Self::Smash,
        Self::Upward,
        Self::Ttm,
    ];

    /// Create from integer style ID (`0..12`); unknown IDs fall back to `Clean`.
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Classic,
            2 => Self::Opto,
            3 => Self::Vocal,
            4 => Self::Mastering,
            5 => Self::Bus,
            6 => Self::Punch,
            7 => Self::Pumping,
            8 => Self::Versatile,
            9 => Self::Smash,
            10 => Self::Upward,
            11 => Self::Ttm,
            _ => Self::Clean,
        }
    }

    /// Get style ID.
    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Clean => 0,
            Self::Classic => 1,
            Self::Opto => 2,
            Self::Vocal => 3,
            Self::Mastering => 4,
            Self::Bus => 5,
            Self::Punch => 6,
            Self::Pumping => 7,
            Self::Versatile => 8,
            Self::Smash => 9,
            Self::Upward => 10,
            Self::Ttm => 11,
        }
    }

    /// Human-readable style label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Classic => "Classic",
            Self::Opto => "Opto",
            Self::Vocal => "Vocal",
            Self::Mastering => "Mastering",
            Self::Bus => "Bus",
            Self::Punch => "Punch",
            Self::Pumping => "Pumping",
            Self::Versatile => "Versatile",
            Self::Smash => "Smash",
            Self::Upward => "Upward",
            Self::Ttm => "TTM",
        }
    }
}
