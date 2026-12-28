//! Feedback Delay Network (FDN) — the workhorse of Room and Hall reverbs.
//!
//! N parallel delay lines mixed through a unitary feedback matrix
//! (Householder or Hadamard) with per-line damping filters.

use dsp_core::num;

use dsp_core::audio::dc_blocker::DcBlocker;
use dsp_core::audio::delay_line::DelayLine;
use dsp_core::audio::denormal::flush;
use dsp_core::audio::prng::XorShift32;

use super::householder;
use super::loop_eq::{self, Designed};
use super::one_pole::Lp1;
use realfft::num_complex::Complex64;

/// Mixing matrix type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixMatrix {
    Householder,
    Hadamard,
}

/// Generic FDN with N delay lines.
/// Everything one delay line of the network owns.
///
/// This replaced sixteen parallel `Vec`s indexed by line number. The network
/// is the core primitive under most of the algorithms in this crate, and the
/// parallel form meant that adding a per-line term — a shelf, a jitter
/// counter, a decay EQ — took sixteen edits to keep aligned and gave the
/// compiler no way to notice when one was missed.
struct Line {
    /// Its buffer: as long as the line's longest length (its capacity),
    /// so a line made shorter or longer within that is changed in place.
    delay: DelayLine,
    /// Read distance in samples, clamped to the line's own length.
    delay_samples: usize,
    /// The line's own length: what its buffer is for a line made at
    /// `delay_samples` (one more). The vintage and jitter reads clamp to
    /// it, so a line inside a larger buffer reads what a line made at its
    /// length reads.
    len: usize,
    /// The longest `delay_samples` the buffer holds.
    capacity: usize,
    damping: Lp1,
    dc_blocker: DcBlocker,
    band_split: Lp1,
    /// One-pole decay shelf: gain, pole, and its running state.
    shelf_g: f64,
    shelf_p: f64,
    shelf_state: f64,
    decay_eq: [dsp_core::audio::biquad::Biquad; crate::algorithm::DECAY_BANDS],
    /// Length of this line's in-loop allpass, when one is fitted.
    loop_ap_len: usize,
    eq_low_lp: Lp1,
    eq_high_lp: Lp1,
    /// Random-walk delay modulation: current offset, step, and samples left
    /// before a new step is drawn.
    jitter_cur: f64,
    jitter_step: f64,
    jitter_count: u32,
}

impl Line {
    /// A line `len` long, in a buffer for one up to `capacity` long.
    fn new(len: usize, capacity: usize) -> Self {
        let capacity = capacity.max(len);
        Self {
            delay: DelayLine::new(capacity.saturating_add(1)),
            delay_samples: len,
            len: len.saturating_add(1),
            capacity,
            damping: Lp1::new(),
            dc_blocker: DcBlocker::new(),
            band_split: Lp1::new(),
            shelf_g: 0.0,
            shelf_p: 0.0,
            shelf_state: 0.0,
            decay_eq: core::array::from_fn(|_| dsp_core::audio::biquad::Biquad::new()),
            loop_ap_len: 0,
            eq_low_lp: Lp1::new(),
            eq_high_lp: Lp1::new(),
            jitter_cur: 0.0,
            jitter_step: 0.0,
            jitter_count: 0,
        }
    }
}

/// Which optional in-loop stages are active. One struct rather than
/// three loose `*_active` bools spread down the field list.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct ActiveStages {
    /// Split decay: low and high bands decay at different rates.
    band_split: bool,
    /// The drawn per-band decay-rate curve.
    decay_eq: bool,
    /// The per-line in-loop shelving EQ.
    loop_eq: bool,
}

/// The most samples [`Fdn::process`] takes at once.
pub const BLOCK: usize = 32;
/// The most lines [`Fdn::process`] runs as a block.
const MAX_BLOCK_LINES: usize = 16;

/// How much of the in-loop allpasses' group-delay variance a tail's length
/// shows ([`Fdn::tail_t60`]).
const MODE_SPREAD: f64 = 0.65;

/// The jitter walk's seed: a reset starts the walk where a new network does.
const JITTER_SEED: u32 = 0xFD4_517E5;

pub struct Fdn {
    /// Which optional in-loop stages are engaged.
    active: ActiveStages,
    /// One entry per delay line.
    lines: Vec<Line>,
    /// Each line's last output, kept as its own vector because the mixing
    /// matrix operates on it as a contiguous slice — that is the one piece of
    /// per-line state the network treats as a vector rather than per line.
    feedback: Vec<f64>,
    decay_gain: f64, // Overall decay multiplier
    mix_matrix: MixMatrix,
    num_lines: usize,
    // 2-band decay control: split feedback into low/high via one-pole
    // crossover, multiply each by its own decay coefficient. Default
    // (1.0, 1.0) is a no-op.
    low_decay_mult: f64,
    high_decay_mult: f64,

    // ── Jot per-line T60 shelf (opt-in via `set_t60`) ──────────────
    // Exact frequency-dependent decay: per line i with length Mi,
    // R0 = 10^(−3·Mi/(fs·T60_dc)), Rπ = 10^(−3·Mi/(fs·T60_nyq)),
    // pole p = (R0−Rπ)/(R0+Rπ), gain g = 2·R0·Rπ/(R0+Rπ). Replaces
    // decay_gain + damping + band_split when active, and applies Jot's
    // tonal-correction one-zero on the summed output so decay changes
    // don't recolor the wet spectrum.
    t60_mode: bool,
    tc_b: f64,
    tc_prev: f64,

    // ── Decay Rate EQ (opt-in via `set_decay_curve`) ───────────────
    // The Pro-R-style generalization of the T60 shelf
    // (`fx.reverb.decay-eq`): per line i, each active band adds a
    // biquad to the feedback path whose centre gain is
    // Gmid_dB(i)·(1/rate − 1) — i.e. the per-pass loop attenuation the
    // band's decay-time multiplier demands. Boost totals are scaled
    // down per line so the loop gain always keeps a safety margin
    // below unity.
    decay_eq_on: [bool; crate::algorithm::DECAY_BANDS],
    /// For `set_loop_curve`: its design, and the peak gain that gave.
    loop_designer: loop_eq::Designer,
    loop_peak: f64,

    // ── Slow orthogonal rotation (opt-in via `set_rotation`) ───────
    // Post-matrix Givens rotations between line pairs with slowly
    // swept angles: animates the tail with no decay error and no
    // pitch artifacts (Schlecht's time-varying-matrix result).
    rot_depth: f64,
    rot_inc: f64,
    rot_phase: f64,
    rot_cs: Vec<(f64, f64)>,
    rot_countdown: u32,
    rest_allowed: bool,
    quiet: usize,
    sleeping: bool,

    // ── In-loop allpasses (opt-in via `set_loop_allpass`) ──────────
    // Zita-style Schroeder allpass inside each line's feedback path,
    // coefficients alternating ±coeff: density compounds every pass.
    loop_ap: Vec<DelayLine>,
    loop_ap_coeff: f64,

    // ── Per-line in-loop shelving EQ (opt-in, CloudSeed-style) ─────
    // Cheap one-pole-based low + high shelf inside every feedback
    // path: tonal color compounds per recirculation (the CloudSeed
    // per-line EQ trick). Boosts are clamped small — a shelf gain in
    // the loop multiplies the per-band loop gain.
    eq_low_gain: f64,
    eq_high_gain: f64,

