//! Spectral dynamics engine — per-bin resonance suppression /
//! isolation (ANINA / soothe class, and the per-band "Pro-Q Spectral"
//! behavior when driven with a band mask).
//!
//! STFT (Hann analysis + synthesis, 4× overlap) → per-bin level in dB
//! → compare against a **spectrally smoothed reference** of the same
//! spectrum (relative mode: a bin only triggers when it sticks out of
//! its own spectral neighborhood — that's what makes it a resonance
//! suppressor rather than an EQ) or an absolute threshold → per-bin
//! gain reduction with attack/release smoothing in time → gains applied
//! to both channels' spectra → overlap-add resynthesis.
//!
//! Clean-room design from published behavior only (see
//! `spec/eq-suite-plan.md`): Density sharpens per-bin selectivity,
//! Tilt applies +3 dB/oct to the trigger spectrum (pink-noise
//! normalization, Pro-Q 4's published default), Freeze locks the gain
//! curve, Gate skips near-silent bins, Delta morphs the output from
//! suppression to isolation (listen to what's being removed).

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

use dsp_core::num;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralParams {
    /// Reduction depth (0..1): scales the per-bin gain reduction.
    pub amount: f64,
    /// Selectivity (0..1): sharpens the over-threshold mask; low =
    /// broad gentle ranges, high = narrow surgical notches.
    pub density: f64,
    /// +3 dB/oct trigger tilt (highs trigger slightly more).
    pub tilt: bool,
    /// Per-bin attack/release in ms.
    pub attack_ms: f64,
    pub release_ms: f64,
    /// Work range: bins outside are untouched.
    pub lo_hz: f64,
    pub hi_hz: f64,
    /// Bins below this absolute level never trigger (keeps the noise
    /// floor from being "suppressed").
    pub gate_db: f64,
    /// Relative mode (default): trigger on bin − smoothed-neighborhood.
    /// Absolute mode: trigger on bin level vs `threshold_db`.
    pub relative: bool,
    /// Threshold: dB **over the smoothed reference** in relative mode
    /// (0 = any prominence triggers; 6 = only strong resonances);
    /// absolute bin dB threshold otherwise.
    pub threshold_db: f64,
    /// Lock the current gain curve (ANINA Freeze).
    pub freeze: bool,
    /// Output morph: 0 = suppression, 1 = isolation (the removed part).
    pub delta: f64,
}

impl Default for SpectralParams {
    fn default() -> Self {
        Self {
            amount: 0.5,
            density: 0.5,
            tilt: true,
            attack_ms: 3.0,
            release_ms: 80.0,
            lo_hz: 80.0,
            hi_hz: 16000.0,
            gate_db: -70.0,
            relative: true,
            threshold_db: 4.0,
            freeze: false,
            delta: 0.0,
        }
    }
}

/// How far a bin's reduction reaches into its neighbours, **in octaves**, at
/// the two ends of the Density knob.
///
/// Measured with an 18 dB spectral band on a resonance planted in noise and
/// left eight seconds to settle, read as a fraction of the band's full depth:
///
/// ```text
///   offset      -0.166   -0.089   +0.084   +0.149   +0.166   +0.25  octaves
///   density 0     0.65     0.76     0.90     0.83     0.80    0.00
///   density 25    0.21     0.78     0.90     0.84     0.34    0.00
///   density 50    0.00     0.81     0.91     0.06     0.00    0.00
/// ```
///
/// **In octaves, not hertz.** Read in hertz the same measurements look wildly
/// asymmetric — at density 25 a bin 109 Hz above the resonance comes down
/// 15.07 dB and one 109 Hz below it 3.81 — and no symmetric width can fit
/// that. The asymmetry is entirely the log scale: -109 Hz is 0.166 octaves
/// out and +109 Hz only 0.149, and at 0.166 either side the two readings are
/// 3.81 and 6.15. A constant-Q neighbourhood, which is also what an analysis
/// with a fixed bin count gives you when you think in musical intervals.
///
/// The reach shrinks with Density — 0.24 octaves at 0, 0.20 at 25, 0.17 at 50
/// — and inside it the profile is graded, not flat. The old spread was a
/// max-hold in hertz: flat to the edge of its window and then a cliff, which
/// put the error exactly at the edges (5.6 dB at +160 Hz, where ours had
/// recovered and the plugin had not).
///
/// These are wider than they were before the reduction took the band's own
/// curve. With a rectangular region the spread had to supply all of the
/// narrowing; now the curve supplies most of it and the spread only adds what
/// Density asks for on top, so fitting them together moved the reach out and
/// sharpened the taper:
///
/// ```text
///   floor  range  exp   density 0    25    50
///    0.09   0.15  6.0       2.86    4.74  3.74   <- chosen
///    0.09   0.15  3.0       6.06    6.81  2.75
///    0.12   0.13  6.0       2.57    6.40  8.32
///    0.08   0.17  8.0       2.66    6.60  4.56
/// ```
const SPREAD_FLOOR_OCT: f64 = 0.09;
const SPREAD_RANGE_OCT: f64 = 0.15;

/// The shape of the grade, as a fraction of full depth against a fraction of
/// the reach.
///
/// `1 - x^6` — flat for most of the reach and then falling away steeply, which
/// is what the plugin traces: at Density 25 a bin 0.149 octaves out is at full
/// depth and one 0.166 octaves out is at 0.42 of it. A gentler `1 - x^3` gives
/// up depth far too early and measured 6.1 dB shallow at Density 0.
const SPREAD_TAPER_EXP: i32 = 6;

#[inline]
fn spread_taper(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    1.0 - x.powi(SPREAD_TAPER_EXP)
}

/// Spectral Tilt: how much a bin's trigger is weighted per octave, and about
/// which frequency.
///
/// Twenty spectral bands across ten factory presets switch Tilt on, and it is
/// not a small correction: on "Djent Bass Punch and Cut" it is the difference
/// between the plugin applying nothing and applying its full 11 dB range.
/// Measured as the change Tilt makes to the applied reduction, on a wide bell
/// at 1 kHz with a -24 dB range:
///
/// ```text
///     Hz    125    250    500   1000   2000   4000   8000
///  Pro-Q  +1.76  +2.48  +2.38  +1.86  -0.38  -0.55  -0.53
/// ```
///
/// Less reduction low, slightly more high, crossing over at about 1.4 kHz —
/// not at 1 kHz, which is where the pivot used to sit and which left the low
/// end a decibel short.
///
/// It does not explain everything. On a **high shelf** at Density 100 the
/// plugin applies essentially nothing with Tilt on (-0.76 dB of an 11 dB
/// range at 3.5 kHz) where the same band with Tilt off applies -6.21; no
/// weighting that adds reduction above the pivot can do that, and it is the
/// opposite sign to the bell above. That case is still 10 dB out and is what
/// keeps "Djent Bass Punch and Cut" in the tail.
const SPECTRAL_TILT_DB_PER_OCT: f64 = 3.0;
const SPECTRAL_TILT_PIVOT_HZ: f64 = 1400.0;

/// What Tilt adds to a bin's trigger, in dB.
fn trigger_tilt_db(on: bool, hz: f64) -> f64 {
    if on && hz > 1.0 {
        SPECTRAL_TILT_DB_PER_OCT * (hz / SPECTRAL_TILT_PIVOT_HZ).log2()
    } else {
        0.0
    }
}

/// Spectral-neighborhood smoothing width in octaves (each side) for the
/// relative reference — roughly a third-octave view of "expected" level.
const SMOOTH_OCTAVES: f64 = 0.33;

/// The shape a spectral band's reduction takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpectralShape {
    Bell,
    LowShelf,
    HighShelf,
}

/// Follow a level in dB, starting at its first value rather than at silence.
fn follow_level(db: f64, level: &mut f64, coeff: f64) {
    if *level <= -119.0 {
        *level = db;
    } else {
        *level += (db - *level) * coeff;
    }
}

