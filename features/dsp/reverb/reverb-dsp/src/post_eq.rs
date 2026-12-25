//! The EQ after the tail: six bands on the reverb alone, each on both
//! sides, one of them, the middle or the sides, and the gain that takes
//! back what they add or cut, so shaping the reverb never moves its level
//! in the mix.

use dsp_core::audio::biquad::{Biquad, FilterType};
use dsp_core::{Glide, num};

/// Number of Post EQ bands (`fx.reverb.post-eq`).
pub const POST_EQ_BANDS: usize = reverb::POST_EQ_BANDS;

/// The most biquads a cut takes (96 dB an octave).
const MAX_SECTIONS: usize = 8;

/// The level the compensation takes a cut's far side to sit at, dB.
const CUT_FLOOR_DB: f64 = -24.0;

/// What part of the stereo reverb a band is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Placement {
    #[default]
    Stereo,
    Left,
    Right,
    Mid,
    Side,
}

impl Placement {
    /// By its place in the contract's list ([`reverb::POST_PLACE_LABELS`]).
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::Mid,
            4 => Self::Side,
            _ => Self::Stereo,
        }
    }
}

/// One Post EQ band — the 6-band EQ on the final reverb sound
/// (`fx.reverb.post-eq`, docs/spec/fx/embedded-eq.md).
///
/// Wet path only; the wet gain auto-compensates for the curve so shaping
/// the reverb never rides the mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostEqBand {
    /// 0 = Bell, 1 = Low Shelf, 2 = High Shelf, 3 = Low Cut, 4 = High Cut.
    pub shape: u32,
    pub freq_hz: f64,
    /// Ignored by the cut shapes.
    pub gain_db: f64,
    pub q: f64,
    /// Off: as if it weren't there.
    pub on: bool,
    /// How steep a cut is, dB an octave: 6 to 96, in sixes. The other
    /// shapes ignore it.
    pub slope_db: u32,
    pub placement: Placement,
}

impl Default for PostEqBand {
    fn default() -> Self {
        Self {
            shape: 0,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 0.707,
            on: true,
            slope_db: 12,
            placement: Placement::Stereo,
        }
    }
}