    // ── Vintage reads (opt-in via `set_vintage_reads`) ─────────────
    // Early-'80s texture: a common-mode single-sine chorus on every
    // line (audible pitch undulation — the Classic-voice signature)
    // read with TRUNCATED (non-interpolated) positions, so the sweep
    // grinds out the era's interpolation grain instead of gliding.
    vintage: bool,
    vintage_phase: f64,
    vintage_inc: f64,

    // ── Random-walk delay jitter (opt-in via `set_jitter`) ─────────
    // reverbsc-style per-line drift: random targets, linear glide,
    // fractional reads — huge-but-unchorused tail animation.
    jitter_depth: f64,
    jitter_rng: XorShift32,
}

/// Line `i`'s in-loop allpass length, for a line `delay` long: short,
/// prime-ish, derived from the line's length.
const fn loop_allpass_len(delay: usize, i: usize) -> usize {
    (delay.saturating_div(7)).saturating_add(19).saturating_add(i.saturating_mul(26)) | 1
}

impl Fdn {
    /// Create an FDN with the given delay lengths (in samples).
    #[must_use]
    pub fn new(delay_lengths: &[usize], matrix: MixMatrix) -> Self {
        Self::with_capacity(delay_lengths, delay_lengths, matrix)
    }

    /// An FDN with the given delay lengths whose lines (and in-loop
    /// allpasses, when fitted) can be made up to `capacity` long, each in
    /// place ([`resize`](Self::resize)): what a network whose size is a
    /// parameter is made with. It plays exactly what [`new`](Self::new)
    /// makes at the same lengths: a read reaches back the same distance in
    /// a longer buffer.
    #[must_use]
    pub fn with_capacity(delay_lengths: &[usize], capacity: &[usize], matrix: MixMatrix) -> Self {
        let n = delay_lengths.len();
        let lines = delay_lengths
            .iter()
            .enumerate()
            .map(|(i, &len)| Line::new(len, capacity.get(i).copied().unwrap_or(len)))
            .collect();
        let feedback = vec![0.0; n];

        Self {
            active: ActiveStages::default(),
            lines,
            feedback,
            decay_gain: 0.85,
            mix_matrix: matrix,
            num_lines: n,
            low_decay_mult: 1.0,
            high_decay_mult: 1.0,
            t60_mode: false,
            tc_b: 0.0,
            tc_prev: 0.0,
            decay_eq_on: [false; crate::algorithm::DECAY_BANDS],
            loop_designer: loop_eq::Designer::new(),
            loop_peak: 0.0,
            rot_depth: 0.0,
            rot_inc: 0.0,
            rot_phase: 0.0,
            rot_cs: vec![(1.0, 0.0); n / 2],
            rot_countdown: 0,
            rest_allowed: false,
            quiet: 0,
            sleeping: false,
            loop_ap: Vec::new(),
            loop_ap_coeff: 0.0,
            eq_low_gain: 1.0,
            eq_high_gain: 1.0,
            vintage: false,
            vintage_phase: 0.0,
            vintage_inc: 0.9 / 48_000.0,
            jitter_depth: 0.0,
            jitter_rng: XorShift32::new(JITTER_SEED),
        }
    }

    /// Configure per-band feedback decay. Splits feedback at `crossover_hz`
    /// into low/high parts and scales each. `low_mult` > 1 lengthens the
    /// low-frequency tail (warmer rooms), `< 1` shortens it. Same for
    /// `high_mult`. Both = 1.0 disables the split entirely.
    pub fn set_band_decay(&mut self, crossover_hz: f64, low_mult: f64, high_mult: f64, sample_rate: f64) {
        self.low_decay_mult = low_mult.clamp(0.0, 2.0);
        self.high_decay_mult = high_mult.clamp(0.0, 2.0);
        self.active.band_split = (low_mult - 1.0).abs() > 1e-4 || (high_mult - 1.0).abs() > 1e-4;
        for line in &mut self.lines {
            let b = &mut line.band_split;
            b.set_freq(crossover_hz, sample_rate);
        }
    }

    /// Set all delay lengths (in samples). Must match the number of lines.
    pub fn set_delays(&mut self, lengths: &[usize]) {
        for (line, &len) in self.lines.iter_mut().zip(lengths).take(self.num_lines) {
            line.delay_samples = len.min(line.len.saturating_sub(1));
        }
    }

    /// Make every line `lengths` long, in place: the network
    /// [`new`](Self::new) makes at these lengths, keeping what it holds
    /// (its lines and filters go on ringing; each line now reads back its
    /// new length). The in-loop allpasses, when fitted, take the lengths
    /// [`set_loop_allpass`](Self::set_loop_allpass) gives these lines.
    /// Allocation-free. `false`, with nothing changed, when a length is
    /// past the line's capacity: that network has to be made anew.
    #[must_use]
    pub fn resize(&mut self, lengths: &[usize]) -> bool {
        let lines = self.lines.iter().take(self.num_lines);
        if lengths.len() < self.num_lines || lines.zip(lengths).any(|(line, &len)| len > line.capacity) {
            return false;
        }
        let fitted = !self.loop_ap.is_empty();
        for (i, (line, &len)) in self.lines.iter_mut().zip(lengths).take(self.num_lines).enumerate() {
            line.delay_samples = len;
            line.len = len.saturating_add(1);
            if fitted {
                line.loop_ap_len = loop_allpass_len(len, i);
            }
        }
        true
    }

    /// Set the damping filter cutoff for all lines.
    pub fn set_damping(&mut self, freq_hz: f64, sample_rate: f64) {
        for line in &mut self.lines {
            let d = &mut line.damping;
            d.set_freq(freq_hz, sample_rate);
        }
        // Re-tune the in-loop DC blockers while we have the sample rate.
        //
        // The corner has to be far lower than audibility suggests, because
        // this filter sits INSIDE the feedback loop and its attenuation
        // compounds once per recirculation. A 10 Hz corner costs only 0.11 dB
        // at 62 Hz — inaudible in isolation — but a 3 s tail on ~10 ms delay
        // lines recirculates nearly 300 times, so the bottom octave arrives
        // some 30 dB down on the rest of the spectrum. That showed up as our
        // 62 Hz band decaying *shorter* than 125 Hz even with the Decay Rate
        // EQ boosting it as hard as it could.
        //
        // 3 Hz costs 0.018 dB a pass, about 5 dB over the same tail, and still
        // blocks the subsonic offset that long feedback paths accumulate.
        for line in &mut self.lines {
            let dc = &mut line.dc_blocker;
            dc.set_cutoff(3.0, sample_rate);
        }
    }

    /// Set the damping coefficient directly (0.0 = no damping, 1.0 = max).
    pub fn set_damping_coeff(&mut self, g: f64) {
        for line in &mut self.lines {
            let d = &mut line.damping;
            d.set_coeff(g);
        }
    }

    /// Set the overall decay gain (0.0 = no feedback, 1.0 = infinite).
    pub const fn set_decay(&mut self, gain: f64) {
        self.decay_gain = gain.clamp(0.0, 0.999);
    }

