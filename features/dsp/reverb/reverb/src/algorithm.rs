//! Which reverb engine, and the family each belongs to: what a profile
//! selects and what a face colours by. Moved from `reverb-dsp`
//! (`algorithm.rs`), as it was.

/// All available reverb algorithm types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlgorithmType {
    Room,
    Hall,
    Plate,
    Spring,
    Cloud,
    Bloom,
    Shimmer,
    Chorale,
    Magneto,
    NonLinear,
    Swell,
    Reflections,
    Velvet,
    FreeVerb,
    Convolution,
    /// A diffuse space whose delay lines random-walk — Valhalla's
    /// "Random Space" / "Smooth Random" / "Chaotic" family.
    Random,
}

impl AlgorithmType {
    /// The wet-bus trim, in dB, that puts this algorithm at the same output
    /// level as every other one.
    ///
    /// The engines were written at different times against different
    /// references and never shared a level. Measured at a matched T60 of 2 s
    /// they spanned **47 dB** — Bloom at -23 dB against Velvet at +32 — so
    /// changing algorithm was a volume change first and a character change
    /// second, and no preset library could carry a level across engines.
    ///
    /// Each constant is the negative of that algorithm's measured wet energy
    /// (in dB relative to unity) for a unit impulse at T60 = 2 s, so a
    /// calibrated engine returns unity energy there and the whole set lands
    /// together. Unity is an arbitrary but fixed anchor; matching an outside
    /// reference is then a single global offset rather than sixteen.
    ///
    /// Re-derive with `cargo run --release -p reverb-dsp --example wet_level`,
    /// which prints the measurement these come from and the constant each
    /// wants. Measured through the time conversion, so the calibration
    /// tables (`calibration`) changing moves them too.
    /// `algorithms_share_one_output_level` in `tests/stability.rs` fails if a
    /// change to an engine invalidates its constant.
    #[must_use]
    pub const fn wet_calibration_db(self) -> f64 {
        match self {
            Self::Room => -3.54,
            Self::Hall => 0.18,
            Self::Plate => 8.27,
            Self::Spring => 4.11,
            Self::Cloud => 13.55,
            Self::Bloom => 22.88,
            Self::Shimmer => -3.61,
            Self::Chorale => -3.13,
            Self::Magneto => 8.39,
            Self::NonLinear => 2.73,
            // Swell renders silence at every setting — a defect of its own,
            // which a trim cannot repair and should not paper over.
            Self::Swell => 0.0,
            Self::Reflections => 5.20,
            Self::Velvet => -24.85,
            Self::FreeVerb => 4.70,
            // Convolution's level is whatever the loaded IR carries; the
            // constant is the measurement for the built-in default.
            Self::Convolution => -4.92,
            Self::Random => -4.64,
        }
    }