impl PostEqBand {
    /// Whether this band shapes anything. Cuts count when their corner is
    /// inside the audible band; gain shapes when their gain is non-zero.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.on
            && match self.shape {
                3 => self.freq_hz > 21.0,
                4 => self.freq_hz < 19_500.0,
                _ => self.gain_db.abs() > 0.01,
            }
    }

    /// The order of a cut's filter: one for each 6 dB an octave.
    fn order(&self) -> u32 {
        (self.slope_db / 6).clamp(1, 16)
    }

    /// This band's magnitude at `freq`, in dB — analog-prototype grade, for
    /// the display curve and the wet-gain compensation.
    #[must_use]
    pub fn magnitude_db(&self, freq: f64) -> f64 {
        let f0 = self.freq_hz.max(10.0);
        let q = self.q.clamp(0.1, 18.0);
        let w = freq / f0;
        match self.shape {
            1 => {
                let t = 1.0 / (w * q * 1.414).mul_add(w * q * 1.414, 1.0);
                self.gain_db * t
            }
            2 => {
                let t = (1.0 - 1.0 / (w * (q * 1.414)).mul_add(w * (q * 1.414), 1.0)).clamp(0.0, 1.0);
                self.gain_db * t
            }
            // The slope past the corner, clamped for the compensation math.
            3 => (f64::from(self.order()) * 20.0 * w.max(1e-6).log10()).clamp(CUT_FLOOR_DB, 0.0),
            4 => (f64::from(self.order()) * -20.0 * w.max(1e-6).log10()).clamp(CUT_FLOOR_DB, 0.0),
            _ => {
                let bw = w - 1.0 / w.max(1e-9);
                self.gain_db / (bw * q).mul_add(bw * q, 1.0)
            }
        }
    }

    /// What it does to the power of the whole reverb at `freq`, dB: a band
    /// on one of its two halves leaves the other as it was.
    fn power_db(&self, freq: f64) -> f64 {
        let db = self.magnitude_db(freq);
        if self.placement == Placement::Stereo {
            db
        } else {
            10.0 * 10.0_f64.powf(db / 10.0).mul_add(0.5, 0.5).log10()
        }
    }

    /// Set its filters; how many there are.
    fn design(&self, sections: &mut [Biquad; MAX_SECTIONS], sample_rate: f64) -> usize {
        let hz = self.freq_hz.clamp(20.0, sample_rate * 0.45);
        let q = self.q.clamp(0.1, 18.0);
        let gain_db = self.gain_db.clamp(-24.0, 24.0);
        let shape = match self.shape {
            1 => FilterType::LowShelf { gain_db },
            2 => FilterType::HighShelf { gain_db },
            3 | 4 => return self.design_cut(sections, hz, q, sample_rate),
            _ => FilterType::Peak { gain_db },
        };
        if let [first, ..] = sections {
            first.set(shape, hz, q, sample_rate);
        }
        1
    }

    /// A Butterworth cut of its slope, its sharpest section as resonant as
    /// `q` asks (0.707 leaves it flat).
    fn design_cut(&self, sections: &mut [Biquad; MAX_SECTIONS], hz: f64, q: f64, sample_rate: f64) -> usize {
        let high_cut = self.shape == 4;
        let order = self.order();
        let shape = || if high_cut { FilterType::Lowpass } else { FilterType::Highpass };
        if order == 2 {
            if let [first, ..] = sections {
                first.set(shape(), hz, q, sample_rate);
            }
            return 1;
        }
        let pairs = order / 2;
        let mut used = 0_usize;
        for (k, section) in (0..pairs).zip(sections.iter_mut()) {
            // The pole pairs from the sharpest down.
            let angle = core::f64::consts::PI * f64::from(k.saturating_mul(2).saturating_add(1)) / f64::from(order.saturating_mul(2));
            let flat = 1.0 / (2.0 * angle.sin());
            let sharpest = if k == 0 { q / core::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
            section.set(shape(), hz, (flat * sharpest).clamp(0.1, 40.0), sample_rate);
            used = used.saturating_add(1);
        }
        if order % 2 == 1
            && let Some(section) = sections.get_mut(used)
        {
            // The pole left over: one of 6 dB an octave, by the bilinear
            // transform as the pairs are.
            let k = (core::f64::consts::PI * hz / sample_rate).tan();
            let a0 = 1.0 / (1.0 + k);
            section.b0 = if high_cut { k * a0 } else { a0 };
            section.b1 = if high_cut { k * a0 } else { -a0 };
            section.b2 = 0.0;
            section.a1 = (k - 1.0) * a0;
            section.a2 = 0.0;
            used = used.saturating_add(1);
        }
        used
    }
}

/// One band as it runs.
struct Running {
    sections: [Biquad; MAX_SECTIONS],
    /// How many of them; none when the band is off.
    used: usize,
    placement: Placement,
}

impl Running {
    #[inline]
    fn filter(&mut self, x: f64, channel: usize) -> f64 {
        self.sections
            .iter_mut()
            .take(self.used)
            .fold(x, |x, section| section.tick(x, channel))
    }
}

/// The six bands, and the gain that takes back what they do to the level.
pub struct PostEq {
    applied: [PostEqBand; POST_EQ_BANDS],
    bands: [Running; POST_EQ_BANDS],
    any: bool,
    /// Linear wet gain undoing the curve's pink-weighted mean gain
    /// (`fx.gain-comp.eq` on the wet path).
    compensation: f64,
    /// That gain on its way there, while a band is turned.
    level: Glide,
    rate: f64,
}

impl Default for PostEq {
    fn default() -> Self {
        Self::new()
    }
}