    /// Switch to exact Jot per-line T60 decay: `t60_dc` / `t60_nyq`
    /// seconds at DC and Nyquist. Replaces `set_decay` + `set_damping`
    /// + `set_band_decay` (those become inert while active); pass a
    ///   huge T60 for infinite hold. Disable with `clear_t60`.
    pub fn set_t60(&mut self, t60_dc: f64, t60_nyq: f64, sample_rate: f64) {
        let t_dc = t60_dc.max(0.01);
        let t_ny = t60_nyq.max(0.01);
        for line in self.lines.iter_mut().take(self.num_lines) {
            // The loop length is the delay line PLUS any in-loop allpass:
            // that allpass sits inside the feedback path, so it lengthens
            // every recirculation. Ignoring it makes the tail run long —
            // measurably so, ~1.16x for Hall's 0.6 coefficient and ~2x for
            // the Room engines once they were given the same diffusion.
            let total_len = line.delay_samples.saturating_add(line.loop_ap_len);
            let mi = num::count_to_f64(total_len);
            let r0 = 10.0f64.powf(-3.0 * mi / (sample_rate * t_dc));
            let rp = 10.0f64.powf(-3.0 * mi / (sample_rate * t_ny));
            line.shelf_p = (r0 - rp) / (r0 + rp);
            line.shelf_g = 2.0 * r0 * rp / (r0 + rp);
        }
        // Tonal correction: |E(ω)|² ∝ 1/T60(ω) via a one-zero.
        let alpha = (t_ny / t_dc).clamp(0.05, 20.0);
        self.tc_b = (1.0 - alpha) / (1.0 + alpha);
        self.t60_mode = true;
    }

    pub const fn clear_t60(&mut self) {
        self.t60_mode = false;
    }

    /// The Decay Rate EQ (`fx.reverb.decay-eq`): shape decay time per
    /// frequency with up to six Bell/Shelf curves of T60 multipliers,
    /// realized as per-line biquads in the feedback path.
    ///
    /// For line i, the per-pass loop attenuation at the reference decay is
    /// `Gmid_dB(i) = −60·Mi/(fs·t60_mid)`; a band whose multiplier is `r`
    /// needs the loop gain at its frequency moved to `Gmid_dB/r`, i.e. a
    /// filter of `Gmid_dB·(1/r − 1)` dB there. Longer decays are boosts
    /// toward (never past) unity: each line's total boost is scaled to keep
    /// a ≥5 % margin of its base attenuation, so the loop cannot run away
    /// however the bands overlap.
    ///
    /// Layered ON TOP of `set_t60` / the legacy path (it multiplies the
    /// loop response); flat bands cost nothing. Disable by passing a curve
    /// with no active band.
    // r[impl fx.reverb.decay-eq]
    pub fn set_decay_curve(
        &mut self,
        t60_mid: f64,
        bands: &[crate::algorithm::DecayBand; crate::algorithm::DECAY_BANDS],
        sample_rate: f64,
    ) {
        const PROBE_POINTS: usize = 48;
        use dsp_core::audio::biquad::FilterType;
        let any = bands.iter().any(crate::algorithm::DecayBand::is_active);
        self.active.decay_eq = any;
        if !any {
            return;
        }
        let t60 = t60_mid.max(0.01);
        let decay_eq_on = &mut self.decay_eq_on;
        for line in self.lines.iter_mut().take(self.num_lines) {
            let mi = num::count_to_f64(line.delay_samples);
            let gmid_db = -60.0 * mi / (sample_rate * t60);
            // First pass: per-band target gains at this line.
            let mut gains = [0.0f64; crate::algorithm::DECAY_BANDS];

            for (on, (band, gain)) in decay_eq_on.iter_mut().zip(bands.iter().zip(&mut gains)) {
                *on = band.is_active();
                if !band.is_active() {
                    continue;
                }
                let r = band.rate.clamp(crate::algorithm::DECAY_RATE_MIN, crate::algorithm::DECAY_RATE_MAX);
                let g = gmid_db * (1.0 / r - 1.0);
                *gain = g;
            }
            // Keep >=5 % of the base attenuation however boosts overlap.
            //
            // The constraint is on the loop gain at each FREQUENCY, so what
            // matters is the largest combined boost anywhere in the spectrum —
            // not the sum of every band's peak. Summing peaks treats bands an
            // octave apart as though they stacked, which they do not: a curve
            // lifting six separate bands got scaled down to a fraction of what
            // it asked for, and a bass-heavy chamber could not be matched at
            // any length because its low bands were pinned at the ceiling.
            //
            // Evaluating the real response over a log grid costs a few hundred
            // multiplies a line at each parameter change.
            let headroom = -gmid_db * 0.95;
            let mut peak_boost = 0.0f64;
            let f_lo = 20.0f64;
            let f_hi = (sample_rate * 0.45).max(f_lo * 2.0);
            let ratio = (f_hi / f_lo).powf(1.0 / num::count_to_f64(PROBE_POINTS - 1));
            let mut f = f_lo;
            for _ in 0..PROBE_POINTS {
                let mut total = 0.0f64;
                for (band, gain) in bands.iter().zip(&gains) {
                    if band.is_active() && gain > &0.0 {
                        total += gain * band.shape_weight_at(f);
                    }
                }
                if total > peak_boost {
                    peak_boost = total;
                }
                f *= ratio;
            }
            let scale = if peak_boost > headroom && peak_boost > 0.0 {
                headroom / peak_boost
            } else {
                1.0
            };
            let curves = line.decay_eq.iter_mut().zip(bands.iter());
            for ((filter, band), gain) in curves.zip(&gains) {
                if !band.is_active() {
                    continue;
                }
                let gain_db = if gain > &0.0 { gain * scale } else { *gain };
                let q = band.q.clamp(0.1, 18.0);
                let f = band.freq_hz.clamp(20.0, sample_rate * 0.45);
                let ftype = match band.shape {
                    1 => FilterType::LowShelf { gain_db },
                    2 => FilterType::HighShelf { gain_db },
                    _ => FilterType::Peak { gain_db },
                };
                filter.set(ftype, f, q, sample_rate);
            }
        }
    }

    /// The Decay Rate EQ for a network whose decay is a plain feedback gain
    /// ([`set_decay`](Self::set_decay) and its damping): the bands designed
    /// from what a trip through its lines really loses
    /// ([`super::loop_eq`]). Call it after the decay and the damping are
    /// set. Every line loses the same a trip, so one design serves all.
    pub fn set_loop_curve(&mut self, bands: &[crate::algorithm::DecayBand; crate::algorithm::DECAY_BANDS], sample_rate: f64) {
        let mut designer = core::mem::take(&mut self.loop_designer);
        let mut filters = core::array::from_fn(|_| dsp_core::audio::biquad::Biquad::new());
        let mut on = [false; crate::algorithm::DECAY_BANDS];
        let first = self.lines.first();
        let designed = designer.design(
            bands,
            sample_rate,
            |hz| first.map_or(0.0, |line| self.natural_loss_db(line, hz, sample_rate)),
            &mut filters,
            &mut on,
        );
        self.loop_designer = designer;
        if designed == Designed::Same {
            return;
        }
        self.active.decay_eq = designed == Designed::New;
        self.take_loop_filters(&filters, on);
        self.loop_peak = if self.active.decay_eq {
            self.find_peak_gain(sample_rate)
        } else {
            0.0
        };
    }