    pub const ALL: &'static [Self] = &[
        Self::Room,
        Self::Hall,
        Self::Plate,
        Self::Spring,
        Self::Cloud,
        Self::Bloom,
        Self::Shimmer,
        Self::Chorale,
        Self::Magneto,
        Self::NonLinear,
        Self::Swell,
        Self::Reflections,
        Self::Velvet,
        Self::FreeVerb,
        Self::Convolution,
        Self::Random,
    ];

    /// Whether the decay bands shape this algorithm's tail: every one whose
    /// tail recirculates, where a filter in the loop makes a frequency ring
    /// longer or shorter. Convolution plays a recorded tail, Reflections and
    /// Velvet a list of echoes, Non-Linear a shaped window: nothing goes
    /// round, so there is no decay to set per frequency.
    #[must_use]
    pub const fn decay_bands(self) -> bool {
        !matches!(self, Self::Convolution | Self::Reflections | Self::Velvet | Self::NonLinear)
    }

    /// Whether its decay is a time the whole tail takes to die (RT60). The
    /// others' is a feedback (Magneto, Freeverb, Reflections), a window
    /// (Non-Linear) or how much of a tail is played.
    #[must_use]
    pub const fn decay_is_a_time(self) -> bool {
        self.decay_bands() && !matches!(self, Self::Magneto | Self::FreeVerb)
    }

    /// Which family of space this algorithm is — see [`Family`].
    #[must_use]
    pub const fn family(self) -> Family {
        match self {
            Self::Hall => Family::Hall,
            Self::Plate => Family::Plate,
            Self::Room | Self::Reflections | Self::FreeVerb => Family::Room,
            Self::Spring => Family::Spring,
            Self::Cloud | Self::Bloom | Self::Velvet => Family::Ambient,
            Self::Random => Family::Random,
            Self::Shimmer | Self::Chorale | Self::Magneto | Self::NonLinear | Self::Swell => Family::Special,
            Self::Convolution => Family::Convolution,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Room => "Room",
            Self::Hall => "Hall",
            Self::Plate => "Plate",
            Self::Spring => "Spring",
            Self::Cloud => "Cloud",
            Self::Bloom => "Bloom",
            Self::Shimmer => "Shimmer",
            Self::Chorale => "Chorale",
            Self::Magneto => "Magneto",
            Self::NonLinear => "Non-Linear",
            Self::Swell => "Swell",
            Self::Reflections => "Reflections",
            Self::Velvet => "Velvet",
            Self::FreeVerb => "FreeVerb",
            Self::Convolution => "Convolution",
            Self::Random => "Random",
        }
    }

    /// Number of sub-type variants for this algorithm.
    #[must_use]
    pub const fn variant_count(self) -> usize {
        match self {
            // Medium, Chamber, Studio / Concert, Cathedral, Arena /
            // Dattorro, Lexicon 224, Progenitor
            Self::Room | Self::Hall | Self::Plate => 3,
            Self::Spring => 2, // Classic, Vintage
            _ => 1,
        }
    }

    /// Name of a specific variant.
    #[must_use]
    pub const fn variant_name(self, variant: usize) -> &'static str {
        match self {
            Self::Room => match variant {
                1 => "Chamber",
                2 => "Studio",
                _ => "Medium",
            },
            Self::Hall => match variant {
                1 => "Cathedral",
                2 => "Arena",
                _ => "Concert",
            },
            Self::Plate => match variant {
                1 => "Lexicon",
                2 => "Progenitor",
                _ => "Dattorro",
            },
            Self::Spring => match variant {
                1 => "Vintage",
                _ => "Classic",
            },
            _ => "Default",
        }
    }

    /// `BigSky` MX named Size options for this engine (see
    /// [`crate::chain::ReverbChain::set_size_index`]). Hall/Room sizes
    /// map onto the variant system; everything else steps
    /// `params.size`.
    #[must_use]
    pub const fn size_names(self) -> &'static [&'static str] {
        match self {
            Self::Hall => &["Concert", "Arena"],
            Self::Room => &["Studio", "Club"],
            _ => &["Small", "Medium", "Large"],
        }
    }

    /// Maximum variant count across all algorithm types.
    #[must_use]
    pub fn max_variant_count() -> usize {
        Self::ALL.iter().map(|a| a.variant_count()).max().unwrap_or(1)
    }

    #[must_use]
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Room)
    }

    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&a| a == self).unwrap_or(0)
    }
}

/// The families the sixteen algorithms fall into.
///
/// A reverb's family is not a preset — it is a different machine, and
/// anything that draws one should say which before it says anything
/// else. The plugin's own faces are built on this division (a hall is
/// an arch, a plate a sheet of steel, a spring a coil); stated here so
/// a host drawing the reverb small divides it the same way the editor
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Hall,
    Plate,
    Room,
    Spring,
    /// No walls: clouds, blooms, velvet.
    Ambient,
    /// A diffuse space whose lines random-walk.
    Random,
    /// The ones that are effects rather than spaces.
    Special,
    /// A recorded space.
    Convolution,
}

impl Family {
    /// Every family, in the order a selector lists them.
    pub const ALL: [Self; 8] = [
        Self::Room,
        Self::Hall,
        Self::Plate,
        Self::Spring,
        Self::Ambient,
        Self::Random,
        Self::Special,
        Self::Convolution,
    ];

    /// The algorithms in this family, in [`AlgorithmType::ALL`] order.
    pub fn algorithms(self) -> impl Iterator<Item = AlgorithmType> {
        AlgorithmType::ALL
            .iter()
            .copied()
            .filter(move |algorithm| algorithm.family() == self)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hall => "hall",
            Self::Plate => "plate",
            Self::Room => "room",
            Self::Spring => "spring",
            Self::Ambient => "ambient",
            Self::Random => "random",
            Self::Special => "special",
            Self::Convolution => "ir",
        }
    }
}
