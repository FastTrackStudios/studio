//! One dynamic EQ band: SVF filter + side-chain detector +
//! base/target gain crossfade.
//!
//! `gain_db(t) = base + d(t)·(target − base)` — the detector drive
//! `d ∈ [0,1]` breathes the band between its two drawn curves.
//! `target − base` is the Pro-Q-style bipolar "dynamic range".

use super::detector::Detector;

/// The band's Q as the state-variable filter wants it.
///
/// The static designs read Q on Pro-Q's convention, where a displayed 1.0 is
/// Butterworth — filter Q of `1/sqrt(2)`. The SVF takes the filter Q directly,
/// so handing it the displayed value builds a band about 1.4x too narrow.
/// Measured against the plugin with a band pinned at full range: at half an
/// octave off centre Pro-Q was at -5.69 dB and this filter at -3.96, while
/// both agreed exactly at the centre — the signature of a width error rather
/// than a gain one, and one that only shows on a frequency sweep because a
/// level sweep sits at the centre where the two agree.
///
/// **A shelf needs the square root of it.** The two topologies read a shelf's
/// Q differently, and a single scalar only lines them up at Q 1: at 0.05 the
/// SVF sat near the midpoint across the whole band where the cascade completed
/// its transition, and at 4 it overshot about twice as far. Fitting the SVF
/// against the static design — which already matches the plugin — over a
/// nine-to-one span of Q gives `0.707 * sqrt(q)` to within 6%, and holds the
/// worst error under a quarter of a decibel. **109 of the 527 dynamic bands
/// in the factory library sit outside Q 0.3..3**, so the extremes are not a
/// corner case.
#[inline]
fn svf_q(display_q: f64, shape: DynShape) -> f64 {
    let q = display_q.max(1.0e-6);
    match shape {
        DynShape::Bell => q * std::f64::consts::FRAC_1_SQRT_2,
        DynShape::LowShelf | DynShape::HighShelf => q.sqrt() * std::f64::consts::FRAC_1_SQRT_2,
    }
}
use super::svf::{Svf, SvfShape};
use crate::runtime::band::Placement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynShape {
    Bell,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideMode {
    /// Trigger on the band's own frequency region (bandpass at the
    /// band's freq/Q) — Pro-Q "Band" / ZL "Side Link".
    BandLinked,
    /// Trigger on a custom range set by `side_lo_hz..side_hi_hz`.
    Free,
    /// Trigger on the unfiltered side signal.
    Wide,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynBandParams {
    pub shape: DynShape,
    pub freq_hz: f64,
    pub q: f64,
    /// Static (base) gain in dB.
    pub base_gain_db: f64,
    /// Dynamic range in dB: target = base + range. Negative =
    /// compress-when-loud, positive = expand-when-loud.
    pub range_db: f64,
    pub side_mode: SideMode,
    pub side_lo_hz: f64,
    pub side_hi_hz: f64,
    /// Which part of the stereo image the band (and its detector)
    /// works on — Mid lets you duck just the center, Side just the
    /// width, etc.
    pub placement: Placement,
    pub enabled: bool,
    /// Run the detector and report a gain, but leave the audio alone.
    ///
    /// For the shapes the SVF cannot build — Pro-Q's Flat Tilt is the one the
    /// factory library uses, 15 bands of it — the dynamics are applied by
    /// modulating the *static* design's gain instead. The band still needs a
    /// detector, side filter and ballistics; it just must not filter twice.
    pub modulate_only: bool,
    /// The detector hears `side` — an external key — whatever the band's
    /// placement. Off, a Left/Right/Mid/Side band listens to its own part of
    /// the image.
    pub keyed: bool,
}

impl Default for DynBandParams {
    fn default() -> Self {
        Self {
            shape: DynShape::Bell,
            freq_hz: 1000.0,
            q: 1.0,
            base_gain_db: 0.0,
            range_db: 0.0,
            side_mode: SideMode::BandLinked,
            side_lo_hz: 20.0,
            side_hi_hz: 20000.0,
            placement: Placement::Stereo,
            enabled: true,
            modulate_only: false,
            keyed: false,
        }
    }
}

/// Per-sample dB smoothing time for the applied gain (declicks the
/// detector edges without adding another follower stage).
const GAIN_SMOOTH_MS: f64 = 2.0;

/// How much wider than the band itself the band-linked detector listens.
///
/// Fitted against the plugin's effective noise bandwidth over Q 0.2 to 8 (the
/// table in [`DynBand::update`]), on the worst error across the whole sweep:
///
/// ```text
///   width    Q 0.2   0.5      1      2      4      8
///     2.0    -1.31  -2.93  -3.22  -2.83  -1.19   0.41
///     3.0     0.76  -1.20  -1.71  -1.57  -0.53   0.63
///     4.2     0.86  +0.1x  -0.4x  -0.4x   0.3x   0.9x   <- chosen
///     5.0     0.86   0.94   0.37   0.17   0.84   1.22
/// ```
///
/// One would make the trigger region exactly the band's own -3 dB width; the
/// plugin listens four times wider than that.
const SIDE_WIDTH: f64 = 4.2;

#[derive(Debug, Clone)]
pub struct DynBand {
    render: block::Render,
    pub params: DynBandParams,
    pub detector: Detector,
    filter: Svf,
    /// Linked adaptive bells use a unity-peak bandpass at the band Q.
    side_bp: Svf,
    side_hp: Svf,
    side_lp: Svf,
    /// Second pair, cascaded — the trigger region is fourth-order.
    ///
    /// A single Butterworth pair's skirts overlap once the band is narrow, so
    /// its effective noise bandwidth stops shrinking: measured, ours floored
    /// at -15.4 dB from Q 4 upward while the plugin kept going to -17.3 at
    /// Q 8. Doubling the order pulls the skirts in and lets the region follow
    /// the band.
    side_hp2: Svf,
    side_lp2: Svf,
    /// Undoes the side filter's own loss at the frequency it is watching.
    side_makeup: f64,
    applied_gain_db: f64,
    gain_smooth_coeff: f64,
    /// How much of its filter is heard, 0 (none) to 1, on its way there
    /// while it is switched: the static band's ~5 ms, so a switch never
    /// clicks ([`Self::tick_switching`]).
    presence: f64,
    presence_coeff: f64,
    sample_rate: f64,
}

mod block;

impl DynBand {
    pub(crate) fn process_block(&mut self, l: &mut [f64], r: &mut [f64], side: &[f64], difference: &[f64]) {
        // SAFETY: only select() can install the function, after CPU detection.
        unsafe { (self.render)(self, l, r, side, difference) }
    }

    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let mut b = Self {
            params: DynBandParams::default(),
            detector: Detector::new(sample_rate),
            render: block::select(),
            filter: Svf::new(sample_rate),
            side_bp: Svf::new(sample_rate),
            side_hp: Svf::new(sample_rate),
            side_lp: Svf::new(sample_rate),
            side_hp2: Svf::new(sample_rate),
            side_lp2: Svf::new(sample_rate),
            side_makeup: 1.0,
            applied_gain_db: 0.0,
            gain_smooth_coeff: 0.0,
            presence: 1.0,
            presence_coeff: 0.0,
            sample_rate,
        };
        b.update(sample_rate);
        b
    }

    /// Recompute filters + coefficients after parameter changes.
    /// Never call per sample.
    pub fn update(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.presence_coeff = crate::runtime::band::bypass_coeff(sample_rate);
        // The detector's span is the band's range, so the drive it reports is
        // decibels over threshold rather than a fraction of a fixed window —
        // see `DetectorParams::span_db`. Without this the curve's slope grows
        // with the range and a deep band races to its cap.
        let range = self.params.range_db.abs().max(0.5);
        self.detector.params.span_db = range;
        // The knee widens with the range, which is what the plugin does. Read
        // off two measured curves: at its threshold a -12 dB band sits at
        // -1.33 dB and a -24 dB band at -3.85, and a quadratic knee of
        // `range / 2` puts them at -1.5 and -3.0 — where a fixed knee has the
        // deep band arriving far too late and the shallow one too early.
        // Automatic thresholds move with the crest. A broader knee avoids
        // switching off abruptly on the trailing edge of a quiet hit.
        let adaptive = self.detector.params.auto && self.detector.params.adaptive;
        self.detector.params.knee_db = if adaptive { (0.7 * range).max(2.5) } else { 0.5 * range };
        // Pure (calibrated) RMS, not a peak blend.
        //
        // A band-limited detector's whole job is to report the energy in its
        // own slice of the spectrum, and RMS is the only estimator that scales
        // with bandwidth the way energy does. Blending in an instantaneous
        // peak breaks that: measured against the plugin, widening a band from
        // Q 4 to Q 0.5 raised Pro-Q's detected level by ~7 dB — close to the
        // 9 dB the eightfold bandwidth implies — while the blend moved ours by
        // 1.5. A sine is unaffected either way, since the calibration puts
        // RMS at the peak, which is why the tone curves matched while the
        // noise curves did not.
        self.detector.params.rms_mix = 1.0;
        let smooth_ms = if adaptive { 1.0 } else { GAIN_SMOOTH_MS };
        self.gain_smooth_coeff = 1.0 - (-1.0 / (smooth_ms * 0.001 * sample_rate)).exp();
        let shape = match self.params.shape {
            DynShape::Bell => SvfShape::Bell,
            DynShape::LowShelf => SvfShape::LowShelf,
            DynShape::HighShelf => SvfShape::HighShelf,
        };
        self.filter.set_sample_rate(sample_rate);
        self.filter.set(
            shape,
            self.params.freq_hz,
            svf_q(self.params.q, self.params.shape),
            self.applied_gain_db,
        );
        self.side_bp.set_sample_rate(sample_rate);
        // A broad bell needs a more selective trigger to keep adjacent
        // transients out of its crest estimate. Narrow bells already
        // isolate a resonance and can use most of their bandwidth.
        // A modulated cascade uses this bell as a proxy for a
        // different shape (e.g. tilt), so it listens a little wider.
        let bandwidth = if self.params.modulate_only {
            1.15
        } else {
            let width = (2.0 / range).clamp(0.6, 1.0);
            (width * self.params.q.max(0.0).sqrt()).clamp(0.45, 0.9)
        };
        self.side_bp.set(
            SvfShape::Bandpass,
            self.params.freq_hz,
            svf_q(self.params.q, DynShape::Bell) / bandwidth,
            0.0,
        );
        // Band-linked trigger: bandpass-ish selectivity via a bell-Q
        // pair of cut filters is overkill — a resonant band-limited
        // path from HP+LP at the band edges tracks Pro-Q's "band
        // limited according to the band's frequency range".
        let (lo, hi) = match self.params.side_mode {
            SideMode::BandLinked => {
                // The detector's width, measured rather than assumed.
                //
                // A tone at the band's centre and broadband noise at the same
                // RMS differ only in spectrum, so the gap between the levels
                // at which each takes the band to half its range **is** the
                // detector's effective noise bandwidth. Read off both engines
                // (`eq_detector_probe`), with the old arithmetic placement at
                // the band's own Q:
                //
                // ```text
                //     Q     0.2    0.5      1      2      4      8
                //  Pro-Q   -4.5   -6.9   -9.4  -12.2  -15.3  -17.3
                //   ours   -9.5  -11.8  -13.5  -15.0  -15.4  -15.4
                // ```
                //
                // Two errors in that. Ours was far too narrow everywhere below
                // Q 4 — five decibels of missing noise energy at Q 0.2 — and
                // it stopped narrowing at all above Q 4, because the edges
                // were placed **arithmetically**: `f ± bw/2` puts the lower
                // edge below zero at low Q (it was clamped to 10 Hz) and
                // collapses the pair onto the centre at high Q, where the two
                // Butterworth skirts then overlap into one wide response.
                //
                // Placed geometrically the pair is symmetric on a log axis at
                // every Q, which is what a constant-Q trigger region is.
                let qq = svf_q(self.params.q, DynShape::Bell).max(0.02);
                let width = if self.detector.params.adaptive { 1.4 } else { SIDE_WIDTH };
                let alpha = width / (2.0 * qq);
                let ratio = (1.0 + alpha * alpha).sqrt() + alpha;
                match self.params.shape {
                    // A shelf listens to everything it shelves, not to a band
                    // around its corner. Measured with a 1 kHz high shelf on a
                    // -12 dB range and a fixed threshold, swept with a tone:
                    //
                    // ```text
                    //      Hz    500    1000    2000    4000    8000   16000
                    //   Pro-Q  -0.90   -6.00  -11.10  -11.94  -12.00  -12.00
                    //   banded -0.89   -6.00  -11.12  -11.94  -10.98   -0.34
                    // ```
                    //
                    // A tone four octaves above the corner drives the plugin's
                    // band to its cap and left ours untouched. It matters most
                    // where the corner is far out of the way: on "Drumbus -
                    // Mud Control and Magic" a 20 Hz high shelf with an 8 dB
                    // range applied 7.7 dB in the plugin and 2.1 here, because
                    // a band around 20 Hz hears almost nothing.
                    DynShape::HighShelf => ((self.params.freq_hz / ratio).max(10.0), sample_rate * 0.45),
                    DynShape::LowShelf => (10.0, (self.params.freq_hz * ratio).min(sample_rate * 0.45)),
                    DynShape::Bell => (
                        (self.params.freq_hz / ratio).max(10.0),
                        (self.params.freq_hz * ratio).min(sample_rate * 0.45),
                    ),
                }
            }
            SideMode::Free => (self.params.side_lo_hz, self.params.side_hi_hz),
            SideMode::Wide => (0.0, 0.0),
        };
        self.side_hp2.set_sample_rate(sample_rate);
        self.side_lp2.set_sample_rate(sample_rate);
        if lo > 0.0 {
            self.side_hp.set(SvfShape::Highpass, lo, 0.707, 0.0);
            self.side_lp.set(SvfShape::Lowpass, hi, 0.707, 0.0);
            self.side_hp2.set(SvfShape::Highpass, lo, 0.707, 0.0);
            self.side_lp2.set(SvfShape::Lowpass, hi, 0.707, 0.0);
            // The side filter attenuates the very thing it is listening for.
            // A band-linked detector at freq/Q brackets the band with a
            // Butterworth pair whose skirts are already ~1 dB down at the
            // centre, so a tone sitting exactly on the band reads quieter than
            // it is and the threshold triggers late. Undo that at the watched
            // frequency, so the number on the threshold means the level of the
            // thing being watched.
            let watch = match self.params.side_mode {
                SideMode::Free => (lo * hi).sqrt(),
                _ => self.params.freq_hz,
            };
            // Second-order Butterworth magnitudes at `watch`.
            let highpass_ratio = watch / lo.max(1.0);
            let lowpass_ratio = watch / hi.max(1.0);
            let hp = highpass_ratio * highpass_ratio / (1.0 + highpass_ratio.powi(4)).sqrt();
            let lp = 1.0 / (1.0 + lowpass_ratio.powi(4)).sqrt();
            // Squared, because each shape is applied twice.
            self.side_makeup = 1.0 / (hp * hp * lp * lp).max(1.0e-4);
        } else {
            self.side_makeup = 1.0;
        }
        // A linked bell already integrates energy in its bandpass.
        // Shallow ranges follow short peaks. Deeper moves need a longer
        // window to avoid gain ripple. Cascades and free keys keep 2 ms.
        let direct = self.params.shape == DynShape::Bell && !self.params.modulate_only && self.params.side_mode == SideMode::BandLinked;
        let window_ms = if direct { (range / 8.0).clamp(0.25, 1.5) } else { 2.0 };
        self.detector.update_with_window(sample_rate, window_ms);
    }

    /// Current live gain in dB (for metering / the yellow bar).
    #[must_use]
    pub const fn live_gain_db(&self) -> f64 {
        self.applied_gain_db
    }

    /// Process one stereo sample in place. `side` is the external
    /// side-chain sample (mono); pass the input's mono sum when no
    /// external side-chain is routed.
    /// Advance the detector and the applied gain without touching the audio.
    ///
    /// The gain lands in [`Self::live_gain_db`], which is what a
    /// `modulate_only` band's owner reads to drive its static design.
    #[inline]
    pub fn observe(&mut self, left: f64, right: f64, side: f64) {
        let d = self.drive(left, right, side, 0.5 * (left - right));
        let target = self.params.base_gain_db + d * self.params.range_db;
        self.applied_gain_db += (target - self.applied_gain_db) * self.gain_smooth_coeff;
    }

    #[inline]
    pub fn tick(&mut self, left: &mut f64, right: &mut f64, side: f64) {
        self.tick_linked(left, right, side, 0.5 * (*left - *right));
    }

    #[inline(always)]
    pub(crate) fn tick_linked(&mut self, left: &mut f64, right: &mut f64, side: f64, difference: f64) {
        if !self.params.enabled {
            return;
        }
        if self.params.modulate_only {
            self.observe(*left, *right, side);
            return;
        }
        let d = self.drive(*left, *right, side, difference);
        self.apply(left, right, d, false);
    }

    /// Whether it filters the sound, once any switch has landed.
    const fn filters(&self) -> bool {
        self.params.enabled && !self.params.modulate_only
    }

    /// Whether it is partway between heard and not: it wants
    /// [`tick_switching`](Self::tick_switching) until it lands.
    pub(crate) const fn is_switching(&self) -> bool {
        let landed = if self.filters() { 1.0 } else { 0.0 };
        self.presence.to_bits() != f64::to_bits(landed)
    }

    /// Land any switch at once: what is loaded starts as it is set.
    pub(crate) const fn snap_switch(&mut self) {
        self.presence = if self.filters() { 1.0 } else { 0.0 };
    }

    /// [`tick_linked`](Self::tick_linked) while it is being switched on or
    /// off: its filter fades in, or out at the gain it had. Once out, the
    /// sound its filters held is dropped, so it can't be heard when the band
    /// comes back; what its detector has learned stays.
    pub(crate) fn tick_switching(&mut self, left: &mut f64, right: &mut f64, side: f64, difference: f64) {
        let (dry_left, dry_right) = (*left, *right);
        let landing = if self.filters() {
            self.tick_linked(left, right, side, difference);
            1.0
        } else {
            self.filter_sample(left, right);
            0.0
        };
        self.presence += (landing - self.presence) * self.presence_coeff;
        if (landing - self.presence).abs() < 1.0e-4 {
            self.presence = landing;
        }
        *left = self.presence.mul_add(*left - dry_left, dry_left);
        *right = self.presence.mul_add(*right - dry_right, dry_right);
        if self.presence == 0.0 {
            self.filter.reset();
            // A band that only modulates is still listening through these.
            if !self.params.enabled {
                self.reset_side();
            }
        }
    }

    #[inline(always)]
    fn drive(&mut self, left: f64, right: f64, side: f64, difference: f64) -> f64 {
        let component = match self.params.placement {
            _ if self.params.keyed => side,
            Placement::Stereo => side,
            Placement::Left => left,
            Placement::Right => right,
            Placement::Mid => 0.5 * (left + right),
            Placement::Side => 0.5 * (left - right),
        };
        let level = if self.params.side_mode == SideMode::Wide {
            side
        } else {
            let mid = self.filtered(0, component);
            if self.detector.params.adaptive && self.params.placement == Placement::Stereo && !self.params.keyed {
                // Reconstruct L/R after filtering. Link the larger RMS
                // envelope so a hard pan does not lose 3 dB.
                let lateral = self.filtered(1, difference);
                return self.detector.tick_pair(mid + lateral, mid - lateral, side);
            } else {
                mid
            }
        };
        self.detector.tick(level, side)
    }

    #[inline(always)]
    fn filtered(&mut self, channel: usize, x: f64) -> f64 {
        if self.detector.params.adaptive && self.params.shape == DynShape::Bell && self.params.side_mode == SideMode::BandLinked {
            return self.side_bp.tick(channel, x);
        }
        let hp = self.side_hp2.tick(channel, self.side_hp.tick(channel, x));
        self.side_lp2.tick(channel, self.side_lp.tick(channel, hp)) * self.side_makeup
    }

    /// Process one stereo sample in place at drive `drive` (0..1) given by
    /// the caller instead of the detector: a band keyed by events it knows
    /// (a drum's placed hits), whose envelope is the caller's. The detector
    /// is left where it was.
    #[inline]
    pub fn tick_driven(&mut self, left: &mut f64, right: &mut f64, drive: f64) {
        if !self.params.enabled {
            return;
        }
        let d = drive.clamp(0.0, 1.0);
        if self.params.modulate_only {
            let target = self.params.base_gain_db + d * self.params.range_db;
            self.applied_gain_db += (target - self.applied_gain_db) * self.gain_smooth_coeff;
            return;
        }
        self.apply(left, right, d, true);
    }

    /// The base → target crossfade at drive `d`, smoothed, and the band's
    /// filter run over the sample. With `snap`, a gain within a millionth
    /// of a decibel of its target lands on it, so a driven band at rest is
    /// exactly its base (a null at 0 dB) rather than approaching it forever.
    #[inline(always)]
    fn apply(&mut self, left: &mut f64, right: &mut f64, d: f64, snap: bool) {
        // Base → target crossfade, smoothed, cheap gain-only retune.
        let target = self.params.base_gain_db + d * self.params.range_db;
        self.applied_gain_db += (target - self.applied_gain_db) * self.gain_smooth_coeff;
        if snap && (target - self.applied_gain_db).abs() < 1.0e-6 {
            self.applied_gain_db = target;
        }
        self.filter.set_gain_db(self.applied_gain_db);
        self.filter_sample(left, right);
    }

    /// Its filter as it stands, on the part of the image it works on.
    #[inline(always)]
    fn filter_sample(&mut self, left: &mut f64, right: &mut f64) {
        match self.params.placement {
            Placement::Stereo => {
                *left = self.filter.tick(0, *left);
                *right = self.filter.tick(1, *right);
            }
            Placement::Left => *left = self.filter.tick(0, *left),
            Placement::Right => *right = self.filter.tick(1, *right),
            Placement::Mid => {
                let m = 0.5 * (*left + *right);
                let s = 0.5 * (*left - *right);
                let m = self.filter.tick(0, m);
                *left = m + s;
                *right = m - s;
            }
            Placement::Side => {
                let m = 0.5 * (*left + *right);
                let s = 0.5 * (*left - *right);
                let s = self.filter.tick(0, s);
                *left = m + s;
                *right = m - s;
            }
        }
    }

    pub const fn reset(&mut self) {
        self.filter.reset();
        self.reset_side();
        self.detector.reset();
        self.applied_gain_db = self.params.base_gain_db;
        self.snap_switch();
    }

    const fn reset_side(&mut self) {
        self.side_bp.reset();
        self.side_hp.reset();
        self.side_lp.reset();
        self.side_hp2.reset();
        self.side_lp2.reset();
    }
}

#[cfg(test)]
mod driven_tests {
    use super::*;

    fn sine(n: usize, hz: f64, sr: f64) -> impl Iterator<Item = f64> {
        (0..n).map(move |i| (core::f64::consts::TAU * hz * dsp_core::num::count_to_f64(i) / sr).sin() * 0.5)
    }

    #[test]
    fn linked_auto_detects_equal_power_with_either_stereo_polarity() {
        let mut band = DynBand::new(48_000.0);
        band.params.range_db = 14.0;
        band.params.freq_hz = 600.0;
        band.detector.params.auto = true;
        band.detector.params.adaptive = true;
        band.detector.params.threshold_db = 0.0;
        band.update(48_000.0);
        let mut inverted = band.clone();
        let mut left = band.clone();
        let mut right = band.clone();
        for sample in sine(48_000, 600.0, 48_000.0) {
            band.observe(sample, sample, sample);
            inverted.observe(sample, -sample, 0.0);
            left.observe(sample, 0.0, sample * 0.5);
            right.observe(0.0, sample, sample * 0.5);
            for other in [&left, &right, &inverted] {
                assert!((band.live_gain_db() - other.live_gain_db()).abs() < 1e-9);
            }
        }
        assert!(band.live_gain_db() > 1.0);
    }

    /// Driven at zero, a band at 0 dB base is a null; driven at one, it sits
    /// at its range; let go, it returns to an exact null.
    #[test]
    fn a_driven_band_is_its_base_at_rest_and_its_range_when_driven() {
        let sr = 48_000.0;
        let mut b = DynBand::new(sr);
        b.params.freq_hz = 1000.0;
        b.params.q = 1.0;
        b.params.range_db = -6.0;
        b.update(sr);
        b.reset();
        let peak = |b: &mut DynBand, d: f64, n: usize| -> (f64, f64) {
            let mut max = 0.0_f64;
            let mut err = 0.0_f64;
            for (i, x) in sine(n, 1000.0, sr).enumerate() {
                let (mut l, mut r) = (x, x);
                b.tick_driven(&mut l, &mut r, d);
                if i > n / 2 {
                    max = max.max(l.abs());
                    err = err.max((l - x).abs());
                }
            }
            (max, err)
        };
        let (_, err) = peak(&mut b, 0.0, 4800);
        assert!(err == 0.0, "at rest it is a null: {err}");
        let (max, _) = peak(&mut b, 1.0, 9600);
        let db = 20.0 * (max / 0.5).log10();
        assert!((db + 6.0).abs() < 0.3, "driven: {db} dB");
        let _ = peak(&mut b, 0.0, 48_000);
        assert!(b.live_gain_db() == 0.0, "back on its base: {}", b.live_gain_db());
        // Its filter state has rung out once the gain is home.
        let (_, err) = peak(&mut b, 0.0, 9600);
        assert!(err < 1.0e-9, "a null again: {err}");
    }
}