    /// Take `other`'s [`set_loop_curve`](Self::set_loop_curve): the other
    /// side of a pair, set to the same decay and damping.
    pub fn follow_loop_curve(&mut self, other: &Self) {
        self.active.decay_eq = other.active.decay_eq;
        self.loop_peak = other.loop_peak;
        if let Some(line) = other.lines.first() {
            self.take_loop_filters(&line.decay_eq, other.decay_eq_on);
        }
    }

    fn take_loop_filters(
        &mut self,
        filters: &[dsp_core::audio::biquad::Biquad; crate::algorithm::DECAY_BANDS],
        on: [bool; crate::algorithm::DECAY_BANDS],
    ) {
        if self.active.decay_eq {
            for line in &mut self.lines {
                for ((filter, was), is) in line.decay_eq.iter_mut().zip(&self.decay_eq_on).zip(&on) {
                    if *is && !*was {
                        filter.reset();
                    }
                }
                loop_eq::copy_coefficients(filters, &mut line.decay_eq);
            }
        }
        self.decay_eq_on = on;
    }

    /// What `line`'s feedback path loses at `hz` a trip, dB, without the
    /// Decay Rate EQ. (Its in-loop allpass loses nothing.)
    fn natural_loss_db(&self, line: &Line, hz: f64, sample_rate: f64) -> f64 {
        let z = loop_eq::unit_delay(hz, sample_rate);
        let one = Complex64::from(1.0);
        let decay = if self.t60_mode {
            Complex64::from(line.shelf_g) / (one - z * line.shelf_p)
        } else {
            let damped = line.damping.response(z) * self.decay_gain;
            if self.active.band_split {
                let low = line.band_split.response(z);
                damped * (low * self.low_decay_mult + (one - low) * self.high_decay_mult)
            } else {
                damped
            }
        };
        let shelves = if self.active.loop_eq {
            let low = one + line.eq_low_lp.response(z) * (self.eq_low_gain - 1.0);
            low * (one + (one - line.eq_high_lp.response(z)) * (self.eq_high_gain - 1.0))
        } else {
            one
        };
        loop_eq::loss_db(decay.norm() * shelves.norm() * line.dc_blocker.gain_at(hz, sample_rate))
    }

    /// What `line` loses at `hz` a trip, dB, with everything in its path.
    fn loss_db(&self, line: &Line, hz: f64, sample_rate: f64) -> f64 {
        let curve = if self.active.decay_eq {
            loop_eq::total_db(&line.decay_eq, &self.decay_eq_on, hz, sample_rate)
        } else {
            0.0
        };
        // Lines that wander read between samples.
        let wander = if self.jitter_depth > 1e-9 {
            loop_eq::interpolation_loss_db(hz, sample_rate)
        } else {
            0.0
        };
        self.natural_loss_db(line, hz, sample_rate) - curve + wander
    }

    /// How long the network rings at `hz`, s. The mix scatters every
    /// recirculation over all its lines, so what goes round meets their
    /// mean loss over their mean length, the in-loop allpasses' included.
    /// An allpass holds some modes longer than others (its group delay
    /// swings about its length), and what is left late in a tail is the
    /// slow ones: that lengthens it by the swing's variance, times a factor
    /// fitted to the measured halls and rooms.
    #[must_use]
    pub fn tail_t60(&self, hz: f64, sample_rate: f64) -> f64 {
        let ap_on = self.loop_ap_coeff.abs() > 1e-4;
        let (samples, held, loss) = self
            .lines
            .iter()
            .take(self.num_lines)
            .fold((0.0, 0.0, 0.0), |(samples, held, loss), line| {
                let ap = if ap_on { num::count_to_f64(line.loop_ap_len) } else { 0.0 };
                let len = num::count_to_f64(line.delay_samples) + ap;
                (samples + len, held + ap, loss + self.loss_db(line, hz, sample_rate))
            });
        let g2 = self.loop_ap_coeff * self.loop_ap_coeff;
        let swing = held / samples.max(1.0);
        let late = (MODE_SPREAD * swing * swing * 2.0 * g2 / (1.0 - g2)).mul_add(1.0, 1.0);
        loop_eq::loop_t60(samples * late / sample_rate, loss)
    }

    /// A trip round the network on average, s.
    #[must_use]
    pub fn trip_s(&self, sample_rate: f64) -> f64 {
        let samples: usize = self
            .lines
            .iter()
            .take(self.num_lines)
            .map(|line| line.delay_samples.saturating_add(line.loop_ap_len))
            .sum();
        num::count_to_f64(samples) / num::count_to_f64(self.num_lines.max(1)) / sample_rate
    }

    /// The tank a pitch-shifted loop runs round, for [`super::pitched_tail`].
    #[must_use]
    pub fn tank(&self, hz: f64, sample_rate: f64) -> super::pitched_tail::Tank {
        let loss = self.lines.first().map_or(0.0, |line| self.loss_db(line, hz, sample_rate));
        super::pitched_tail::Tank {
            t60: self.tail_t60(hz, sample_rate),
            gain: 10.0_f64.powf(-loss / 20.0),
        }
    }

    /// How long a left and right network ring together at `hz`, s.
    #[must_use]
    pub fn pair_t60(left: &Self, right: &Self, hz: f64, sample_rate: f64) -> f64 {
        loop_eq::parallel_t60([left, right].into_iter().map(|fdn| (fdn.tail_t60(hz, sample_rate), 1.0)))
    }

    /// The largest gain any frequency of the audible band has round a
    /// line, for a caller that feeds the network's output back into it. From
    /// the last [`set_loop_curve`](Self::set_loop_curve) with an active
    /// band.
    #[must_use]
    pub const fn peak_gain(&self) -> f64 {
        self.loop_peak
    }

    fn find_peak_gain(&self, sample_rate: f64) -> f64 {
        const POINTS: usize = 48;
        let Some(line) = self.lines.first() else {
            return 0.0;
        };
        let least = (0..POINTS)
            .map(|k| 20.0 * 1000.0_f64.powf(num::count_to_f64(k) / num::count_to_f64(POINTS - 1)))
            .fold(f64::INFINITY, |least, hz| least.min(self.loss_db(line, hz, sample_rate)));
        10.0_f64.powf(-least / 20.0)
    }

    /// Whether any decay band is active.
    #[must_use]
    pub const fn has_decay_curve(&self) -> bool {
        self.active.decay_eq
    }

    /// Slow orthogonal-rotation tail animation: Givens rotations
    /// between line pairs, angles swept at `rate_hz` with peak `depth`
    /// radians. Depth 0 disables. Artifact-free: the loop stays
    /// lossless-equivalent, so decay time and pitch are untouched.
    pub fn set_rotation(&mut self, rate_hz: f64, depth: f64, sample_rate: f64) {
        self.rot_depth = depth.clamp(0.0, 0.5);
        self.rot_inc = rate_hz.max(0.0) / sample_rate;
        self.rot_countdown = 0;
    }