/// An Auto threshold: one for the whole region, taken from how loud the
/// programme is around the band, not one per bin.
///
/// A threshold per bin asks each bin how loud *it* usually is, so a quiet
/// bin's own peaks pull it down as far as the loudest one's: on cymbals the
/// whole top came down where only its loudest part should have. With one
/// threshold for the region, a bin is turned down by how far it stands out
/// of the programme, and what is quiet is left alone.
///
/// The values were fitted against how such a band behaves on drums, voice,
/// guitar and noise, at ranges from 3 to 24 dB.
mod auto {
    /// The level a bin is judged by, smoothed over this long, in ms. Long
    /// enough to steady one frame's value, short enough to follow a hit.
    pub(super) const LEVEL_MS: f64 = 6.6;
    /// The threshold sits `range * RANGE_SCALE - HEADROOM_DB` under the
    /// programme, so a band stops a little short of its full range.
    pub(super) const RANGE_SCALE: f64 = 1.152;
    pub(super) const HEADROOM_DB: f64 = 5.92;
    /// Programme quieter than this doesn't lower the threshold further, so
    /// a tail or the noise between songs is left alone.
    pub(super) const FLOOR_DB: f64 = -57.8;
    /// How fast the programme's level follows a louder sound, in ms, and
    /// how fast it falls when the sound goes, in dB a second.
    pub(super) const RISE_MS: f64 = 4.65;
    pub(super) const FALL_DB_PER_S: f64 = 0.65;
    /// Half the width of the soft knee around the threshold, in dB.
    pub(super) const KNEE_DB: f64 = 13.7;
    /// How sharply the region's level follows its loudest bin: the power
    /// the bins' powers are raised to before they are added.
    pub(super) const LOUDEST: f64 = 8.15;
    /// How narrow a bell listens, against its Q, and how far outside its
    /// frequency a shelf still does.
    pub(super) const LISTEN_BELL: f64 = 1.75;
    pub(super) const LISTEN_SHELF: f64 = 1.24;
    /// The reduction's shape: a bell's Q against its drawn one; a shelf's
    /// slope per unit of Q, and how far out its half-way point sits:
    /// `1 + SHELF_CORNER / (q + SHELF_CORNER_Q)` times its frequency.
    pub(super) const BELL_Q: f64 = 1.1;
    pub(super) const SHELF_SLOPE: f64 = 5.82;
    pub(super) const SHELF_CORNER: f64 = 0.184;
    pub(super) const SHELF_CORNER_Q: f64 = 0.177;
    /// The band's attack and release times against a set threshold's.
    pub(super) const ATTACK_SCALE: f64 = 1.73;
    pub(super) const RELEASE_SCALE: f64 = 1.75;

    /// The programme's level, one frame on.
    pub(super) fn programme(before: f64, now: f64, rise: f64, fall_db: f64) -> f64 {
        let now = now.max(FLOOR_DB);
        if now > before {
            before + (now - before) * rise
        } else {
            (before - fall_db).max(now)
        }
    }

    /// How far a bin `over` the threshold is turned down, with its knee.
    pub(super) fn reduction(over: f64, range_db: f64) -> f64 {
        let bent = if over <= -KNEE_DB {
            0.0
        } else if over >= KNEE_DB {
            over
        } else {
            (over + KNEE_DB) * (over + KNEE_DB) / (4.0 * KNEE_DB)
        };
        bent.min(range_db)
    }
}

/// How long the reduction the display calls settled is averaged over, in
/// seconds.
pub const SPECTRAL_SETTLE_S: f64 = 3.0;

/// Time constant of the per-bin level the threshold is compared against, in
/// milliseconds.
///
/// The trigger cannot read a bin's *instantaneous* magnitude. On noise those
/// fluctuate several decibels frame to frame, and the spreading pass then
/// takes the loudest of a neighbourhood — so the reduction comes out deeper
/// than the threshold asks for, and **worse at high frequencies**, where a
/// neighbourhood a fixed fraction of an octave wide covers far more bins. A
/// high shelf measured 2.4 dB deeper than a bell of the same range for that
/// reason alone.
///
/// Smoothing the analysis first is what a level detector does anyway, and it
/// makes the headroom constant mean nearly the same thing at 300 Hz and at
/// 15 kHz. 50 ms left a shelf a decibel deeper than a bell of the same range;
/// 100 halves that, and going further trades it for depth that has to be
/// bought back through the headroom anyway.
pub const SPECTRAL_LEVEL_MS: f64 = 100.0;

/// How the reduction's width relates to the band's drawn Q.
///
/// The reduction is **narrower than the band's own curve**. Measured on flat
/// noise at Density 0 with Auto, at three Qs, and fitted as an analog peaking
/// magnitude, the shape that comes out has twice the drawn Q:
///
/// ```text
///   f/f0     0.5    0.71    0.84    1.0    1.19    1.41    2.0
///   Q 0.341  0.48   0.70    0.91    1.00   0.90    0.76    0.52   (of full depth)
///   Q 1.0    0.19   0.36    0.64    1.00   0.64    0.40    0.21
///   Q 3.0     —     0.11    0.33    1.00   0.33    0.15    0.02
/// ```
///
/// Reading the drawn Q straight into the shape puts the Q 0.341 case at 0.88
/// of full depth half an octave out where the plugin is at 0.48.
const SPECTRAL_Q_SCALE: f64 = 2.0;

/// How steeply a spectral shelf's reduction transitions, in slope per unit Q.
const SPECTRAL_SHELF_SLOPE: f64 = 6.4;
/// How far above the band's frequency the transition's half-way point sits,
/// as `1 + SPECTRAL_SHELF_CORNER / (q + 0.25)` times it.
const SPECTRAL_SHELF_CORNER: f64 = 0.53;

/// One band-shaped spectral region (Pro-Q "Spectral" band).
///
/// A spectral band is **the band's own curve with a per-bin gain**, not a
/// rectangular window over a frequency range. That distinction is the whole
/// behaviour: fed flat noise, a spectral band on Auto pulls its entire curve
/// down — a bell-shaped 20 dB cut with a -24 dB range — where a prominence
/// detector finds nothing to react to and does nothing at all. That was worth
/// 5.7 dB on "Kick - Bad PZM Rescue" alone, and 42 of the 171 factory presets
/// carry a spectral band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralRegion {
    /// The band's frequency and Q — the reduction takes this shape.
    pub freq_hz: f64,
    pub q: f64,
    pub shape: SpectralShape,
    /// The band's dynamic range magnitude in dB (non-negative ceiling).
    pub max_depth_db: f64,
    /// False = downward compression/suppression (`range_db < 0`),
    /// true = upward expansion (`range_db > 0`).
    pub expand: bool,
    /// Absolute per-bin threshold in dBFS (or dB over smoothed reference when
    /// `relative` is true). Ignored while `auto` is set.
    pub threshold_db: f64,
    /// Learn the threshold from the region's own programme level.
    pub auto: bool,
    /// Relative prominence trigger (bin minus smoothed spectral neighborhood).
    pub relative: bool,
    /// Per-bin selectivity 0..1 for **this** region.
    ///
    /// Pro-Q sets Density per band, not per instance, and the factory library
    /// uses 25 distinct values across its 74 spectral bands — so a single
    /// engine-wide figure cannot represent a preset that pairs a broad
    /// de-esser with a surgical notch, which is the normal case.
    pub density: f64,
    /// Pink-noise tilt on this region's trigger, so highs are judged against
    /// a -3 dB/oct expectation rather than a flat one.
    pub tilt: bool,
    /// Stereo / Left / Right / Mid / Side placement this region senses and shapes.
    pub placement: crate::runtime::band::Placement,
    /// Per-band attack time constant in milliseconds.
    pub attack_ms: f64,
    /// Per-band release time constant in milliseconds.
    pub release_ms: f64,
    /// Trigger from the external sidechain key when one is routed.
    pub external_key: bool,
    /// Restrict spectral trigger detection to `[side_lo_hz, side_hi_hz]`.
    pub side_filtered: bool,
    pub side_lo_hz: f64,
    pub side_hi_hz: f64,
}

impl Default for SpectralRegion {
    fn default() -> Self {
        Self {
            freq_hz: 1_000.0,
            q: 1.0,
            shape: SpectralShape::Bell,
            max_depth_db: 0.0,
            expand: false,
            threshold_db: -24.0,
            auto: true,
            relative: false,
            density: 0.5,
            tilt: true,
            placement: crate::runtime::band::Placement::Stereo,
            attack_ms: 3.0,
            release_ms: 80.0,
            external_key: false,
            side_filtered: false,
            side_lo_hz: 20.0,
            side_hi_hz: 20_000.0,
        }
    }
}

