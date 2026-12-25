//! Which delay engine, and the family each belongs to: what a profile
//! selects and what a face colours by. Moved from `delay-dsp` (`engine.rs`),
//! as it was.

/// Available delay styles.
///
/// `TimeLine` MX machine mapping: `Tape`≈dTape, `Clean`≈Digital,
/// `Bbd`≈dBucket, `LoFi`≈Lo-Fi, `Reverse`≈Reverse, `Pitch`≈Ice,
/// `Rhythm`≈TimeLine-v1 Pattern (fixed patterns), `Drum`≈Drum,
/// `OilCan`≈Oil Can, `MultiTap`≈`MultiTap` (editable taps),
/// `Spectral`≈Spectral, `Filter`≈Filter (+folded-in Trem),
/// `Reverb`≈Reverb (bonus machine: TIME = pre-delay, REPEATS = decay).
/// `Shimmer` has no `TimeLine` counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelayStyle {
    Tape,
    Clean,
    Bbd,
    LoFi,
    Shimmer,
    Reverse,
    Pitch,
    Rhythm,
    Drum,
    OilCan,
    MultiTap,
    Spectral,
    Filter,
    Reverb,
}

impl DelayStyle {
    pub const COUNT: usize = 14;

    #[must_use]
    pub const fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Clean,
            2 => Self::Bbd,
            3 => Self::LoFi,
            4 => Self::Shimmer,
            5 => Self::Reverse,
            6 => Self::Pitch,
            7 => Self::Rhythm,
            8 => Self::Drum,
            9 => Self::OilCan,
            10 => Self::MultiTap,
            11 => Self::Spectral,
            12 => Self::Filter,
            13 => Self::Reverb,
            // 0 and anything out of range.
            _ => Self::Tape,
        }
    }

    #[must_use]
    pub const fn to_index(self) -> usize {
        match self {
            Self::Tape => 0,
            Self::Clean => 1,
            Self::Bbd => 2,
            Self::LoFi => 3,
            Self::Shimmer => 4,
            Self::Reverse => 5,
            Self::Pitch => 6,
            Self::Rhythm => 7,
            Self::Drum => 8,
            Self::OilCan => 9,
            Self::MultiTap => 10,
            Self::Spectral => 11,
            Self::Filter => 12,
            Self::Reverb => 13,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tape => "Tape",
            Self::Clean => "Digital",
            Self::Bbd => "BBD",
            Self::LoFi => "Lo-Fi",
            Self::Shimmer => "Shimmer",
            Self::Reverse => "Reverse",
            Self::Pitch => "Pitch",
            Self::Rhythm => "Rhythm",
            Self::Drum => "Drum",
            Self::OilCan => "Oil Can",
            Self::MultiTap => "MultiTap",
            Self::Spectral => "Spectral",
            Self::Filter => "Filter",
            Self::Reverb => "Reverb",
        }
    }

    /// Which family of machine this style is — see [`Family`].
    #[must_use]
    pub const fn family(self) -> Family {
        match self {
            Self::Clean => Family::Digital,
            Self::Tape => Family::Tape,
            Self::Bbd => Family::Analog,
            Self::Shimmer | Self::Pitch => Family::Pitch,
            Self::Rhythm | Self::Drum | Self::MultiTap => Family::Rhythmic,
            Self::LoFi | Self::Reverse | Self::OilCan | Self::Spectral | Self::Filter | Self::Reverb => Family::Special,
        }
    }

    /// Valid delay-time range in ms (`TimeLine` MX per-machine ranges).
    #[must_use]
    pub const fn time_range_ms(self) -> (f64, f64) {
        match self {
            Self::Bbd => (80.0, 800.0),
            Self::Drum => (200.0, 2000.0),
            Self::OilCan => (200.0, 800.0),
            Self::LoFi | Self::Reverb => (2.0, 2500.0),
            _ => (60.0, 2500.0),
        }
    }

    /// A note's time `ms` as this machine can play it: halved or doubled
    /// into its range, so a synced repeat always lands on a beat's
    /// division. A clamped one drifts against the song.
    #[must_use]
    pub fn note_in_range_ms(self, mut ms: f64) -> f64 {
        let (least, longest) = self.time_range_ms();
        if !(ms > 0.0 && ms.is_finite()) {
            return least;
        }
        while ms > longest {
            ms /= 2.0;
        }
        while ms < least {
            ms *= 2.0;
        }
        ms
    }
}

/// The six families the fourteen styles fall into.
///
/// A delay's family is not a preset — it is a different machine, and
/// anything that draws one should say which before it says anything
/// else. The plugin's own faces are built on this division (a tape has
/// reels, an analog delay is a chip and its clock, a rhythmic one is a
/// grid of taps); stated here so a host drawing the delay small divides
/// it the same way the editor does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Exact repeats — arithmetic.
    Digital,
    /// Reels and a head stack: repeats that soften and darken.
    Tape,
    /// A bucket-brigade chip: repeats that smear.
    Analog,
    /// Repeats that climb or fall an interval at a time.
    Pitch,
    /// Repeats placed on a grid rather than evenly.
    Rhythmic,
    /// A repeat that is no longer one: turned around, filtered, dissolved.
    Special,
}

impl Family {
    /// Every family, in the order a selector lists them.
    pub const ALL: [Self; 6] = [Self::Digital, Self::Tape, Self::Analog, Self::Pitch, Self::Rhythmic, Self::Special];

    /// The styles in this family, in index order.
    pub fn styles(self) -> impl Iterator<Item = DelayStyle> {
        (0..DelayStyle::COUNT)
            .map(DelayStyle::from_index)
            .filter(move |style| style.family() == self)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Digital => "digital",
            Self::Tape => "tape",
            Self::Analog => "analog",
            Self::Pitch => "pitch",
            Self::Rhythmic => "rhythmic",
            Self::Special => "special",
        }
    }
}