    /// Zita-style in-loop allpasses: one short Schroeder allpass per
    /// line, coefficients alternating `±coeff` — echo density builds
    /// every recirculation instead of only at the input diffuser.
    /// Coeff 0 disables. Allocates on first call (control path only).
    pub fn set_loop_allpass(&mut self, coeff: f64) {
        self.loop_ap_coeff = coeff.clamp(-0.9, 0.9);
        if self.loop_ap_coeff.abs() > 1e-4 && self.loop_ap.is_empty() {
            let loop_ap = &mut self.loop_ap;
            for (i, line) in self.lines.iter_mut().take(self.num_lines).enumerate() {
                let len = loop_allpass_len(line.delay_samples, i);
                line.loop_ap_len = len;
                // As long as the line's longest allpass, so a resize keeps it.
                let longest = loop_allpass_len(line.capacity, i).max(len);
                loop_ap.push(DelayLine::new(longest.saturating_add(4)));
            }
        }
    }

    /// Per-line in-loop shelving EQ: `low/high_gain_db` applied below
    /// `low_hz` / above `high_hz` INSIDE every feedback path, so the
    /// color deepens with each pass. Boosts clamp to +2 dB (loop-gain
    /// safety); cuts are free. Both gains 0 dB disables.
    pub fn set_loop_shelves(&mut self, low_hz: f64, low_gain_db: f64, high_hz: f64, high_gain_db: f64, sample_rate: f64) {
        self.eq_low_gain = 10.0f64.powf(low_gain_db.min(2.0) / 20.0);
        self.eq_high_gain = 10.0f64.powf(high_gain_db.min(2.0) / 20.0);
        self.active.loop_eq = (self.eq_low_gain - 1.0).abs() > 1e-3 || (self.eq_high_gain - 1.0).abs() > 1e-3;
        for line in &mut self.lines {
            let lp = &mut line.eq_low_lp;
            lp.set_freq(low_hz.clamp(40.0, 2000.0), sample_rate);
        }
        for line in &mut self.lines {
            let lp = &mut line.eq_high_lp;
            lp.set_freq(high_hz.clamp(800.0, 12000.0), sample_rate);
        }
    }

    /// Vintage (Classic-voice) read texture: common-mode ~0.9 Hz sine
    /// chorus with truncated reads. Off = clean modern reads.
    pub fn set_vintage_reads(&mut self, on: bool, sample_rate: f64) {
        self.vintage = on;
        self.vintage_inc = 0.9 / sample_rate.max(1.0);
    }

    /// reverbsc-style random-walk delay jitter: each line drifts its
    /// read position by up to `±depth_ms`, gliding linearly to freshly
    /// randomized targets. Depth 0 disables (integer reads).
    pub fn set_jitter(&mut self, depth_ms: f64, sample_rate: f64) {
        self.jitter_depth = (depth_ms * 0.001 * sample_rate).max(0.0);
    }

    /// Process one mono input sample, return the mixed output of all lines.
    ///
    /// Every walk over the lines pairs `lines` with `feedback` through a
    /// `zip`, so `num_lines` running ahead of either vector shortens the
    /// walk instead of panicking.
    #[inline]
    pub fn tick(&mut self, input: f64) -> f64 {
        self.wake();
        let n = self.num_lines;

        self.read_lines(n);

        // Sum output before mixing (tap from raw delay outputs).
        let output_scale = 1.0 / num::count_to_f64(n).sqrt();
        let mut output = 0.0;
        for fb in self.feedback.iter().take(n) {
            output += *fb * output_scale;
        }

        self.mix(n);
        self.recirculate(n, input);

        // Jot tonal correction (one-zero) so T60 changes don't recolor
        // the wet spectrum.
        if self.t60_mode && self.tc_b.abs() > 1e-9 {
            let corrected = self.tc_b.mul_add(-self.tc_prev, output) / (1.0 - self.tc_b);
            self.tc_prev = output;
            corrected
        } else {
            output
        }
    }

    pub(crate) fn allow_rest(&mut self, allowed: bool) {
        self.rest_allowed = allowed;
        self.wake();
    }

    fn wake(&mut self) {
        self.quiet = 0;
        self.sleeping = false;
    }

    // Keep the phase recurrence and partial 16-frame rotations bit exact.
    // Only the last incomplete interval needs its sine/cosine table.
    fn advance_rotation(&mut self, mut frames: usize) {
        if self.rot_depth <= 1e-9 || self.num_lines < 2 {
            return;
        }
        while frames > 0 {
            if self.rot_countdown == 0 && frames >= 16 {
                self.rot_phase = self.rot_inc.mul_add(16., self.rot_phase).fract();
                frames -= 16;
            } else {
                self.prepare_rotation();
                let n = frames.min(self.rot_countdown as usize);
                self.rot_countdown -= u32::try_from(n).unwrap_or_default();
                frames -= n;
            }
        }
    }

    // Only the shelf + allpass topology has every state accounted for
    // below. First overwrite every ring, then observe another full loop.
    fn try_rest(&mut self, buf: &mut [f64], silent: bool) -> bool {
        if !self.rest_allowed
            || !self.t60_mode
            || self.vintage
            || self.jitter_depth > 1e-9
            || self.active.decay_eq
            || self.active.loop_eq
            || self.loop_ap_coeff.abs() <= 1e-4
            || self.loop_ap.len() != self.num_lines
            || !silent
            || !quiet(buf)
        {
            self.wake();
            return false;
        }
        if !self.sleeping {
            let trip = self
                .lines
                .iter()
                .zip(&self.loop_ap)
                .map(|(line, ap)| line.delay.len() + ap.len())
                .max()
                .unwrap_or(usize::MAX);
            if self.quiet < trip.saturating_mul(2) {
                self.quiet = self.quiet.saturating_add(buf.len());
                return false;
            }
            for (line, ap) in self.lines.iter_mut().zip(&mut self.loop_ap) {
                line.delay.clear();
                line.shelf_state = 0.;
                line.dc_blocker.reset();
                ap.clear();
            }
            self.tc_prev = 0.;
            self.sleeping = true;
        }
        self.advance_rotation(buf.len());
        buf.fill(0.);
        true
    }

    /// [`tick`](Self::tick) over every sample of `buf` (the input, then
    /// the output in its place), with the same arithmetic in the same order
    /// for every sample and every line.
    ///
    /// A block of up to [`BLOCK`] samples at a time. Where every line and
    /// every in-loop allpass reaches back further than the block is long
    /// (the networks' lines are hundreds of samples and more) and its reads
    /// are the plain ones (no vintage sweep, no jitter), nothing the block
    /// reads is written by it: each line's reads are one contiguous run,
    /// the mix runs across those runs, then each line recirculates
    /// the whole block and writes it at once. Otherwise the block runs
    /// sample by sample.
    pub fn process(&mut self, buf: &mut [f64]) {
        self.process_tank(buf, self.rest_allowed && buf.iter().all(|x| *x == 0.));
    }

    // Silence is decided before diffusion. The feed-forward allpasses
    // may ring for many seconds below the tank's floor.
    pub(crate) fn process_tank(&mut self, buf: &mut [f64], silent: bool) {
        if self.try_rest(buf, silent) {
            return;
        }
        process_runs!(Fdn, self, buf);
    }

    // Inline the arithmetic into the selected target so mul_add stays
    // fused and independent samples can use the whole register.
    #[inline(always)]
    fn process_runs(&mut self, buf: &mut [f64]) {
        // Keep the common trip count visible to the vectorizer.
        let (runs, rest) = buf.as_chunks_mut::<BLOCK>();
        for run in runs {
            self.run_or_tick(run);
        }
        if !rest.is_empty() {
            self.run_or_tick(rest);
        }
    }

