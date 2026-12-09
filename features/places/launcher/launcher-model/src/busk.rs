//! Busking the lights with no show programmed (Realtime, or a set whose
//! songs have no light show): the auto mode picks the looks, at an energy
//! the lever sets, to a tempo tapped in; the person on the phone steps the
//! sections, talks over a held wash, or holds the stage (walk-in, blue or
//! black out).
//!
//! What's here is the controls' state and what each press does to it, the
//! same on a phone and a desktop; the engine reads a [`Busk`] each lighting
//! frame (`features/lighting/WIRING.md`, "Busking").

/// How hard the auto mode drives the lights, the lever's four stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Energy {
    Chill,
    #[default]
    Standard,
    Energetic,
    Crazy,
}

impl Energy {
    /// Every stop, lowest first: the lever's order.
    pub const ALL: [Energy; 4] = [Energy::Chill, Energy::Standard, Energy::Energetic, Energy::Crazy];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Energy::Chill => "Chill",
            Energy::Standard => "Standard",
            Energy::Energetic => "Energetic",
            Energy::Crazy => "Crazy",
        }
    }
}

/// The stage held in a state of its own, over the auto mode: the walk-in
/// look (the room as the audience comes in), a dim blue (seen to move about
/// in, between songs), or all of it off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hold {
    WalkIn,
    BlueOut,
    BlackOut,
}

impl Hold {
    /// Every hold, as the chips show them.
    pub const ALL: [Hold; 3] = [Hold::WalkIn, Hold::BlueOut, Hold::BlackOut];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Hold::WalkIn => "Walk-in",
            Hold::BlueOut => "Blue out",
            Hold::BlackOut => "Black out",
        }
    }
}

/// The slowest and fastest tempo a tap or a ×2 / ÷2 gives, beats a minute.
pub const SLOWEST_BPM: f64 = 40.0;
pub const FASTEST_BPM: f64 = 240.0;

/// Taps further apart than this start a new count, milliseconds.
const TAP_GAP_MS: f64 = 2_000.0;

/// The taps a tempo is averaged over, at most.
const TAPS_KEPT: usize = 5;

/// The busk's controls as they stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Busk {
    /// The auto mode picks the looks; off, they hold.
    pub auto: bool,
    /// A held, warm wash to talk in front of, over whatever else plays.
    pub talking: bool,
    /// The stage held (walk-in, blue or black out), over everything.
    pub hold: Option<Hold>,
    pub energy: Energy,
    pub bpm: f64,
    /// The section the auto mode is on, stepped by hand.
    pub section: i64,
    /// The latest taps' times, milliseconds, oldest first.
    taps: Vec<f64>,
}

impl Default for Busk {
    fn default() -> Self {
        Busk { auto: true, talking: false, hold: None, energy: Energy::Standard, bpm: 120.0, section: 0, taps: Vec::new() }
    }
}

/// A press on the busk's controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BuskPress {
    Auto,
    Talking,
    /// Walk-in, blue or black out; pressed again, the stage comes back.
    Hold(Hold),
    Energy(Energy),
    /// A tap, at this many milliseconds on the app's clock.
    Tap(f64),
    Double,
    Half,
    /// The section after (1) or before (-1).
    Section(i64),
}

impl Busk {
    /// What `press` does to the controls.
    pub fn press(&mut self, press: BuskPress) {
        match press {
            BuskPress::Auto => self.auto = !self.auto,
            BuskPress::Talking => self.talking = !self.talking,
            BuskPress::Hold(hold) => self.hold = if self.hold == Some(hold) { None } else { Some(hold) },
            BuskPress::Energy(energy) => self.energy = energy,
            BuskPress::Tap(at) => self.tap(at),
            BuskPress::Double => self.bpm = (self.bpm * 2.0).min(FASTEST_BPM),
            BuskPress::Half => self.bpm = (self.bpm / 2.0).max(SLOWEST_BPM),
            BuskPress::Section(by) => self.section += by,
        }
    }

    /// A tap at `at`: the tempo the taps since the last pause make, from
    /// the second on.
    fn tap(&mut self, at: f64) {
        if self.taps.last().is_some_and(|last| at - last > TAP_GAP_MS || at <= *last) {
            self.taps.clear();
        }
        self.taps.push(at);
        if self.taps.len() > TAPS_KEPT {
            self.taps.remove(0);
        }
        if let (Some(first), Some(last)) = (self.taps.first(), self.taps.last())
            && self.taps.len() >= 2
        {
            let beat = (last - first) / (self.taps.len() - 1) as f64;
            self.bpm = (60_000.0 / beat).clamp(SLOWEST_BPM, FASTEST_BPM);
        }
    }
}
