//! The compressor's detector and ballistics models: the `style` parameter's
//! values. Moved from `dynamics-dsp`'s `comp::styles`, which keeps the
//! coefficients each one computes.

/// Compression style selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompressionStyle {
    /// Style 0: Default/Clean - baseline behavior
    Clean = 0,
    /// Style 1: FET - Field Effect Transistor emulation
    Fet = 1,
    /// Style 2: VCA - Voltage Controlled Amplifier
    Vca = 2,
    /// Style 3: Optical - Optical compressor emulation
    Optical = 3,
    /// Style 4: Unknown/Reserved
    Reserved = 4,
}

impl CompressionStyle {
    /// Create from integer style ID (0-4)
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Fet,
            2 => Self::Vca,
            3 => Self::Optical,
            _ => Self::Clean,
        }
    }

    /// Get style ID
    #[must_use]
    pub const fn id(&self) -> i32 {
        // Written out rather than `*self as i32`: the discriminants are the
        // wire values the plugin's style parameter carries, so they are worth
        // stating where a reader can check them against the enum above.
        match self {
            Self::Clean => 0,
            Self::Fet => 1,
            Self::Vca => 2,
            Self::Optical => 3,
            Self::Reserved => 4,
        }
    }
}