    #[inline(always)]
    fn run_or_tick(&mut self, chunk: &mut [f64]) {
        if !self.process_block(chunk) {
            for x in chunk {
                *x = self.tick(*x);
            }
        }
    }

    /// The block path of [`process`](Self::process); `false`, with nothing
    /// changed, when the block is not one it takes.
    #[inline(always)]
    fn process_block(&mut self, buf: &mut [f64]) -> bool {
        let n = buf.len();
        let lines = self.num_lines;
        let loop_ap_on = self.loop_ap_coeff.abs() > 1e-4;
        let reaches = self
            .lines
            .iter()
            .take(lines)
            .enumerate()
            .all(|(i, line)| line.delay_samples >= n && (!loop_ap_on || self.loop_ap.get(i).is_none() || line.loop_ap_len >= n));
        if n > BLOCK
            || lines == 0
            || lines > MAX_BLOCK_LINES
            || self.lines.len() < lines
            || self.feedback.len() < lines
            || self.vintage
            || self.jitter_depth > 1e-9
            || !reaches
        {
            return false;
        }
        let mut input = [0.0f64; BLOCK];
        for (i, x) in input.iter_mut().zip(buf.iter()) {
            *i = *x;
        }

        // Each line's reads for the block: `read_lines`.
        let mut bus = [[0.0f64; BLOCK]; MAX_BLOCK_LINES];
        for (line, row) in self.lines.iter().zip(bus.iter_mut()).take(lines) {
            if let Some(row) = row.get_mut(..n) {
                line.delay.read_run(line.delay_samples, row);
            }
        }

        // Keep the order of the line sum, vectorising across independent
        // samples instead of gathering one column of the bus at a time.
        let scale = 1.0 / num::count_to_f64(lines).sqrt();
        buf.fill(0.0);
        let Some(rows) = bus.get_mut(..lines) else { return false };
        for row in rows.iter() {
            for (out, x) in buf.iter_mut().zip(row) {
                *out += x * scale;
            }
        }
        self.mix_rows(rows, n, scale);
        if self.t60_mode && self.tc_b.abs() > 1e-9 {
            for out in buf.iter_mut() {
                let raw = *out;
                *out = self.tc_b.mul_add(-self.tc_prev, raw) / (1.0 - self.tc_b);
                self.tc_prev = raw;
            }
        }

        if self.quiet != 0 && !(self.tc_prev.abs() < 1e-10 && quiet(buf)) {
            self.quiet = 0;
        }

        // Each line over the block: `recirculate`.
        let Self {
            lines: all_lines,
            loop_ap,
            decay_eq_on,
            ..
        } = self;
        for (i, (line, row)) in all_lines.iter_mut().zip(bus.iter_mut()).take(lines).enumerate() {
            let mut ap_in = [0.0f64; BLOCK];

            let ap = if loop_ap_on { loop_ap.get_mut(i) } else { None };
            if let (Some(ap), Some(run)) = (ap.as_deref(), ap_in.get_mut(..n)) {
                ap.read_run(line.loop_ap_len, run);
            }
            let g = if i % 2 == 0 { self.loop_ap_coeff } else { -self.loop_ap_coeff };
            // The line's stages one after another over the block, each with
            // its state in registers: a stage's samples see exactly what
            // they did sample by sample, since no stage feeds an earlier one.
            // Once mixed, each row is private to its delay line.
            let Some(sig) = row.get_mut(..n) else {
                continue;
            };
            if self.t60_mode {
                let (g, p) = (line.shelf_g, line.shelf_p);
                let mut state = line.shelf_state;
                for s in sig.iter_mut() {
                    let y = g.mul_add(*s, p * state);
                    state = flush(y);
                    *s = y;
                }
                line.shelf_state = state;
            } else {
                for s in sig.iter_mut() {
                    let mut v = line.damping.tick(*s) * self.decay_gain;
                    if self.active.band_split {
                        let low = line.band_split.tick(v);
                        let high = v - low;
                        v = low.mul_add(self.low_decay_mult, high * self.high_decay_mult);
                    }
                    *s = v;
                }
            }
            if self.active.decay_eq {
                for (on, band) in decay_eq_on.iter().zip(line.decay_eq.iter_mut()) {
                    if *on {
                        band.process(sig, 0);
                    }
                }
            }
            if ap.is_some() {
                for (s, d) in sig.iter_mut().zip(ap_in.iter_mut()) {
                    let vv = *s - g * *d;
                    *s = *d + g * vv;
                    *d = vv;
                }
            }
            if self.active.loop_eq {
                for s in sig.iter_mut() {
                    let low = line.eq_low_lp.tick(*s);
                    *s += (self.eq_low_gain - 1.0) * low;
                    let lp2 = line.eq_high_lp.tick(*s);
                    *s += (self.eq_high_gain - 1.0) * (*s - lp2);
                }
            }
            // Check both sides of the DC blocker (its two memories),
            // the shelf and every sample going into either delay.
            if self.quiet != 0 && !(line.shelf_state.abs() < 1e-10 && quiet(sig) && quiet(&ap_in)) {
                self.quiet = 0;
            }
            line.dc_blocker.process(sig);
            if self.quiet != 0 && !quiet(sig) {
                self.quiet = 0;
            }
            for (s, x) in sig.iter_mut().zip(input.iter()) {
                *s = flush(*x + *s);
            }
            if let (Some(ap), Some(v)) = (ap, ap_in.get(..n)) {
                ap.write_block(v);
            }
            if self.quiet != 0 && !quiet(sig) {
                self.quiet = 0;
            }
            line.delay.write_block(sig);
        }
        true
    }

    pub fn reset(&mut self) {
        self.wake();
        for line in &mut self.lines {
            let d = &mut line.delay;
            d.clear();
        }
        for line in &mut self.lines {
            let d = &mut line.damping;
            d.reset();
        }
        for line in &mut self.lines {
            let b = &mut line.band_split;
            b.reset();
        }
        for line in &mut self.lines {
            let dc = &mut line.dc_blocker;
            dc.reset();
        }
        for ap in &mut self.loop_ap {
            ap.clear();
        }
        for line in &mut self.lines {
            let line = &mut line.decay_eq;
            for bq in line.iter_mut() {
                bq.reset();
            }
        }
        for line in &mut self.lines {
            let lp = &mut line.eq_low_lp;
            lp.reset();
        }
        for line in &mut self.lines {
            let lp = &mut line.eq_high_lp;
            lp.reset();
        }
        for line in &mut self.lines {
            line.shelf_state = 0.0;
            line.jitter_cur = 0.0;
            line.jitter_step = 0.0;
            line.jitter_count = 0;
        }
        self.tc_prev = 0.0;
        self.feedback.fill(0.0);
        // The tail's motion starts over too: a new network's rotation,
        // vintage sweep and jitter walk, whatever ran before.
        self.rot_phase = 0.0;
        self.rot_cs.fill((1.0, 0.0));
        self.rot_countdown = 0;
        self.vintage_phase = 0.0;
        self.jitter_rng = XorShift32::new(JITTER_SEED);
    }