/// The reduction's shape, normalised to 1 at the band's own frequency.
///
/// An analog peaking magnitude at [`SPECTRAL_Q_SCALE`] times the drawn Q, with
/// the depth setting how far the skirts reach — a deep cut is relatively
/// narrower than a shallow one, which is what the plugin measures like.
fn region_envelope(r: &SpectralRegion, hz: f64) -> f64 {
    if hz <= 0.0 || r.freq_hz <= 0.0 {
        return 0.0;
    }
    let ratio = hz / r.freq_hz;
    match r.shape {
        SpectralShape::Bell => {
            let depth = r.max_depth_db.abs().max(0.1);
            let a = 10.0f64.powf(-depth / 40.0);
            let qs = (r.q * if r.auto { auto::BELL_Q } else { SPECTRAL_Q_SCALE }).max(0.02);
            let u = 1.0 / ratio - ratio;
            // |H|² of an analog peaking filter: (u² + (A/Q)²) / (u² + 1/(AQ)²).
            // `u` is squared — it is negative above the band's frequency, and
            // a linear `u` there drove the ratio negative and the reduction
            // to full depth across the whole upper spectrum.
            let num = u.mul_add(u, (a / qs) * (a / qs));
            let den = u.mul_add(u, 1.0 / (a * qs) / (a * qs));
            let db = 10.0 * (num / den).max(1.0e-30).log10();
            (db / -depth).clamp(0.0, 1.0)
        }
        // A spectral shelf's transition is far steeper than the shelf the
        // band draws, and its half-way point sits ABOVE the band's frequency,
        // by a margin that closes as Q rises. Measured at three Qs with a
        // -10 dB range on flat noise, as a fraction of full depth:
        //
        // ```text
        //   f/f0      0.84   1.00   1.19   1.41   2.00   2.83   3.36
        //   Q 0.2     0.06   0.26   0.37   0.42   0.66   0.92   1.00
        //   Q 0.689   0.02   0.12   0.29   0.43   0.76   0.99   1.00
        //   Q 2.0     0.00   0.05   0.41   0.73   0.99   1.00   1.00
        // ```
        //
        // The band's own shelf would read 0.5 at f0 at every Q. Fitted, the
        // corner sits at `1 + 0.53/(q + 0.25)` times the band's frequency and
        // the transition falls at `6.4 * q` poles' worth of slope.
        SpectralShape::HighShelf | SpectralShape::LowShelf => {
            let q = r.q.max(0.02);
            let (slope, corner) = if r.auto {
                (auto::SHELF_SLOPE, auto::SHELF_CORNER / (q + auto::SHELF_CORNER_Q))
            } else {
                (SPECTRAL_SHELF_SLOPE, SPECTRAL_SHELF_CORNER / (q + 0.25))
            };
            let slope = (slope * q).clamp(0.5, 40.0);
            let corner = 1.0 + corner;
            let x = if matches!(r.shape, SpectralShape::HighShelf) {
                corner / ratio
            } else {
                ratio * corner
            };
            1.0 / (1.0 + x.powf(slope))
        }
    }
}

/// How loudly an Auto band hears the bin at `hz`, in dB: 0 at the band's
/// own frequency (from it outwards for a shelf), less the further away.
fn listening_db(r: &SpectralRegion, hz: f64) -> f64 {
    if hz <= 0.0 || r.freq_hz <= 0.0 {
        return -120.0;
    }
    let ratio = hz / r.freq_hz;
    let away = match r.shape {
        SpectralShape::Bell => auto::LISTEN_BELL * r.q.max(0.02) * (1.0 / ratio - ratio),
        SpectralShape::HighShelf => auto::LISTEN_SHELF / ratio,
        SpectralShape::LowShelf => auto::LISTEN_SHELF * ratio,
    };
    -10.0 * away.mul_add(away, 1.0).log10()
}

const NUM_PLACEMENTS: usize = 5;

#[inline]
const fn placement_index(p: crate::runtime::band::Placement) -> usize {
    match p {
        crate::runtime::band::Placement::Stereo => 0,
        crate::runtime::band::Placement::Left => 1,
        crate::runtime::band::Placement::Right => 2,
        crate::runtime::band::Placement::Mid => 3,
        crate::runtime::band::Placement::Side => 4,
    }
}

/// Everything the engine tracks for one FFT bin.
#[derive(Debug, Clone, Copy)]
struct Bin {
    /// Instantaneous analysis magnitude per placement (Stereo, L, R, M, S), dB.
    mag_db: [f64; NUM_PLACEMENTS],
    /// `mag_db` smoothed over `SPECTRAL_LEVEL_MS` — what the trigger reads.
    level_db: [f64; NUM_PLACEMENTS],
    /// Neighbourhood average of `mag_db`, for relative (prominence) mode.
    ref_db: [f64; NUM_PLACEMENTS],
    /// `mag_db` smoothed over [`auto::LEVEL_MS`]: what an Auto band reads.
    quick_db: [f64; NUM_PLACEMENTS],
    /// The same levels of the external sidechain key.
    key_mag_db: [f64; NUM_PLACEMENTS],
    key_level_db: [f64; NUM_PLACEMENTS],
    key_ref_db: [f64; NUM_PLACEMENTS],
    key_quick_db: [f64; NUM_PLACEMENTS],
    /// Global-mode trigger target before spread, dB.
    target_db: f64,
    /// Global-mode spread reach, octaves.
    spread_oct: f64,
    /// Net applied reduction (positive = cut, negative = boost), dB, for `gain_curve()`.
    gr_db: f64,
    /// `gr_db` averaged over [`SPECTRAL_SETTLE_S`].
    settled_gr_db: f64,
    /// Global-mode linear gain.
    gain: f64,
    /// log2 of the bin's centre frequency, cached for the spread passes.
    log2_hz: f64,
}

impl Bin {
    const SILENT: Self = Self {
        mag_db: [-120.0; NUM_PLACEMENTS],
        level_db: [-120.0; NUM_PLACEMENTS],
        ref_db: [-120.0; NUM_PLACEMENTS],
        quick_db: [-120.0; NUM_PLACEMENTS],
        key_mag_db: [-120.0; NUM_PLACEMENTS],
        key_level_db: [-120.0; NUM_PLACEMENTS],
        key_ref_db: [-120.0; NUM_PLACEMENTS],
        key_quick_db: [-120.0; NUM_PLACEMENTS],
        target_db: 0.0,
        spread_oct: 0.0,
        gr_db: 0.0,
        settled_gr_db: 0.0,
        gain: 1.0,
        log2_hz: 0.0,
    };
}

/// How long the path takes to fade in or out, samples: the graph's own
/// fade of a delay line that changes, as its latency is that change.
const SWITCH_FADE: usize = 128;

/// The path fading in or out of the signal. Its latency comes and goes with
/// it, so the late sound and the dry can't be lined up: going out, one
/// crossfades into the other; coming in, the dry fades out, and the late
/// sound fades in when its first sample is due.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Switch {
    /// Where it is going: out, its regions still at work until it's there.
    leaving: bool,
    /// Samples since it came in.
    played: usize,
    dry: f64,
    late: f64,
}

pub struct SpectralEngine {
    pub params: SpectralParams,
    /// When non-empty, band regions REPLACE the global lo/hi/amount/
    /// threshold: every active region contributes independently on its
    /// own placement and sums cleanly in dB.
    regions: Vec<SpectralRegion>,
    /// Which band each region is: what a region holds (its curve, its
    /// ballistics, its reduction) is kept by its band's number, so one
    /// leaving doesn't hand its reduction to the next.
    region_bands: Vec<usize>,
    /// The path being switched in or out of the signal.
    switch: Option<Switch>,
    /// Each band's normalised curve, one value per bin. Rebuilt whenever the
    /// regions change; a peaking magnitude per bin per frame would be far too
    /// much arithmetic for the audio thread.
    region_env: Vec<Vec<f64>>,
    /// How loudly each Auto band hears each bin, dB ([`listening_db`]).
    region_listen_db: Vec<Vec<f64>>,
    /// How loud the programme is around each Auto band, dB.
    region_programme_db: Vec<f64>,
    /// Per-region smoothed per-bin excursion magnitude (non-negative dB).
    region_gr_db: Vec<Vec<f64>>,
    /// Per-region `(attack_coeff, release_coeff)` at hop rate.
    region_coeffs: Vec<(f64, f64)>,
    /// Scratch per-bin target buffer for one region.
    region_target: Vec<f64>,
    /// Net signed gain (dB) accumulated per placement for the current frame.
    placement_gain_db: [Vec<f64>; NUM_PLACEMENTS],
    settled_coeff: f64,
    quick_coeff: f64,
    programme_rise: f64,
    programme_fall_db: f64,
    /// Each region's curve-weighted mean reduction, in dB (positive = cut,
    /// negative = boost) — used by Auto Gain.
    region_reduction_db: Vec<f64>,
    fft: Arc<dyn RealToComplex<f64>>,
    ifft: Arc<dyn ComplexToReal<f64>>,
    fft_scratch: Vec<Complex<f64>>,
    ifft_scratch: Vec<Complex<f64>>,
    block: usize,
    hop: usize,
    window: Vec<f64>,
    /// One entry per FFT bin.
    bins: Vec<Bin>,
    /// Reusable buffer for the spreading pass — no allocation on the audio thread.
    scratch_db: Vec<f64>,
    /// Input rings (per channel) + external sidechain key input rings.
    in_buf: [Vec<f64>; 2],
    key_in_buf: [Vec<f64>; 2],
    key_active: bool,
    /// Overlap-add accumulators (per channel).
    ola: [Vec<f64>; 2],
    /// O(1) power-of-two output ring buffer (per channel).
    out_ring: [Vec<f64>; 2],
    out_mask: usize,
    out_read: usize,
    out_write: usize,
    out_len: usize,
    fill: usize,
    preroll: usize,
    // Scratch (preallocated).
    frame: Vec<f64>,
    spec: [Vec<Complex<f64>>; 2],
    key_spec: [Vec<Complex<f64>>; 2],
    level_coeff: f64,
    attack_coeff: f64,
    release_coeff: f64,
    sample_rate: f64,
    primed: bool,
}