impl PostEq {
    #[must_use]
    pub fn new() -> Self {
        Self {
            applied: [PostEqBand::default(); POST_EQ_BANDS],
            bands: core::array::from_fn(|_| Running {
                sections: core::array::from_fn(|_| Biquad::new()),
                used: 0,
                placement: Placement::Stereo,
            }),
            any: false,
            compensation: 1.0,
            level: Glide::new(0.0),
            rate: 0.0,
        }
    }

    /// Take `bands`, if they have changed: calling it with the same costs a
    /// comparison. No allocation.
    pub fn set(&mut self, bands: &[PostEqBand; POST_EQ_BANDS], sample_rate: f64) {
        if *bands != self.applied {
            self.design(bands, sample_rate);
        }
    }

    /// Take `bands` and design them, changed or not (another sample rate).
    pub fn design(&mut self, bands: &[PostEqBand; POST_EQ_BANDS], sample_rate: f64) {
        let had = core::mem::replace(&mut self.applied, *bands);
        let same_rate = self.rate == sample_rate;
        if !same_rate {
            self.rate = sample_rate;
            self.level = Glide::new(sample_rate);
        }
        self.any = false;
        for ((band, had), running) in bands.iter().zip(&had).zip(&mut self.bands) {
            let used = core::mem::take(&mut running.used);
            if !band.is_active() {
                continue;
            }
            self.any = true;
            running.used = band.design(&mut running.sections, sample_rate);
            // One that is only turned goes on from where it is: emptied, it
            // would click at every move of a knob, its neighbours' too.
            let turned = same_rate && used == running.used && (had.shape, had.placement) == (band.shape, band.placement);
            running.placement = band.placement;
            if !turned {
                for section in &mut running.sections {
                    section.reset();
                }
            }
        }
        // Undo the curve's pink-weighted mean gain (equal power per octave →
        // log-spaced points weight equally), so shaping the reverb keeps its
        // loudness (`fx.gain-comp.eq`).
        self.compensation = if self.any {
            const POINTS: usize = 24;
            let mean_db: f64 = (0..POINTS)
                .map(|k| {
                    let f = 20.0 * 10.0f64.powf(3.0 * num::count_to_f64(k) / num::count_to_f64(POINTS - 1));
                    bands.iter().filter(|b| b.is_active()).map(|b| b.power_db(f)).sum::<f64>()
                })
                .sum::<f64>()
                / num::count_to_f64(POINTS);
            10.0f64.powf(-mean_db / 20.0).clamp(0.1, 10.0)
        } else {
            1.0
        };
    }

    /// The gain on the reverb that takes back what the bands do.
    #[must_use]
    pub const fn compensation(&self) -> f64 {
        self.compensation
    }

    pub fn reset(&mut self) {
        for section in self.bands.iter_mut().flat_map(|band| &mut band.sections) {
            section.reset();
        }
        self.level = Glide::new(self.rate);
    }

    /// One sample of the reverb.
    #[inline]
    pub fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        let (left, right) = if self.any { self.shape(left, right) } else { (left, right) };
        let level = self.level.next(self.compensation);
        (left * level, right * level)
    }

    fn shape(&mut self, mut left: f64, mut right: f64) -> (f64, f64) {
        for band in self.bands.iter_mut().filter(|band| band.used > 0) {
            match band.placement {
                Placement::Stereo => {
                    left = band.filter(left, 0);
                    right = band.filter(right, 1);
                }
                Placement::Left => left = band.filter(left, 0),
                Placement::Right => right = band.filter(right, 1),
                Placement::Mid | Placement::Side => {
                    let (mut mid, mut side) = (0.5 * (left + right), 0.5 * (left - right));
                    if band.placement == Placement::Mid {
                        mid = band.filter(mid, 0);
                    } else {
                        side = band.filter(side, 0);
                    }
                    left = mid + side;
                    right = mid - side;
                }
            }
        }
        (left, right)
    }
}