    /// Fill `feedback` from each line's delay output — a fractional read
    /// when the vintage sweep or the jitter walk is moving it.
    fn read_lines(&mut self, n: usize) {
        if self.vintage {
            // Classic voice: one shared sine sweeps every line (common-
            // mode = audible chorus), truncated reads grind the sweep.
            self.vintage_phase += self.vintage_inc;
            if self.vintage_phase >= 1.0 {
                self.vintage_phase -= 1.0;
            }
            let sweep = (self.vintage_phase * core::f64::consts::TAU).sin() * 3.5;
            for (line, fb) in self.lines.iter_mut().zip(&mut self.feedback).take(n) {
                let pos = (num::count_to_f64(line.delay_samples) + sweep).clamp(1.0, num::count_to_f64(line.len.saturating_sub(2)));
                *fb = line.delay.read(num::f64_to_index(pos));
            }
        } else if self.jitter_depth > 1e-9 {
            let rng = &mut self.jitter_rng;
            let depth = self.jitter_depth;
            for (line, fb) in self.lines.iter_mut().zip(&mut self.feedback).take(n) {
                if line.jitter_count == 0 {
                    // New random drift target, glide over 300–1500 samples.
                    let interval = 300u32.saturating_add(num::f64_to_u32(rng.next_bipolar().abs() * 1200.0));
                    let target = rng.next_bipolar() * depth;
                    line.jitter_step = (target - line.jitter_cur) / f64::from(interval);
                    line.jitter_count = interval;
                }
                line.jitter_count = line.jitter_count.saturating_sub(1);
                line.jitter_cur += line.jitter_step;
                let pos =
                    (num::count_to_f64(line.delay_samples) + line.jitter_cur).clamp(1.0, num::count_to_f64(line.len.saturating_sub(2)));
                *fb = line.delay.read_linear(pos);
            }
        } else {
            for (line, fb) in self.lines.iter_mut().zip(&mut self.feedback).take(n) {
                *fb = line.delay.read(line.delay_samples);
            }
        }
    }

    /// Apply the mixing matrix, then the slow Givens rotation between
    /// line pairs.
    fn mix(&mut self, n: usize) {
        // `n <= feedback.len()` by construction, so
        // the `else` never runs; it just keeps the mix off a panic.
        let matrix = self.mix_matrix;
        if let Some(bus) = self.feedback.get_mut(..n) {
            match matrix {
                // Hadamard requires power of 2 — if not, fall back to Householder
                MixMatrix::Hadamard if n.is_power_of_two() => super::hadamard::mix(bus),
                MixMatrix::Householder | MixMatrix::Hadamard => householder::mix(bus),
            }
        }

        // Slow orthogonal rotation between line pairs (tail animation).
        if self.rot_depth > 1e-9 && n >= 2 {
            self.prepare_rotation();
            self.rot_countdown = self.rot_countdown.saturating_sub(1);
            // Chunks of two are the (2k, 2k + 1) pairs the rotation used
            // to address by hand.
            for (pair, &(c, sn)) in self.feedback.as_chunks_mut::<2>().0.iter_mut().zip(&self.rot_cs).take(n / 2) {
                let [first, second] = pair else {
                    continue;
                };
                let (a, b) = (*first, *second);
                *first = c.mul_add(a, -(sn * b));
                *second = sn.mul_add(a, c * b);
            }
        }
    }

    fn prepare_rotation(&mut self) {
        if self.rot_countdown == 0 {
            self.rot_countdown = 16;
            self.rot_phase = self.rot_inc.mul_add(16.0, self.rot_phase).fract();
            for (k, cs) in self.rot_cs.iter_mut().enumerate() {
                let theta = self.rot_depth * (core::f64::consts::TAU * num::count_to_f64(k).mul_add(0.31, self.rot_phase)).sin();
                *cs = (theta.cos(), theta.sin());
            }
        }
    }

    #[inline(always)]
    fn mix_rows(&mut self, rows: &mut [[f64; BLOCK]], frames: usize, scale: f64) {
        let lines = rows.len();
        if matches!(self.mix_matrix, MixMatrix::Hadamard) && lines.is_power_of_two() {
            let mut width = lines;
            while width > 1 {
                for group in rows.chunks_exact_mut(width) {
                    let (upper, lower) = group.split_at_mut(width / 2);
                    for (a, b) in upper.iter_mut().zip(lower) {
                        for (x, y) in a.iter_mut().zip(b) {
                            (*x, *y) = (*x + *y, *x - *y);
                        }
                    }
                }
                width /= 2;
            }
            for x in rows.iter_mut().flatten() {
                *x *= scale;
            }
        } else {
            let mut sum = [0.; BLOCK];
            for row in rows.iter() {
                for (s, x) in sum.iter_mut().zip(row) {
                    *s += x;
                }
            }
            let gain = 2.0 / num::count_to_f64(lines);
            for row in rows.iter_mut() {
                for (x, s) in row.iter_mut().zip(&sum) {
                    *x = s.mul_add(gain, -*x);
                }
            }
        }
        if self.rot_depth > 1e-9 && lines >= 2 {
            let mut at = 0;
            while at < frames {
                self.prepare_rotation();
                let count = (self.rot_countdown as usize).min(frames - at);
                for ([a, b], &(c, s)) in rows.as_chunks_mut::<2>().0.iter_mut().zip(&self.rot_cs) {
                    for (x, y) in a.iter_mut().zip(b).skip(at).take(count) {
                        (*x, *y) = (c.mul_add(*x, -(s * *y)), s.mul_add(*x, c * *y));
                    }
                }
                self.rot_countdown -= u32::try_from(count).unwrap_or_default();
                at += count;
            }
        }
    }

    /// Per-line decay, EQ and diffusion, back into each delay line.
    fn recirculate(&mut self, n: usize, input: f64) {
        let Self {
            lines,
            feedback,
            loop_ap,
            decay_eq_on,
            ..
        } = self;
        for (i, (line, fb)) in lines.iter_mut().zip(feedback.iter()).take(n).enumerate() {
            // Per-line decay: exact Jot T60 shelf when engaged,
            // otherwise the legacy damping · decay · band-split path.
            let mut sig = if self.t60_mode {
                let y = line.shelf_g.mul_add(*fb, line.shelf_p * line.shelf_state);
                line.shelf_state = flush(y);
                y
            } else {
                let mut sig = line.damping.tick(*fb) * self.decay_gain;
                if self.active.band_split {
                    let low = line.band_split.tick(sig);
                    let high = sig - low;
                    sig = low.mul_add(self.low_decay_mult, high * self.high_decay_mult);
                }
                sig
            };

            // Decay Rate EQ: the per-line curve filters, multiplying the
            // loop response so decay time follows the drawn curve
            // (`fx.reverb.decay-eq`).
            if self.active.decay_eq {
                for (on, band) in decay_eq_on.iter().zip(line.decay_eq.iter_mut()) {
                    if *on {
                        sig = band.tick(sig, 0);
                    }
                }
            }

            // In-loop allpass: density compounds each recirculation.
            if self.loop_ap_coeff.abs() > 1e-4 {
                let g = if i % 2 == 0 { self.loop_ap_coeff } else { -self.loop_ap_coeff };
                // `loop_ap` is empty until sized, which is why this is a
                // lookup rather than a fourth arm of the zip.
                if let Some(ap) = loop_ap.get_mut(i) {
                    let delayed = ap.read(line.loop_ap_len);
                    let v = sig - g * delayed;
                    ap.write(v);
                    sig = delayed + g * v;
                }
            }

            // Per-line loop shelving EQ (color compounds per pass).
            if self.active.loop_eq {
                let low = line.eq_low_lp.tick(sig);
                sig += (self.eq_low_gain - 1.0) * low;
                let lp2 = line.eq_high_lp.tick(sig);
                sig += (self.eq_high_gain - 1.0) * (sig - lp2);
            }

            // Block DC in the recirculating path — long tails otherwise
            // accumulate subsonic offset (worst with pitch-shifted or
            // saturated feedback around the FDN).
            sig = line.dc_blocker.tick(sig);
            line.delay.write(flush(input + sig));
        }
    }
}