impl SpectralEngine {
    /// `block` must be a power of two (512 / 1024 / 2048 / 4096).
    #[must_use]
    pub fn new(sample_rate: f64, block: usize) -> Self {
        let mut engine = Self::with_capacity(sample_rate, block, 24);
        engine.reset();
        engine
    }

    pub(crate) fn with_capacity(sample_rate: f64, block: usize, capacity: usize) -> Self {
        let mut planner = RealFftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(block);
        let ifft = planner.plan_fft_inverse(block);
        let hop = block / 4;
        let window: Vec<f64> = (0..block)
            .map(|i| {
                let t = num::count_to_f64(i) / num::count_to_f64(block);
                0.5f64.mul_add(-(core::f64::consts::TAU * t).cos(), 0.5)
            })
            .collect();
        let bins = block.saturating_div(2).saturating_add(1);
        let out_cap = block.saturating_mul(2).next_power_of_two();
        let mut e = Self {
            params: SpectralParams::default(),
            regions: Vec::with_capacity(capacity),
            region_bands: Vec::with_capacity(capacity),
            switch: None,
            region_env: (0..capacity).map(|_| vec![0.0; bins]).collect(),
            region_listen_db: (0..capacity).map(|_| vec![0.0; bins]).collect(),
            region_programme_db: vec![auto::FLOOR_DB; capacity],
            region_gr_db: (0..capacity).map(|_| vec![0.0; bins]).collect(),
            region_coeffs: vec![(1.0, 1.0); capacity],
            region_target: vec![0.0; bins],
            placement_gain_db: core::array::from_fn(|_| vec![0.0; bins]),
            settled_coeff: 1.0,
            quick_coeff: 1.0,
            programme_rise: 1.0,
            programme_fall_db: 0.0,
            region_reduction_db: vec![0.0; capacity],
            fft_scratch: fft.make_scratch_vec(),
            ifft_scratch: ifft.make_scratch_vec(),
            fft,
            ifft,
            block,
            hop,
            window,
            in_buf: [vec![0.0; block], vec![0.0; block]],
            key_in_buf: [vec![0.0; block], vec![0.0; block]],
            key_active: false,
            ola: [vec![0.0; block], vec![0.0; block]],
            out_ring: [vec![0.0; out_cap], vec![0.0; out_cap]],
            out_mask: out_cap - 1,
            out_read: 0,
            out_write: 0,
            out_len: 0,
            fill: 0,
            preroll: 0,
            frame: vec![0.0; block],
            spec: [vec![Complex::new(0.0, 0.0); bins], vec![Complex::new(0.0, 0.0); bins]],
            key_spec: [vec![Complex::new(0.0, 0.0); bins], vec![Complex::new(0.0, 0.0); bins]],
            level_coeff: 1.0,
            bins: vec![Bin::SILENT; bins],
            scratch_db: vec![0.0; bins],
            attack_coeff: 1.0,
            release_coeff: 1.0,
            sample_rate,
            primed: false,
        };
        e.update(sample_rate);
        e
    }

    #[inline]
    fn hop_coeff(&self, ms: f64) -> f64 {
        let hop_s = num::count_to_f64(self.hop) / self.sample_rate.max(1.0);
        if ms <= 0.0 { 1.0 } else { 1.0 - (-hop_s / (ms * 0.001)).exp() }
    }

    /// A band's attack and release for one frame. An Auto band's own times
    /// are a little longer than the same settings under a set threshold.
    fn ballistics(&self, r: &SpectralRegion) -> (f64, f64) {
        let (attack, release) = if r.auto {
            (auto::ATTACK_SCALE, auto::RELEASE_SCALE)
        } else {
            (1.0, 1.0)
        };
        (self.hop_coeff(r.attack_ms * attack), self.hop_coeff(r.release_ms * release))
    }