fn quiet(values: &[f64]) -> bool {
    values.iter().all(|x| x.abs() < 1e-10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_preserves_rotation_and_wakes_on_the_first_sample() {
        let make = || {
            let mut f = Fdn::new(&[331; 8], MixMatrix::Hadamard);
            f.set_rotation(0.87, 0.12, 48000.);
            f.set_t60(0.2, 0.1, 48000.);
            f.set_loop_allpass(0.6);
            f
        };
        let (mut a, mut b) = (make(), make());
        a.allow_rest(true);
        for i in 0..200 {
            let mut v = [0.; 67];
            if i == 100 {
                assert!(a.sleeping);
                assert!(!b.sleeping);
                v[0] = 1.;
            }
            let mut reference = v;
            a.process(&mut v);
            b.process(&mut reference);
            assert_eq!(a.rot_phase, b.rot_phase);
            assert_eq!(v, reference);
        }
        assert!(!a.sleeping);
        for _ in 0..1000 {
            a.process(&mut [0.; 67]);
        }
        assert!(a.sleeping);
        a.allow_rest(false);
        for _ in 0..100 {
            a.process(&mut [0.; 67]);
        }
        assert!(!a.sleeping);
    }

    #[test]
    fn rest_requires_silent_input_even_below_the_tank_floor() {
        let mut f = Fdn::new(&[331; 8], MixMatrix::Householder);
        f.set_t60(0.2, 0.1, 48000.);
        f.set_loop_allpass(0.6);
        f.allow_rest(true);
        for _ in 0..128 {
            f.process_tank(&mut [1e-20; 32], false);
        }
        assert!(!f.sleeping);
        // After a real stop the diffuser can ring below the floor for
        // seconds. Keep watching every feedback line during that time.
        for _ in 0..128 {
            f.process_tank(&mut [1e-20; 32], true);
        }
        assert!(f.sleeping);
        f.process_tank(&mut [1e-20; 32], false);
        assert!(!f.sleeping);
    }

    #[test]
    fn runs_match_ticks_across_partial_rotations_and_delay_wraps() {
        for (lines, matrix) in [(8, MixMatrix::Hadamard), (16, MixMatrix::Householder), (7, MixMatrix::Hadamard)] {
            let make = || {
                let mut f = Fdn::new(&[331; 16][..lines], matrix);
                f.set_rotation(0.87, 0.12, 48000.);
                f.set_decay(0.8);
                f.set_loop_allpass(0.6);
                f
            };
            let (mut scalar, mut runs) = (make(), make());
            for i in 0..128 {
                let mut x = [0.; 67];
                x[0] = if i % 3 == 0 { 0.25 } else { -0.125 };
                let expected = x.map(|v| scalar.tick(v));
                runs.process(&mut x);
                for (out, want) in x.into_iter().zip(expected) {
                    assert_eq!(out.to_bits(), want.to_bits());
                }
            }
        }
    }

    const LENGTHS: [usize; 4] = [1049, 1327, 1559, 1801];

    #[test]
    fn impulse_decays_to_silence() {
        let mut fdn = Fdn::new(&LENGTHS, MixMatrix::Householder);
        fdn.set_decay(0.8);
        fdn.set_damping(6000.0, 48000.0);

        let mut late = 0.0f64;
        for n in 0..480_000 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let y = fdn.tick(x);
            assert!(y.is_finite(), "NaN at {n}");
            if n > 400_000 {
                late = late.max(y.abs());
            }
        }
        assert!(late < 1e-6, "10s tail should have decayed: {late}");
    }

    #[test]
    fn dc_input_does_not_accumulate() {
        // Constant DC into a high-feedback FDN: without the in-loop DC
        // blockers the tail integrates toward a large offset. With them
        // the output must stay bounded and near-zero-mean.
        let mut fdn = Fdn::new(&LENGTHS, MixMatrix::Householder);
        fdn.set_decay(0.98);

        for n in 0..240_000 {
            let y = fdn.tick(0.5);
            assert!(y.is_finite());
            // Direct-path DC (input reaches the output tap of every line)
            // is expected; unblocked feedback accumulation is not.
            assert!(y.abs() < 10.0, "output blew up at {n}: {y}");
        }

        // Once input stops, no offset may remain stored in the loop.
        let mut sum = 0.0;
        let mut count = 0.0;
        for n in 0..480_000 {
            let y = fdn.tick(0.0);
            assert!(y.is_finite());
            if n > 240_000 {
                sum += y;
                count += 1.0;
            }
        }
        let mean: f64 = sum / count;
        assert!(mean.abs() < 1e-4, "loop should hold no DC after input stops: {mean}");
    }

    #[test]
    fn t60_shelf_hits_the_target_decay() {
        // Flat T60 = 2 s: energy must drop ~30 dB per second.
        let mut fdn = Fdn::new(&LENGTHS, MixMatrix::Householder);
        fdn.set_t60(2.0, 2.0, 48000.0);
        let mut e_early = 0.0;
        let mut e_late = 0.0;
        for n in 0..144_000 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let y = fdn.tick(x);
            if (48_000..72_000).contains(&n) {
                e_early += y * y;
            }
            if (96_000..120_000).contains(&n) {
                e_late += y * y;
            }
        }
        // One second apart → −30 dB = 1e-3 energy ratio (±half decade).
        let ratio = e_late / e_early.max(1e-30);
        assert!((3.0e-4..3.0e-3).contains(&ratio), "T60=2s decay ratio off: {ratio:e} (want ≈1e-3)");
    }

    #[test]
    fn rotation_mod_does_not_change_decay() {
        // Near-infinite T60 with rotation engaged: the loop must stay
        // lossless-equivalent (energy holds), unlike delay modulation
        // which erodes or grows the tail.
        let run = |rot: bool| -> f64 {
            let mut fdn = Fdn::new(&LENGTHS, MixMatrix::Householder);
            fdn.set_t60(1.0e6, 1.0e6, 48000.0);
            if rot {
                fdn.set_rotation(0.7, 0.3, 48000.0);
            }
            let mut late = 0.0;
            for n in 0..240_000 {
                let x = if n < 100 { 0.5 } else { 0.0 };
                let y = fdn.tick(x);
                if n > 192_000 {
                    late += y * y;
                }
            }
            late
        };
        let still = run(false);
        let rotated = run(true);
        let ratio = rotated / still.max(1e-30);
        assert!((0.5..2.0).contains(&ratio), "rotation must preserve loop energy: {ratio}");
    }
}