    /// Latency in samples (one analysis block minus the sample that
    /// completes it — verified by impulse: a spike at t returns at
    /// t + block − 1).
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.block.saturating_sub(1)
    }

    /// Replace the band-region set (preallocated capacity 24 — no
    /// audio-thread allocation up to 24 regions).
    pub fn set_regions(&mut self, regions: &[SpectralRegion]) {
        self.follow(regions.iter().copied().enumerate(), false);
    }

    /// The spectral bands, each with its band's number, in order. While the
    /// sound plays (`playing`) the path fades in with its first band and
    /// out with its last; before, it is simply there or not.
    pub(crate) fn set_bands(&mut self, bands: &[(usize, SpectralRegion)], playing: bool) {
        self.follow(bands.iter().copied(), playing);
    }

    fn follow(&mut self, bands: impl ExactSizeIterator<Item = (usize, SpectralRegion)> + Clone, playing: bool) {
        if bands.len() == 0 {
            if self.regions.is_empty() {
                return;
            }
            if playing {
                self.switch
                    .get_or_insert(Switch {
                        leaving: true,
                        played: self.latency(),
                        dry: 0.0,
                        late: 1.0,
                    })
                    .leaving = true;
            } else {
                self.leave();
            }
            return;
        }
        if let Some(switch) = &mut self.switch {
            switch.leaving = false;
        } else if self.regions.is_empty() && playing {
            self.switch = Some(Switch {
                leaving: false,
                played: 0,
                dry: 1.0,
                late: 0.0,
            });
        }
        let known = self.regions.iter().zip(&self.region_bands).map(|(region, band)| (*band, *region));
        if bands.len() == self.regions.len() && known.eq(bands.clone()) {
            return;
        }
        self.regions.clear();
        self.region_bands.clear();
        for (band, region) in bands.take(self.regions.capacity()) {
            self.regions.push(region);
            self.region_bands.push(band);
        }
        let bins = self.bins.len();
        let bin_hz = self.sample_rate / num::count_to_f64(self.block);
        for (&band, r) in self.region_bands.iter().zip(&self.regions) {
            if let Some(env) = self.region_env.get_mut(band) {
                for (i, value) in env.iter_mut().enumerate().take(bins) {
                    *value = region_envelope(r, num::count_to_f64(i) * bin_hz);
                }
            }
            if let Some(listen) = self.region_listen_db.get_mut(band) {
                for (i, value) in listen.iter_mut().enumerate().take(bins) {
                    let hz = num::count_to_f64(i) * bin_hz;
                    let heard = !r.side_filtered || (r.side_lo_hz..=r.side_hi_hz).contains(&hz);
                    *value = if heard {
                        listening_db(r, hz) + trigger_tilt_db(r.tilt, hz)
                    } else {
                        -120.0
                    };
                }
            }
            let coeffs = self.ballistics(r);
            if let Some(c) = self.region_coeffs.get_mut(band) {
                *c = coeffs;
            }
        }
        // A band that isn't here holds nothing, so it comes back clean.
        let held = self
            .region_gr_db
            .iter_mut()
            .zip(&mut self.region_reduction_db)
            .zip(&mut self.region_programme_db);
        for (band, ((gr, mean), programme)) in held.enumerate() {
            if !self.region_bands.contains(&band) {
                gr.fill(0.0);
                *mean = 0.0;
                *programme = auto::FLOOR_DB;
            }
        }
    }

    /// Out of the signal, with nothing left in it.
    fn leave(&mut self) {
        self.regions.clear();
        self.region_bands.clear();
        self.reset();
    }

    /// What an Auto band asks of each bin this frame, before the spread: the
    /// programme's level around the band sets one threshold for all of them.
    fn auto_target(&mut self, band: usize, r: &SpectralRegion, placement: usize, key: bool) {
        let heard = |bin: &Bin, listen: f64| {
            listen
                + if key {
                    bin.key_quick_db[placement]
                } else {
                    bin.quick_db[placement]
                }
        };
        let listen = &self.region_listen_db[band];
        // The constant term holds no pitch, so the band doesn't listen to it.
        let levels = || self.bins.iter().zip(listen).skip(2).map(|(bin, &listen)| heard(bin, listen));
        let loudest = levels().fold(-300.0, f64::max);
        // Bins further down than this don't move the sum.
        let near = loudest - 30.0 / auto::LOUDEST;
        let sum: f64 = levels()
            .filter(|level| *level > near)
            .map(|level| 10.0f64.powf(auto::LOUDEST * (level - loudest) / 10.0))
            .sum();
        let region = loudest + 10.0 / auto::LOUDEST * sum.max(1.0).log10();
        let programme = &mut self.region_programme_db[band];
        *programme = auto::programme(*programme, region, self.programme_rise, self.programme_fall_db);
        let threshold = *programme - (r.max_depth_db * auto::RANGE_SCALE - auto::HEADROOM_DB);
        let env = &self.region_env[band];
        for (((target, bin), &listen), &e) in self.region_target.iter_mut().zip(&self.bins).zip(listen).zip(env) {
            *target = if e * r.max_depth_db <= 1.0e-4 {
                0.0
            } else {
                auto::reduction(heard(bin, listen) - threshold, r.max_depth_db)
            };
        }
    }

    /// Widen each bin's reduction into its neighbourhood (global mode).
    fn spread_targets(&mut self, bins: usize) {
        if bins == 0 {
            return;
        }

        let mut spread = core::mem::take(&mut self.scratch_db);
        spread.clear();
        spread.resize(bins, 0.0);

        let (mut peak, mut reach, mut from) = (0.0f64, 1.0f64, f64::NEG_INFINITY);
        for (slot, bin) in spread.iter_mut().zip(&self.bins).take(bins) {
            let dist = bin.log2_hz - from;
            let carried = if dist < reach { peak * spread_taper(dist / reach) } else { 0.0 };
            if bin.target_db >= carried {
                peak = bin.target_db;
                reach = bin.spread_oct.max(1.0e-6);
                from = bin.log2_hz;
                *slot = bin.target_db;
            } else {
                *slot = carried;
            }
        }

        let (mut peak, mut reach, mut from) = (0.0f64, 1.0f64, f64::INFINITY);
        for (slot, bin) in spread.iter_mut().zip(&self.bins).take(bins).rev() {
            let dist = from - bin.log2_hz;
            let carried = if dist < reach { peak * spread_taper(dist / reach) } else { 0.0 };
            if bin.target_db >= carried {
                peak = bin.target_db;
                reach = bin.spread_oct.max(1.0e-6);
                from = bin.log2_hz;
            } else if carried > *slot {
                *slot = carried;
            }
        }

        for (bin, &spread_db) in self.bins.iter_mut().zip(spread.iter()).take(bins) {
            bin.target_db = spread_db;
        }
        self.scratch_db = spread;
    }

    /// Widen a single region's per-bin targets into their neighbourhood using
    /// that region's own `spread_oct`.
    fn spread_region_target(&mut self, bins: usize, spread_oct: f64) {
        if bins == 0 {
            return;
        }
        let reach = spread_oct.max(1.0e-6);
        let mut spread = core::mem::take(&mut self.scratch_db);
        spread.clear();
        spread.resize(bins, 0.0);

        let (mut peak, mut from) = (0.0f64, f64::NEG_INFINITY);
        for ((slot, &target), bin) in spread.iter_mut().zip(&self.region_target).zip(&self.bins).take(bins) {
            let dist = bin.log2_hz - from;
            let carried = if dist < reach { peak * spread_taper(dist / reach) } else { 0.0 };
            if target >= carried {
                peak = target;
                from = bin.log2_hz;
                *slot = target;
            } else {
                *slot = carried;
            }
        }

        let (mut peak, mut from) = (0.0f64, f64::INFINITY);
        for ((slot, &target), bin) in spread.iter_mut().zip(&self.region_target).zip(&self.bins).take(bins).rev() {
            let dist = from - bin.log2_hz;
            let carried = if dist < reach { peak * spread_taper(dist / reach) } else { 0.0 };
            if target >= carried {
                peak = target;
                from = bin.log2_hz;
            } else if carried > *slot {
                *slot = carried;
            }
        }

        for (dst, &src) in self.region_target.iter_mut().zip(&spread).take(bins) {
            *dst = src;
        }
        self.scratch_db = spread;
    }

    /// What the engine is taking off, bin by bin: the bin's centre in Hz,
    /// the reduction being applied right now, and the reduction that has
    /// been there for the last few seconds — both in dB, positive for cut.
    pub fn gain_curve(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        self.bins.iter().map(|bin| (bin.log2_hz.exp2(), bin.gr_db, bin.settled_gr_db))
    }

    /// The mean reduction band `band` is applying right now, in dB (positive
    /// for cut, negative for upward expansion).
    #[must_use]
    pub fn region_reduction_db(&self, band: usize) -> f64 {
        self.region_reduction_db.get(band).copied().unwrap_or(0.0)
    }

    /// Whether any band is spectral. One on its way out no longer is.
    #[must_use]
    pub const fn has_regions(&self) -> bool {
        !self.regions.is_empty() && !matches!(self.switch, Some(Switch { leaving: true, .. }))
    }

    /// Whether the sound goes through it, on its way out included.
    pub(crate) const fn in_path(&self) -> bool {
        !self.regions.is_empty()
    }

    /// Whether it is fading in or out
    /// ([`tick_switching`](Self::tick_switching)).
    pub(crate) const fn is_switching(&self) -> bool {
        self.switch.is_some()
    }

    /// [`tick_keyed`](Self::tick_keyed) while the path fades in or out.
    pub(crate) fn tick_switching(&mut self, left: f64, right: f64, key: Option<(f64, f64)>) -> (f64, f64) {
        if !self.in_path() {
            // It faded out earlier in this block.
            return (left, right);
        }
        let (late_left, late_right) = self.tick_keyed(left, right, key);
        let latency = self.latency();
        let Some(switch) = &mut self.switch else {
            return (late_left, late_right);
        };
        let step = 1.0 / num::count_to_f64(SWITCH_FADE);
        if switch.leaving {
            switch.dry = (switch.dry + step).min(1.0);
            switch.late = (switch.late - step).max(0.0);
        } else {
            switch.dry = (switch.dry - step).max(0.0);
            if switch.played >= latency {
                switch.late = (switch.late + step).min(1.0);
            }
        }
        switch.played = switch.played.saturating_add(1);
        let Switch { leaving, dry, late, .. } = *switch;
        if leaving && late == 0.0 && dry == 1.0 {
            self.leave();
        } else if !leaving && late == 1.0 && dry == 0.0 {
            self.switch = None;
        }
        (left.mul_add(dry, late_left * late), right.mul_add(dry, late_right * late))
    }
    pub fn update(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        let bin_hz = sample_rate / num::count_to_f64(self.block);
        for (i, bin) in self.bins.iter_mut().enumerate() {
            bin.log2_hz = (num::count_to_f64(i) * bin_hz).max(1.0).log2();
        }
        self.level_coeff = self.hop_coeff(SPECTRAL_LEVEL_MS);
        self.quick_coeff = self.hop_coeff(auto::LEVEL_MS);
        self.programme_rise = self.hop_coeff(auto::RISE_MS);
        self.programme_fall_db = auto::FALL_DB_PER_S * num::count_to_f64(self.hop) / sample_rate.max(1.0);
        self.settled_coeff = self.hop_coeff(SPECTRAL_SETTLE_S * 1000.0);
        self.attack_coeff = self.hop_coeff(self.params.attack_ms);
        self.release_coeff = self.hop_coeff(self.params.release_ms);
        for (&band, r) in self.region_bands.iter().zip(&self.regions) {
            let coeffs = self.ballistics(r);
            if let Some(c) = self.region_coeffs.get_mut(band) {
                *c = coeffs;
            }
        }
    }

    /// Process one stereo sample; returns the (delayed) processed pair.
    #[inline]
    pub fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        self.tick_keyed(left, right, None)
    }

    /// Process one stereo sample with an optional external sidechain key pair;
    /// returns the (delayed) processed pair in O(1) without allocating.
    #[inline]
    pub fn tick_keyed(&mut self, left: f64, right: f64, key: Option<(f64, f64)>) -> (f64, f64) {
        let pos = self.fill;
        let [in_l, in_r] = &mut self.in_buf;
        if let (Some(l), Some(r)) = (in_l.get_mut(pos), in_r.get_mut(pos)) {
            *l = left;
            *r = right;
        }
        if self.key_active != key.is_some() {
            for buf in &mut self.key_in_buf {
                buf.fill(0.0);
            }
        }
        if let Some((kl, kr)) = key {
            self.key_active = true;
            let [kin_l, kin_r] = &mut self.key_in_buf;
            if let (Some(l), Some(r)) = (kin_l.get_mut(pos), kin_r.get_mut(pos)) {
                *l = kl;
                *r = kr;
            }
        } else {
            self.key_active = false;
        }
        self.fill = self.fill.saturating_add(1);
        if self.fill == self.block {
            self.process_frame();
            // The first three output hops describe negative time. Keep their
            // overlap contributions but never emit their pre-ringing.
            if self.preroll > 0 {
                self.out_read = self.out_write;
                self.out_len = 0;
                self.preroll = self.preroll.saturating_sub(self.hop);
            }
            for buf in &mut self.in_buf {
                buf.copy_within(self.hop.., 0);
            }
            if self.key_active {
                for buf in &mut self.key_in_buf {
                    buf.copy_within(self.hop.., 0);
                }
            }
            self.fill = self.block.saturating_sub(self.hop);
        }
        if self.out_len == 0 {
            (0.0, 0.0)
        } else {
            let r = self.out_read;
            let out = (self.out_ring[0][r], self.out_ring[1][r]);
            self.out_read = (r + 1) & self.out_mask;
            self.out_len = self.out_len.saturating_sub(1);
            out
        }
    }

    /// Smooth a placement's `mag_db` across neighbours (two-pass octave one-pole)
    /// into `ref_db` for relative prominence detection.
    fn compute_ref_db(&mut self, bins: usize, bin_hz: f64, p: usize, key: bool) {
        let mut acc = self.bins.first().map_or(0.0, |b| if key { b.key_mag_db[p] } else { b.mag_db[p] });
        for (i, bin) in self.bins.iter_mut().enumerate().take(bins) {
            let f = num::count_to_f64(i.max(1)) * bin_hz;
            let neighbors = f * (SMOOTH_OCTAVES.exp2() - 1.0) / bin_hz;
            let c = 1.0 / (1.0 + neighbors.max(1.0));
            let mag = if key { bin.key_mag_db[p] } else { bin.mag_db[p] };
            acc += (mag - acc) * c;
            if key {
                bin.key_ref_db[p] = acc;
            } else {
                bin.ref_db[p] = acc;
            }
        }
        let mut acc = self.bins.last().map_or(0.0, |b| if key { b.key_mag_db[p] } else { b.mag_db[p] });
        for (i, bin) in self.bins.iter_mut().enumerate().take(bins).rev() {
            let f = num::count_to_f64(i.max(1)) * bin_hz;
            let neighbors = f * (SMOOTH_OCTAVES.exp2() - 1.0) / bin_hz;
            let c = 1.0 / (1.0 + neighbors.max(1.0));
            let mag = if key { bin.key_mag_db[p] } else { bin.mag_db[p] };
            acc += (mag - acc) * c;
            if key {
                bin.key_ref_db[p] = 0.5 * (bin.key_ref_db[p] + acc);
            } else {
                bin.ref_db[p] = 0.5 * (bin.ref_db[p] + acc);
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a decoded STFT routine covering global + multi-placement per-band spectral dynamics"
    )]
    fn process_frame(&mut self) {
        let bins = self.bins.len();
        // Forward FFT both main channels (windowed).
        for (input, spec) in self.in_buf.iter().zip(&mut self.spec) {
            for (slot, (x, w)) in self.frame.iter_mut().zip(input.iter().zip(&self.window)) {
                *slot = x * w;
            }
            let _ = self.fft.process_with_scratch(&mut self.frame, spec, &mut self.fft_scratch);
        }

        // Determine which placements and key spectra are needed by active regions.
        let mut main_mask: u8 = 1; // always update Stereo (bit 0)
        let mut key_mask: u8 = 0;
        let mut main_ref_mask: u8 = if self.regions.is_empty() && self.params.relative { 1 } else { 0 };
        let mut key_ref_mask: u8 = 0;
        for r in &self.regions {
            let p = placement_index(r.placement);
            let bit = 1u8 << p;
            if r.external_key && self.key_active {
                key_mask |= bit;
                if r.relative && !r.auto {
                    key_ref_mask |= bit;
                }
            } else {
                main_mask |= bit;
                if r.relative && !r.auto {
                    main_ref_mask |= bit;
                }
            }
        }

        if key_mask != 0 {
            for (input, spec) in self.key_in_buf.iter().zip(&mut self.key_spec) {
                for (slot, (x, w)) in self.frame.iter_mut().zip(input.iter().zip(&self.window)) {
                    *slot = x * w;
                }
                let _ = self.fft.process_with_scratch(&mut self.frame, spec, &mut self.fft_scratch);
            }
        }

        let bin_hz = self.sample_rate / num::count_to_f64(self.block);
        let scale = num::count_to_f64(self.block) * 0.25;
        let level_coeff = self.level_coeff;
        let quick_coeff = self.quick_coeff;
        let settled_coeff = self.settled_coeff;

        if !self.params.freeze {
            // Update the main placements' levels.
            {
                let [spec_l, spec_r] = &self.spec;
                for ((bin, sl), sr) in self.bins.iter_mut().zip(spec_l.iter()).zip(spec_r.iter()) {
                    let mags = [
                        if main_mask & 1 != 0 {
                            0.5 * (sl.norm() + sr.norm()) / scale
                        } else {
                            0.0
                        },
                        if main_mask & 2 != 0 { sl.norm() / scale } else { 0.0 },
                        if main_mask & 4 != 0 { sr.norm() / scale } else { 0.0 },
                        if main_mask & 8 != 0 {
                            (0.5 * (*sl + *sr)).norm() / scale
                        } else {
                            0.0
                        },
                        if main_mask & 16 != 0 {
                            (0.5 * (*sl - *sr)).norm() / scale
                        } else {
                            0.0
                        },
                    ];
                    for (p, magnitude) in mags.into_iter().enumerate() {
                        if main_mask & (1u8 << p) == 0 {
                            continue;
                        }
                        let db = 20.0 * magnitude.max(1.0e-10).log10();
                        bin.mag_db[p] = db;
                        follow_level(db, &mut bin.level_db[p], level_coeff);
                        follow_level(db, &mut bin.quick_db[p], quick_coeff);
                    }
                }
            }

            if key_mask != 0 {
                let [kspec_l, kspec_r] = &self.key_spec;
                for ((bin, sl), sr) in self.bins.iter_mut().zip(kspec_l.iter()).zip(kspec_r.iter()) {
                    let mags = [
                        if key_mask & 1 != 0 {
                            0.5 * (sl.norm() + sr.norm()) / scale
                        } else {
                            0.0
                        },
                        if key_mask & 2 != 0 { sl.norm() / scale } else { 0.0 },
                        if key_mask & 4 != 0 { sr.norm() / scale } else { 0.0 },
                        if key_mask & 8 != 0 {
                            (0.5 * (*sl + *sr)).norm() / scale
                        } else {
                            0.0
                        },
                        if key_mask & 16 != 0 {
                            (0.5 * (*sl - *sr)).norm() / scale
                        } else {
                            0.0
                        },
                    ];
                    for (p, magnitude) in mags.into_iter().enumerate() {
                        if key_mask & (1u8 << p) == 0 {
                            continue;
                        }
                        let db = 20.0 * magnitude.max(1.0e-10).log10();
                        bin.key_mag_db[p] = db;
                        follow_level(db, &mut bin.key_level_db[p], level_coeff);
                        follow_level(db, &mut bin.key_quick_db[p], quick_coeff);
                    }
                }
            }

            for p in 0..NUM_PLACEMENTS {
                if main_ref_mask & (1u8 << p) != 0 {
                    self.compute_ref_db(bins, bin_hz, p, false);
                }
                if key_ref_mask & (1u8 << p) != 0 {
                    self.compute_ref_db(bins, bin_hz, p, true);
                }
            }

            if self.regions.is_empty() {
                // Global standalone spectral mode.
                let global_sharp = self.params.density.clamp(0.0, 1.0).mul_add(3.0, 1.0);
                let params = self.params;
                let spread_oct = (1.0 - params.density.clamp(0.0, 1.0)).mul_add(SPREAD_RANGE_OCT, SPREAD_FLOOR_OCT);
                for (i, bin) in self.bins.iter_mut().enumerate().take(bins) {
                    let f = num::count_to_f64(i) * bin_hz;
                    let in_range = f >= params.lo_hz && f <= params.hi_hz;
                    let gated = bin.level_db[0] < params.gate_db;
                    let tilt_db = trigger_tilt_db(params.tilt, f);
                    let over = if params.relative {
                        bin.mag_db[0] - bin.ref_db[0] - params.threshold_db + tilt_db
                    } else {
                        bin.level_db[0] - params.threshold_db + tilt_db
                    };
                    bin.target_db = if in_range && !gated && over > 0.0 {
                        (over * global_sharp * params.amount.clamp(0.0, 1.0)).min(24.0)
                    } else {
                        0.0
                    };
                    bin.spread_oct = spread_oct;
                }
                self.spread_targets(bins);
                let (attack, release) = (self.attack_coeff, self.release_coeff);
                for bin in self.bins.iter_mut().take(bins) {
                    let c = if bin.target_db > bin.gr_db { attack } else { release };
                    bin.gr_db += (bin.target_db - bin.gr_db) * c;
                    bin.gain = 10.0f64.powf(-bin.gr_db / 20.0);
                    bin.settled_gr_db += (bin.gr_db - bin.settled_gr_db) * settled_coeff;
                }
            } else {
                // Per-band spectral mode: evaluate each active region on its own
                // placement, ballistics, density, tilt, sidechain filter, key,
                // and direction (downward suppression or upward expansion), then
                // sum signed dB gains cleanly across overlapping regions.
                for g in &mut self.placement_gain_db {
                    g.fill(0.0);
                }
                let num_regions = self.regions.len();
                let gate_db = self.params.gate_db;
                let key_active = self.key_active;
                for ri in 0..num_regions {
                    let (band, r) = (self.region_bands[ri], self.regions[ri]);
                    let p = placement_index(r.placement);
                    let use_key = r.external_key && key_active;
                    let spread_oct = (1.0 - r.density.clamp(0.0, 1.0)).mul_add(SPREAD_RANGE_OCT, SPREAD_FLOOR_OCT);
                    let (atk_c, rel_c) = self
                        .region_coeffs
                        .get(band)
                        .copied()
                        .unwrap_or((self.attack_coeff, self.release_coeff));

                    // Step 1: per-bin raw trigger target for this region.
                    if r.auto {
                        self.auto_target(band, &r, p, use_key);
                    } else {
                        let env = &self.region_env[band];
                        for (i, ((target, bin), &e)) in self.region_target.iter_mut().zip(&self.bins).zip(env.iter()).enumerate().take(bins)
                        {
                            let f = num::count_to_f64(i) * bin_hz;
                            let reach = e * r.max_depth_db;
                            let sc_ok = !r.side_filtered || (f >= r.side_lo_hz && f <= r.side_hi_hz);
                            if reach <= 1.0e-4 || !sc_ok {
                                *target = 0.0;
                                continue;
                            }
                            let (mag, level, ref_db) = if use_key {
                                (bin.key_mag_db[p], bin.key_level_db[p], bin.key_ref_db[p])
                            } else {
                                (bin.mag_db[p], bin.level_db[p], bin.ref_db[p])
                            };
                            if level < gate_db {
                                *target = 0.0;
                                continue;
                            }
                            let tilt_db = trigger_tilt_db(r.tilt, f);
                            let over = if r.relative {
                                mag - ref_db - r.threshold_db + tilt_db
                            } else {
                                level - r.threshold_db + tilt_db
                            };
                            *target = if over > 0.0 { over.min(r.max_depth_db) } else { 0.0 };
                        }
                    }

                    // Step 2: spread by this region's own density.
                    self.spread_region_target(bins, spread_oct);

                    // Step 3: apply region curve, per-region attack/release, and
                    // accumulate signed dB gain into this region's placement.
                    let sign = if r.expand { 1.0 } else { -1.0 };
                    let env = &self.region_env[band];
                    let gr_buf = &mut self.region_gr_db[band];
                    let p_gain = &mut self.placement_gain_db[p];
                    let (mut num, mut den) = (0.0f64, 0.0f64);
                    for (((&raw_target, &e), gr), pg) in self
                        .region_target
                        .iter()
                        .zip(env.iter())
                        .zip(gr_buf.iter_mut())
                        .zip(p_gain.iter_mut())
                        .take(bins)
                    {
                        let shaped = raw_target * e;
                        let c = if shaped > *gr { atk_c } else { rel_c };
                        *gr += (shaped - *gr) * c;
                        *pg += sign * *gr;
                        if e > 1.0e-3 {
                            // Positive reduction for cut, negative for upward expansion.
                            num += e * (-sign * *gr);
                            den += e;
                        }
                    }
                    if let Some(out) = self.region_reduction_db.get_mut(band) {
                        *out = if den > 0.0 { num / den } else { 0.0 };
                    }
                }

                // Update aggregate `bin.gr_db` / `bin.settled_gr_db` for `gain_curve()`.
                for (i, bin) in self.bins.iter_mut().enumerate().take(bins) {
                    let net_gain_db = self.placement_gain_db[0][i]
                        + 0.5
                            * (self.placement_gain_db[1][i]
                                + self.placement_gain_db[2][i]
                                + self.placement_gain_db[3][i]
                                + self.placement_gain_db[4][i]);
                    bin.gr_db = -net_gain_db;
                    bin.gain = 10.0f64.powf(net_gain_db.clamp(-36.0, 36.0) / 20.0);
                    bin.settled_gr_db += (bin.gr_db - bin.settled_gr_db) * settled_coeff;
                }
            }
        }

        // Apply gains; delta morphs processed ↔ removed difference.
        let delta = self.params.delta.clamp(0.0, 1.0);
        if self.regions.is_empty() {
            for spec_ch in &mut self.spec {
                for (slot, bin) in spec_ch.iter_mut().zip(&self.bins) {
                    *slot *= bin.gain.mul_add(1.0 - delta, (1.0 - bin.gain) * delta);
                }
            }
        } else {
            let [spec_l, spec_r] = &mut self.spec;
            let g_st = &self.placement_gain_db[0];
            let g_l = &self.placement_gain_db[1];
            let g_r = &self.placement_gain_db[2];
            let g_m = &self.placement_gain_db[3];
            let g_s = &self.placement_gain_db[4];
            for i in 0..bins {
                let in_l = spec_l[i];
                let in_r = spec_r[i];
                let gl = 10.0f64.powf((g_st[i] + g_l[i]).clamp(-36.0, 36.0) / 20.0);
                let gr = 10.0f64.powf((g_st[i] + g_r[i]).clamp(-36.0, 36.0) / 20.0);
                let (mut proc_l, mut proc_r) = (in_l * gl, in_r * gr);
                if g_m[i].abs() > 1.0e-9 || g_s[i].abs() > 1.0e-9 {
                    let gm = 10.0f64.powf(g_m[i].clamp(-36.0, 36.0) / 20.0);
                    let gs = 10.0f64.powf(g_s[i].clamp(-36.0, 36.0) / 20.0);
                    let m = 0.5 * (proc_l + proc_r) * gm;
                    let s = 0.5 * (proc_l - proc_r) * gs;
                    proc_l = m + s;
                    proc_r = m - s;
                }
                if delta > 0.0 {
                    spec_l[i] = proc_l * (1.0 - delta) + (in_l - proc_l) * delta;
                    spec_r[i] = proc_r * (1.0 - delta) + (in_r - proc_r) * delta;
                } else {
                    spec_l[i] = proc_l;
                    spec_r[i] = proc_r;
                }
            }
        }

        let norm = 1.0 / (num::count_to_f64(self.block) * 1.5);
        let (hop, block) = (self.hop, self.block);
        let mask = self.out_mask;
        let cap = self.out_ring[0].len();
        for (ch, (spec_ch, ola)) in self.spec.iter_mut().zip(self.ola.iter_mut()).enumerate() {
            let _ = self.ifft.process_with_scratch(spec_ch, &mut self.frame, &mut self.ifft_scratch);
            // Overlap-add with synthesis window; Hann² at 75% overlap
            // sums to 1.5·block, folded into the normalization.
            for (slot, (x, w)) in ola.iter_mut().zip(self.frame.iter().zip(&self.window)) {
                *slot += x * w * norm;
            }
            // Emit one hop of finished samples into O(1) ring buffer.
            let mut w = self.out_write;
            let ring = &mut self.out_ring[ch];
            for &sample in ola.iter().take(hop) {
                ring[w] = sample;
                w = (w + 1) & mask;
            }
            ola.copy_within(hop.., 0);
            if let Some(tail) = ola.get_mut(block.saturating_sub(hop)..block) {
                tail.fill(0.0);
            }
        }
        self.out_write = (self.out_write + hop) & mask;
        self.out_len = self.out_len.saturating_add(hop).min(cap);
        self.primed = true;
    }

    pub fn reset(&mut self) {
        for buf in &mut self.in_buf {
            buf.fill(0.0);
        }
        for buf in &mut self.key_in_buf {
            buf.fill(0.0);
        }
        for ola in &mut self.ola {
            ola.fill(0.0);
        }
        for ring in &mut self.out_ring {
            ring.fill(0.0);
        }
        self.out_read = 0;
        self.out_write = 0;
        self.out_len = 0;
        self.key_active = false;
        // Start a new stream with silent history. The first real sample then
        // participates in all four Hann windows, including their nonzero peaks.
        self.fill = self.block.saturating_sub(self.hop);
        self.preroll = self.fill;
        for bin in &mut self.bins {
            *bin = Bin {
                log2_hz: bin.log2_hz,
                ..Bin::SILENT
            };
        }
        for gr in &mut self.region_gr_db {
            gr.fill(0.0);
        }
        self.region_programme_db.fill(auto::FLOOR_DB);
        for pg in &mut self.placement_gain_db {
            pg.fill(0.0);
        }
        self.region_target.fill(0.0);
        self.region_reduction_db.fill(0.0);
        self.scratch_db.fill(0.0);
        self.primed = false;
        self.switch = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48000.0;

    #[test]
    fn overlapping_keyed_regions_cut_left_and_expand_right_independently() {
        let mut engine = SpectralEngine::new(SR, 1024);
        let left = SpectralRegion {
            placement: crate::Placement::Left,
            freq_hz: 1500.0,
            external_key: true,
            max_depth_db: 9.0,
            threshold_db: -32.0,
            auto: false,
            ..Default::default()
        };
        engine.set_regions(&[
            left,
            SpectralRegion {
                placement: crate::Placement::Right,
                expand: true,
                ..left
            },
        ]);
        for key in [0.0, 1.0] {
            engine.reset();
            let mut power = [0.0; 2];
            for i in 0..8192 {
                let x = (core::f64::consts::TAU * f64::from(i) / 32.0).sin();
                let (l, r) = engine.tick_keyed(x, x, Some((key * x, key * x)));
                if i >= 4096 {
                    power[0] += l * l;
                    power[1] += r * r;
                }
            }
            if key == 0.0 {
                assert!((power[0] - 2048.0).abs() < 0.01 && (power[1] - power[0]).abs() < 0.01);
            } else {
                assert!(power[0] < 512.0 && power[1] > 8192.0, "{power:?}");
            }
        }
    }

    #[test]
    fn each_region_uses_its_own_attack() {
        let mut engine = SpectralEngine::new(SR, 1024);
        let fast = SpectralRegion {
            freq_hz: 1500.0,
            max_depth_db: 6.0,
            auto: false,
            attack_ms: 1.0,
            ..Default::default()
        };
        engine.set_regions(&[fast, SpectralRegion { attack_ms: 500.0, ..fast }]);
        for i in 0..1024 {
            let x = (core::f64::consts::TAU * f64::from(i) / 32.0).sin();
            engine.tick(x, x);
        }
        assert!(engine.region_reduction_db(0) > 20.0 * engine.region_reduction_db(1));
    }

    /// Deterministic noise.
    fn noise(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (num::u64_to_f64(*seed >> 33) / num::u64_to_f64(1_u64 << 31)) - 1.0
    }

    /// Band energy of a buffer via Goertzel-ish correlation.
    fn tone_energy(buf: &[f64], freq: f64) -> f64 {
        let mut re = 0.0;
        let mut im = 0.0;
        for (i, &x) in buf.iter().enumerate() {
            let ph = core::f64::consts::TAU * freq * num::count_to_f64(i) / SR;
            re += x * ph.cos();
            im += x * ph.sin();
        }
        (re * re + im * im) / num::count_to_f64(buf.len())
    }

    /// A bell's reduction is symmetric in log-frequency and fades away from
    /// the band. A linear `u` (6d1b1af) made everything above the band read
    /// as full depth, so a 2 kHz spectral bell cut 6 kHz by 17 dB.
    #[test]
    fn a_bell_region_is_symmetric_and_falls_off() {
        let r = SpectralRegion {
            freq_hz: 2_000.0,
            q: 1.0,
            shape: SpectralShape::Bell,
            max_depth_db: -24.0,
            threshold_db: 0.0,
            auto: true,
            density: 1.0,
            tilt: false,
            ..SpectralRegion::default()
        };
        assert!((region_envelope(&r, 2_000.0) - 1.0).abs() < 1e-9);
        for ratio in [1.5, 3.0, 8.0] {
            let above = region_envelope(&r, 2_000.0 * ratio);
            let below = region_envelope(&r, 2_000.0 / ratio);
            assert!((above - below).abs() < 1e-9, "x{ratio}: {above} vs {below}");
        }
        assert!(region_envelope(&r, 16_000.0) < 0.1);
    }

    /// Two tones under one Auto shelf, the second 40 dB softer: how much each
    /// comes down, in dB.
    fn shelf_takes(loud: f64, soft: f64) -> [f64; 2] {
        let mut engine = SpectralEngine::new(SR, 1024);
        engine.set_regions(&[SpectralRegion {
            freq_hz: 2000.0,
            q: 0.4,
            shape: SpectralShape::HighShelf,
            max_depth_db: 12.0,
            tilt: false,
            ..SpectralRegion::default()
        }]);
        let tone = |hz: f64, i: usize| (core::f64::consts::TAU * hz * num::count_to_f64(i) / SR).sin();
        let input: Vec<f64> = (0..96_000).map(|i| loud * tone(4500.0, i) + soft * tone(12_000.0, i)).collect();
        let output: Vec<f64> = input.iter().map(|&x| engine.tick(x, x).0).collect();
        [4500.0, 12_000.0].map(|hz| 10.0 * (tone_energy(&input[48_000..], hz) / tone_energy(&output[48_000..], hz)).log10())
    }

    /// An Auto band turns down what stands out of the programme and leaves
    /// what is quiet alone. With a threshold per bin, the soft tone came down
    /// as far as the loud one.
    #[test]
    fn an_auto_band_leaves_the_quiet_part_of_its_range_alone() {
        let [loud, soft] = shelf_takes(0.3, 0.003);
        assert!(loud > 3.0, "the loud tone came down {loud:.2} dB");
        assert!(soft < 0.3, "the soft tone came down {soft:.2} dB");
    }

    /// It follows the programme: played 20 dB softer, the same reduction. And
    /// it stops at its floor: a tail isn't turned down.
    #[test]
    fn an_auto_band_follows_the_programme_down_to_its_floor() {
        let ([here, _], [softer, _], [tail, _]) = (shelf_takes(0.3, 0.003), shelf_takes(0.03, 0.0003), shelf_takes(0.0001, 0.000_001));
        assert!((here - softer).abs() < 0.1, "{here:.2} dB, and {softer:.2} played softer");
        assert!(tail < 0.3, "a tail came down {tail:.2} dB");
    }

    /// Between hits the programme is still the hits': what rings on quietly
    /// isn't taken for the programme and turned down.
    #[test]
    fn the_programme_outlasts_the_gap_between_two_hits() {
        let fall = auto::FALL_DB_PER_S / 100.0;
        let mut programme = auto::programme(auto::FLOOR_DB, -20.0, 1.0, fall);
        assert_eq!(programme, -20.0);
        for _ in 0..100 {
            programme = auto::programme(programme, -50.0, 1.0, fall);
        }
        assert!((programme + 20.0 + auto::FALL_DB_PER_S).abs() < 1e-9);
        assert_eq!(auto::programme(programme, -10.0, 1.0, fall), -10.0);
    }

    #[test]
    fn suppresses_a_resonance_but_not_the_bed() {
        let mut e = SpectralEngine::new(SR, 1024);
        e.params.amount = 1.0;
        e.params.threshold_db = 3.0;
        e.params.attack_ms = 1.0;
        e.update(SR);
        let n = 96_000;
        let mut seed = 7u64;
        let mut out = vec![0.0; n];
        let mut inp = vec![0.0; n];
        for i in 0..n {
            // Noise bed at low level + screaming 2 kHz resonance.
            let x = 0.02f64.mul_add(
                noise(&mut seed),
                0.5 * (core::f64::consts::TAU * 2000.0 * num::count_to_f64(i) / SR).sin(),
            );
            inp[i] = x;
            let (l, _) = e.tick(x, x);
            out[i] = l;
        }
        let late_in = &inp[n / 2..];
        let late_out = &out[n / 2..];
        let res_in = tone_energy(late_in, 2000.0);
        let res_out = tone_energy(late_out, 2000.0);
        let red_db = 10.0 * (res_out / res_in).log10();
        assert!(red_db < -6.0, "resonance should be pulled down: {red_db:.1} dB");
    }

    #[test]
    fn amount_zero_is_transparent() {
        let mut e = SpectralEngine::new(SR, 1024);
        e.params.amount = 0.0;
        e.update(SR);
        let n = 48_000;
        let lat = e.latency();
        let mut seed = 3u64;
        let mut inp = vec![0.0; n];
        let mut out = vec![0.0; n];
        for i in 0..n {
            let x = 0.3 * noise(&mut seed);
            inp[i] = x;
            let (l, _) = e.tick(x, x);
            out[i] = l;
        }
        // Compare aligned by latency, skip warmup.
        let mut err = 0.0;
        let mut sig = 0.0;
        for i in 8000..(n - lat) {
            let d = out[i + lat] - inp[i];
            err += d * d;
            sig += inp[i] * inp[i];
        }
        let err_db = 10.0 * (err / sig).log10();
        assert!(err_db < -30.0, "amount 0 should be near-null: {err_db:.1} dB");
    }

    #[test]
    fn delta_isolates_the_removed_part() {
        // suppressed + isolated must reconstruct the processed-off
        // signal: out(δ=0) + out(δ=1) = passthrough (per-frame linear).
        let run = |delta: f64| -> Vec<f64> {
            let mut e = SpectralEngine::new(SR, 1024);
            e.params.amount = 1.0;
            e.params.delta = delta;
            e.params.attack_ms = 1.0;
            e.update(SR);
            let mut seed = 11u64;
            let n = 48_000;
            let mut out = vec![0.0; n];
            for (i, slot) in out.iter_mut().enumerate().take(n) {
                let phase = core::f64::consts::TAU * 3000.0 * num::count_to_f64(i) / SR;
                let x = 0.02f64.mul_add(noise(&mut seed), 0.4 * phase.sin());
                let (l, _) = e.tick(x, x);
                *slot = l;
            }
            out
        };
        let kept = run(0.0);
        let removed = run(1.0);
        // The removed part must carry the resonance far more than the
        // kept part carries it.
        let res_kept = tone_energy(&kept[24_000..], 3000.0);
        let res_removed = tone_energy(&removed[24_000..], 3000.0);
        assert!(
            res_removed > res_kept * 2.0,
            "delta output should isolate the resonance: kept={res_kept:.5} removed={res_removed:.5}"
        );
    }
}
