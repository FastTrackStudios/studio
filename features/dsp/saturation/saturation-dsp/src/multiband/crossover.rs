//! Adjustable 1–6 band crossover supporting both minimum-phase (reusing
//! `eq-dsp` filters with exact Linkwitz-Riley allpass phase alignment) and
//! linear-phase (uniform partitioned `realfft` FIR convolution with exact
//! machine-precision complementary sum).
//!
//! All coefficient design and FFT scratch allocation happens in
//! [`CrossoverDesign::prepare`]; [`CrossoverProcessor::apply`] and
//! [`CrossoverProcessor::process_frame`] never allocate.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::PI;

use eq_dsp::{BiquadCoefficients, FilterProcessor, PreparedFilter};
use realfft::num_complex::Complex64;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use saturation::{CrossoverMode, CrossoverSlope, MAX_BANDS, MAX_CROSSOVERS};

/// Linear-phase partitioned convolution hop size.
pub const LP_HOP: usize = 256;
/// FFT length (`2 * LP_HOP`).
const LP_FFT_SIZE: usize = LP_HOP * 2;
/// Unique complex frequency bins (`LP_FFT_SIZE / 2 + 1`).
const LP_BINS: usize = LP_FFT_SIZE / 2 + 1;
/// Linear-phase FIR kernel length (odd symmetric, `2 * LP_HALF_KERNEL + 1`).
const LP_KERNEL_LEN: usize = 2049;
/// Center tap index of the linear-phase FIR kernel.
const LP_HALF_KERNEL: usize = (LP_KERNEL_LEN - 1) / 2;
/// Number of uniform frequency-domain partitions (`ceil(2049 / 256) = 9`).
const LP_PARTITIONS: usize = LP_KERNEL_LEN.div_ceil(LP_HOP);
/// Exact linear-phase crossover latency in samples when `band_count > 1`.
pub const LINEAR_PHASE_LATENCY: usize = LP_HOP + LP_HALF_KERNEL;

/// Design grid FFT size for computing exact zero-phase Linkwitz-Riley kernels.
const DESIGN_FFT_SIZE: usize = 4096;

/// Exact latency reported by a crossover configuration.
#[must_use]
pub const fn crossover_latency(band_count: usize, mode: CrossoverMode) -> usize {
    if band_count <= 1 {
        0
    } else {
        match mode {
            CrossoverMode::MinimumPhase => 0,
            CrossoverMode::LinearPhase => LINEAR_PHASE_LATENCY,
        }
    }
}

/// Prepared minimum-phase split at one crossover frequency.
#[derive(Clone, Debug)]
struct MinPhaseSplitDesign {
    lp: PreparedFilter,
    hp: PreparedFilter,
    allpass: Option<PreparedFilter>,
    invert_hp: bool,
}

/// Immutable, precomputed crossover filter designs built off the audio thread.
#[derive(Clone)]
pub struct CrossoverDesign {
    pub(crate) sample_rate: f64,
    pub(crate) band_count: usize,
    pub(crate) mode: CrossoverMode,
    pub(crate) slopes: [CrossoverSlope; MAX_CROSSOVERS],
    pub(crate) cutoffs_hz: [f64; MAX_CROSSOVERS],
    min_splits: Vec<MinPhaseSplitDesign>,
    /// Partitioned FFT spectra for bands `0..(band_count - 1)`:
    /// `[band][partition * LP_BINS + bin]`.
    lp_spectra: Vec<Vec<Complex64>>,
    r2c: Arc<dyn RealToComplex<f64>>,
    c2r: Arc<dyn ComplexToReal<f64>>,
}

impl core::fmt::Debug for CrossoverDesign {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CrossoverDesign")
            .field("sample_rate", &self.sample_rate)
            .field("band_count", &self.band_count)
            .field("mode", &self.mode)
            .field("slope", &self.slopes)
            .field("cutoffs_hz", &self.cutoffs_hz)
            .finish()
    }
}

impl CrossoverDesign {
    /// Prepare crossover filter designs for `1..=6` bands off the audio thread.
    pub fn prepare(
        sample_rate: f64,
        band_count: usize,
        mode: CrossoverMode,
        slope: CrossoverSlope,
        raw_cutoffs_hz: [f64; MAX_CROSSOVERS],
    ) -> Result<Self, eq_dsp::Error> {
        Self::with_slopes(sample_rate, band_count, mode, [slope; MAX_CROSSOVERS], raw_cutoffs_hz)
    }

    pub fn with_slopes(
        sample_rate: f64,
        band_count: usize,
        mode: CrossoverMode,
        slopes: [CrossoverSlope; MAX_CROSSOVERS],
        raw_cutoffs_hz: [f64; MAX_CROSSOVERS],
    ) -> Result<Self, eq_dsp::Error> {
        let band_count = band_count.clamp(1, MAX_BANDS);
        let cutoffs_hz = sanitize_cutoffs(raw_cutoffs_hz, band_count, sample_rate);
        let split_count = band_count.saturating_sub(1);

        let mut planner = RealFftPlanner::<f64>::new();
        let r2c = planner.plan_fft_forward(LP_FFT_SIZE);
        let c2r = planner.plan_fft_inverse(LP_FFT_SIZE);

        let mut min_splits = Vec::with_capacity(split_count);
        for (&fc, slope) in cutoffs_hz.iter().zip(slopes).take(split_count) {
            min_splits.push(design_min_phase_split(fc, slope, sample_rate)?);
        }

        let lp_spectra = if split_count > 0 && mode == CrossoverMode::LinearPhase {
            design_linear_phase_spectra(&cutoffs_hz[..split_count], slopes, sample_rate, &*r2c)
        } else {
            Vec::new()
        };

        Ok(Self {
            sample_rate,
            band_count,
            mode,
            slopes,
            cutoffs_hz,
            min_splits,
            lp_spectra,
            r2c,
            c2r,
        })
    }

    /// Exact sample latency of this crossover design.
    #[must_use]
    pub const fn latency(&self) -> usize {
        crossover_latency(self.band_count, self.mode)
    }

    /// Active sorted crossover frequencies.
    #[must_use]
    pub fn active_cutoffs(&self) -> &[f64] {
        &self.cutoffs_hz[..self.band_count.saturating_sub(1)]
    }
}

/// Clamp and strictly order the active crossover frequencies inside `[20 Hz, 0.45 * fs]`.
#[must_use]
pub fn sanitize_cutoffs(raw: [f64; MAX_CROSSOVERS], band_count: usize, sample_rate: f64) -> [f64; MAX_CROSSOVERS] {
    let split_count = band_count.saturating_sub(1).min(MAX_CROSSOVERS);
    let max_hz = (sample_rate * 0.45).max(200.0);
    let mut out = raw;
    for hz in &mut out {
        *hz = hz.clamp(20.0, max_hz);
    }
    // Sort active cutoffs so adjacent bands never invert.
    let active = &mut out[..split_count];
    active.sort_by(f64::total_cmp);
    // Guarantee minimum separation (at least 1.05x ratio) to keep filters clean.
    for i in 1..split_count {
        let min_next = (active[i - 1] * 1.05).min(max_hz);
        if active[i] < min_next {
            active[i] = min_next;
        }
    }
    for i in (1..split_count).rev() {
        out[i - 1] = out[i - 1].min(out[i] / 1.05);
    }
    out
}

/// Build one minimum-phase crossover split using exact bilinear Butterworth
/// sections loaded into `eq-dsp`'s [`PreparedFilter`] and [`FilterProcessor`]
/// (zero heap allocations).
///
/// Bilinear Butterworth pairs guarantee exact Linkwitz-Riley complementary
/// summation `LP_N(z)^2 + (-1)^N HP_N(z)^2 == AP_N(z)` to machine precision
/// across DC through Nyquist for all slopes (6, 12, 24, 36, 48 dB/oct).
fn design_min_phase_split(fc: f64, slope: CrossoverSlope, sample_rate: f64) -> Result<MinPhaseSplitDesign, eq_dsp::Error> {
    let k = libm::tan(PI * (fc / sample_rate).clamp(1e-5, 0.49));
    let identity = BiquadCoefficients::new([1.0, 0.0, 0.0], [1.0, 0.0, 0.0])?;

    let butter1 = || -> Result<(BiquadCoefficients, BiquadCoefficients, BiquadCoefficients), eq_dsp::Error> {
        let norm = 1.0 / (1.0 + k);
        let a1 = (k - 1.0) * norm;
        let lp = BiquadCoefficients::new([k * norm, k * norm, 0.0], [1.0, a1, 0.0])?;
        let hp = BiquadCoefficients::new([norm, -norm, 0.0], [1.0, a1, 0.0])?;
        let ap = BiquadCoefficients::new([a1, 1.0, 0.0], [1.0, a1, 0.0])?;
        Ok((lp, hp, ap))
    };

    let butter2 = |damping: f64| -> Result<(BiquadCoefficients, BiquadCoefficients, BiquadCoefficients), eq_dsp::Error> {
        let k2 = k * k;
        let norm = 1.0 / (1.0 + damping * k + k2);
        let a1 = 2.0 * (k2 - 1.0) * norm;
        let a2 = (1.0 - damping * k + k2) * norm;
        let lp = BiquadCoefficients::new([k2 * norm, 2.0 * k2 * norm, k2 * norm], [1.0, a1, a2])?;
        let hp = BiquadCoefficients::new([norm, -2.0 * norm, norm], [1.0, a1, a2])?;
        let ap = BiquadCoefficients::new([a2, a1, 1.0], [1.0, a1, a2])?;
        Ok((lp, hp, ap))
    };

    if slope == CrossoverSlope::Db6 {
        let (lp1, hp1, _) = butter1()?;
        return Ok(MinPhaseSplitDesign {
            lp: PreparedFilter::from_coefficients(sample_rate, &[lp1])?,
            hp: PreparedFilter::from_coefficients(sample_rate, &[hp1])?,
            allpass: None,
            invert_hp: false,
        });
    }

    let mut lp_half = [identity; 2];
    let mut hp_half = [identity; 2];
    let mut ap_secs = [identity; 2];
    let n: usize = match slope {
        CrossoverSlope::Db6 => 1,
        CrossoverSlope::Db12 => {
            let (l, h, a) = butter1()?;
            lp_half[0] = l;
            hp_half[0] = h;
            ap_secs[0] = a;
            1
        }
        CrossoverSlope::Db24 => {
            let (l, h, a) = butter2(core::f64::consts::SQRT_2)?;
            lp_half[0] = l;
            hp_half[0] = h;
            ap_secs[0] = a;
            1
        }
        CrossoverSlope::Db36 => {
            let (l1, h1, a1) = butter1()?;
            let (l2, h2, a2) = butter2(1.0)?; // 2 * cos(pi/3) = 1.0
            lp_half[0] = l1;
            hp_half[0] = h1;
            ap_secs[0] = a1;
            lp_half[1] = l2;
            hp_half[1] = h2;
            ap_secs[1] = a2;
            2
        }
        CrossoverSlope::Db48 => {
            let d0 = 2.0 * libm::cos(PI / 8.0);
            let d1 = 2.0 * libm::cos(3.0 * PI / 8.0);
            let (l0, h0, a0) = butter2(d0)?;
            let (l1, h1, a1) = butter2(d1)?;
            lp_half[0] = l0;
            hp_half[0] = h0;
            ap_secs[0] = a0;
            lp_half[1] = l1;
            hp_half[1] = h1;
            ap_secs[1] = a1;
            2
        }
    };

    let mut lp_full = [identity; 4];
    let mut hp_full = [identity; 4];
    lp_full[..n].copy_from_slice(&lp_half[..n]);
    lp_full[n..(n + n)].copy_from_slice(&lp_half[..n]);
    hp_full[..n].copy_from_slice(&hp_half[..n]);
    hp_full[n..(n + n)].copy_from_slice(&hp_half[..n]);

    let lp = PreparedFilter::from_coefficients(sample_rate, &lp_full[..n * 2])?;
    let hp = PreparedFilter::from_coefficients(sample_rate, &hp_full[..n * 2])?;
    let allpass = PreparedFilter::from_coefficients(sample_rate, &ap_secs[..n])?;

    let invert_hp = matches!(slope, CrossoverSlope::Db12 | CrossoverSlope::Db36);
    Ok(MinPhaseSplitDesign {
        lp,
        hp,
        allpass: Some(allpass),
        invert_hp,
    })
}

/// A symmetric low-pass at each split. Subtract adjacent outputs to form
/// bands, so moving one split only changes one convolution kernel.
fn design_linear_phase_spectra(
    cutoffs: &[f64],
    slopes: [CrossoverSlope; MAX_CROSSOVERS],
    rate: f64,
    fft: &dyn RealToComplex<f64>,
) -> Vec<Vec<Complex64>> {
    let mut designer = KernelDesigner::new(fft);
    cutoffs
        .iter()
        .zip(slopes)
        .map(|(&hz, slope)| {
            let mut kernel = vec![Complex64::default(); LP_PARTITIONS * LP_BINS];
            designer.write(hz, slope, rate, fft, &mut kernel);
            kernel
        })
        .collect()
}

/// Plans, window and all scratch space are acquired before playback. Only
/// modulated splits need a new response, at most once per convolution hop.
struct KernelDesigner {
    inverse: Arc<dyn ComplexToReal<f64>>,
    spectrum: Vec<Complex64>,
    time: Vec<f64>,
    scratch: Vec<Complex64>,
    window: Vec<f64>,
    part: Vec<f64>,
    forward_scratch: Vec<Complex64>,
}

impl KernelDesigner {
    fn new(fft: &dyn RealToComplex<f64>) -> Self {
        let inverse = RealFftPlanner::new().plan_fft_inverse(DESIGN_FFT_SIZE);
        let window = (0..LP_KERNEL_LEN)
            .map(|n| {
                let x = 2.0 * PI * n as f64 / (LP_KERNEL_LEN - 1) as f64;
                (0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()) / DESIGN_FFT_SIZE as f64
            })
            .collect();
        Self {
            spectrum: inverse.make_input_vec(),
            time: inverse.make_output_vec(),
            scratch: inverse.make_scratch_vec(),
            inverse,
            window,
            part: fft.make_input_vec(),
            forward_scratch: fft.make_scratch_vec(),
        }
    }

    fn write(&mut self, hz: f64, slope: CrossoverSlope, rate: f64, fft: &dyn RealToComplex<f64>, dest: &mut [Complex64]) {
        let scale = rate / (DESIGN_FFT_SIZE as f64 * hz);
        for (i, x) in self.spectrum.iter_mut().enumerate() {
            let ratio = i as f64 * scale;
            *x = Complex64::new(1.0 / (1.0 + ratio.powi(slope.order() as i32)), 0.0);
        }
        self.inverse
            .process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch)
            .expect("prepared inverse FFT dimensions");
        for (p, bins) in dest.as_chunks_mut::<LP_BINS>().0.iter_mut().enumerate() {
            self.part.fill(0.0);
            for (i, x) in self.part[..LP_HOP].iter_mut().enumerate() {
                let n = p * LP_HOP + i;
                if n >= LP_KERNEL_LEN {
                    break;
                }
                *x = self.time[(n + DESIGN_FFT_SIZE - LP_HALF_KERNEL) % DESIGN_FFT_SIZE] * self.window[n];
            }
            fft.process_with_scratch(&mut self.part, bins, &mut self.forward_scratch)
                .expect("prepared partition dimensions");
        }
    }
}

/// Total allpass phase-alignment filters needed for up to 6 bands (1+2+3+4 = 10).
const MAX_ALLPASS_FILTERS: usize = MAX_CROSSOVERS * (MAX_CROSSOVERS - 1) / 2;

#[inline]
const fn ap_index(split: usize, earlier: usize) -> usize {
    split * (split - 1) / 2 + earlier
}

struct MinPhaseBank {
    lp: [FilterProcessor; MAX_CROSSOVERS],
    hp: [FilterProcessor; MAX_CROSSOVERS],
    ap: [FilterProcessor; MAX_ALLPASS_FILTERS],
    has_ap: [bool; MAX_CROSSOVERS],
    invert_hp: [bool; MAX_CROSSOVERS],
}

impl MinPhaseBank {
    fn new_boxed() -> alloc::boxed::Box<Self> {
        alloc::boxed::Box::new(Self {
            lp: core::array::from_fn(|_| FilterProcessor::default()),
            hp: core::array::from_fn(|_| FilterProcessor::default()),
            ap: core::array::from_fn(|_| FilterProcessor::default()),
            has_ap: [false; MAX_CROSSOVERS],
            invert_hp: [false; MAX_CROSSOVERS],
        })
    }
}

struct LinearPhaseState {
    designer: KernelDesigner,
    r2c: Arc<dyn RealToComplex<f64>>,
    c2r: Arc<dyn ComplexToReal<f64>>,
    /// Active partition spectra `[band][partition * LP_BINS + bin]` for `0..MAX_CROSSOVERS`.
    lp_spectra: Vec<Vec<Complex64>>,
    /// Input overlap buffers `[ch][0..LP_HOP]` (previous hop and current hop).
    prev_hop: [[f64; LP_HOP]; 2],
    curr_hop: [[f64; LP_HOP]; 2],
    /// Frequency-domain delay line `[ch][partition][bin]`.
    fdl: [Vec<Vec<Complex64>>; 2],
    fdl_head: usize,
    /// Pre-computed output hop `[band][ch][sample]` for bands `0..MAX_CROSSOVERS`.
    out_hop: [[[f64; LP_HOP]; 2]; MAX_CROSSOVERS],
    hop_pos: usize,
    /// Exact `LINEAR_PHASE_LATENCY`-sample delay line for exact complementary final band.
    dry_delay: [Vec<f64>; 2],
    dry_pos: usize,
    /// Pre-allocated FFT working buffers (no heap allocations during process).
    fft_time: Vec<f64>,
    fft_spec: Vec<Complex64>,
    r2c_scratch: Vec<Complex64>,
    c2r_scratch: Vec<Complex64>,
}

impl LinearPhaseState {
    fn new_boxed(r2c: Arc<dyn RealToComplex<f64>>, c2r: Arc<dyn ComplexToReal<f64>>) -> alloc::boxed::Box<Self> {
        let r2c_scratch = r2c.make_scratch_vec();
        let c2r_scratch = c2r.make_scratch_vec();
        alloc::boxed::Box::new(Self {
            designer: KernelDesigner::new(&*r2c),
            r2c,
            c2r,
            lp_spectra: vec![vec![Complex64::new(0.0, 0.0); LP_PARTITIONS * LP_BINS]; MAX_CROSSOVERS],
            prev_hop: [[0.0; LP_HOP]; 2],
            curr_hop: [[0.0; LP_HOP]; 2],
            fdl: [
                vec![vec![Complex64::new(0.0, 0.0); LP_BINS]; LP_PARTITIONS],
                vec![vec![Complex64::new(0.0, 0.0); LP_BINS]; LP_PARTITIONS],
            ],
            fdl_head: 0,
            out_hop: [[[0.0; LP_HOP]; 2]; MAX_CROSSOVERS],
            hop_pos: 0,
            dry_delay: [vec![0.0; LINEAR_PHASE_LATENCY], vec![0.0; LINEAR_PHASE_LATENCY]],
            dry_pos: 0,
            fft_time: vec![0.0; LP_FFT_SIZE],
            fft_spec: vec![Complex64::new(0.0, 0.0); LP_BINS],
            r2c_scratch,
            c2r_scratch,
        })
    }

    fn reset(&mut self) {
        self.prev_hop = [[0.0; LP_HOP]; 2];
        self.curr_hop = [[0.0; LP_HOP]; 2];
        for ch in 0..2 {
            for part in &mut self.fdl[ch] {
                part.fill(Complex64::new(0.0, 0.0));
            }
            self.dry_delay[ch].fill(0.0);
        }
        self.fdl_head = 0;
        self.out_hop = [[[0.0; LP_HOP]; 2]; MAX_CROSSOVERS];
        self.hop_pos = 0;
        self.dry_pos = 0;
    }

    fn convolve_hop(&mut self, split_count: usize) {
        let inv_n = 1.0 / (LP_FFT_SIZE as f64);

        for ch in 0..2 {
            self.fft_time[..LP_HOP].copy_from_slice(&self.prev_hop[ch]);
            self.fft_time[LP_HOP..LP_FFT_SIZE].copy_from_slice(&self.curr_hop[ch]);
            self.prev_hop[ch].copy_from_slice(&self.curr_hop[ch]);

            let _ = self
                .r2c
                .process_with_scratch(&mut self.fft_time, &mut self.fdl[ch][self.fdl_head], &mut self.r2c_scratch);

            for b in 0..split_count {
                self.fft_spec.fill(Complex64::new(0.0, 0.0));
                for p in 0..LP_PARTITIONS {
                    let fdl_idx = (self.fdl_head + LP_PARTITIONS - p) % LP_PARTITIONS;
                    let x_spec = &self.fdl[ch][fdl_idx];
                    let h_spec = &self.lp_spectra[b][p * LP_BINS..(p + 1) * LP_BINS];
                    for bin in 0..LP_BINS {
                        self.fft_spec[bin] += x_spec[bin] * h_spec[bin];
                    }
                }
                self.fft_spec[0].im = 0.0;
                self.fft_spec[LP_BINS - 1].im = 0.0;

                let _ = self
                    .c2r
                    .process_with_scratch(&mut self.fft_spec, &mut self.fft_time, &mut self.c2r_scratch);

                let dst = &mut self.out_hop[b][ch];
                for (i, slot) in dst.iter_mut().enumerate().take(LP_HOP) {
                    *slot = self.fft_time[LP_HOP + i] * inv_n;
                }
            }
        }

        self.fdl_head = (self.fdl_head + 1) % LP_PARTITIONS;
    }
}

/// Real-time 1–6 band crossover processor. Zero allocation in `apply` and
/// `process_frame`.
pub struct CrossoverProcessor {
    current: [f64; MAX_CROSSOVERS],
    target: [f64; MAX_CROSSOVERS],
    band_count: usize,
    mode: CrossoverMode,
    slopes: [CrossoverSlope; MAX_CROSSOVERS],
    sample_rate: f64,
    cutoffs_hz: [f64; MAX_CROSSOVERS],
    min: alloc::boxed::Box<MinPhaseBank>,
    lin: alloc::boxed::Box<LinearPhaseState>,
}

impl CrossoverProcessor {
    /// Allocate and initialize the crossover processor from a prepared design.
    #[must_use]
    pub fn new(design: &CrossoverDesign) -> Self {
        let mut proc = Self {
            current: design.cutoffs_hz,
            target: design.cutoffs_hz,
            band_count: design.band_count,
            mode: design.mode,
            slopes: design.slopes,
            sample_rate: design.sample_rate,
            cutoffs_hz: design.cutoffs_hz,
            min: MinPhaseBank::new_boxed(),
            lin: LinearPhaseState::new_boxed(Arc::clone(&design.r2c), Arc::clone(&design.c2r)),
        };
        proc.apply(design);
        proc.reset();
        proc
    }

    /// Install a newly prepared design with zero allocation.
    pub fn apply(&mut self, design: &CrossoverDesign) {
        let topology_changed = self.mode != design.mode || self.band_count != design.band_count;
        self.band_count = design.band_count;
        self.mode = design.mode;
        self.slopes = design.slopes;
        self.sample_rate = design.sample_rate;
        self.cutoffs_hz = design.cutoffs_hz;
        self.current = design.cutoffs_hz;
        self.target = design.cutoffs_hz;

        let split_count = design.band_count.saturating_sub(1);
        for (i, split) in design.min_splits.iter().enumerate().take(MAX_CROSSOVERS) {
            self.min.lp[i].install(&split.lp);
            self.min.hp[i].install(&split.hp);
            self.min.invert_hp[i] = split.invert_hp;
            if let Some(ref ap) = split.allpass {
                self.min.has_ap[i] = true;
                for earlier in 0..i {
                    self.min.ap[ap_index(i, earlier)].install(ap);
                }
            } else {
                self.min.has_ap[i] = false;
            }
        }

        if split_count > 0 && design.mode == CrossoverMode::LinearPhase {
            for (b, spec) in design.lp_spectra.iter().enumerate().take(MAX_CROSSOVERS) {
                let len = spec.len().min(LP_PARTITIONS * LP_BINS);
                self.lin.lp_spectra[b][..len].copy_from_slice(&spec[..len]);
            }
        }

        if topology_changed {
            self.reset();
        }
    }

    pub(super) fn set_cutoffs(&mut self, hz: [f64; MAX_CROSSOVERS]) -> [f64; MAX_CROSSOVERS] {
        self.cutoffs_hz = sanitize_cutoffs(hz, self.band_count, self.sample_rate);
        self.cutoffs_hz
    }

    /// Bipolar octave offsets, relative to the unmodulated cutoffs.
    pub fn modulate_cutoffs(&mut self, offsets: &[f64; MAX_CROSSOVERS]) {
        if self.band_count <= 1 {
            return;
        }
        let mut hz = self.cutoffs_hz;
        for (f, d) in hz.iter_mut().zip(offsets).take(self.band_count - 1) {
            if d.abs() > 1e-4 {
                *f *= d.clamp(-2.0, 2.0).exp2();
            }
        }
        self.target = sanitize_cutoffs(hz, self.band_count, self.sample_rate);
        if self.mode == CrossoverMode::LinearPhase {
            return;
        }
        for (i, &fc) in self.target.iter().enumerate().take(self.band_count - 1) {
            if fc == self.current[i] {
                continue;
            }
            self.current[i] = fc;
            if let Ok(split) = design_min_phase_split(fc, self.slopes[i], self.sample_rate) {
                self.min.lp[i].install(&split.lp);
                self.min.hp[i].install(&split.hp);
                if let Some(ref ap) = split.allpass {
                    for earlier in 0..i {
                        self.min.ap[ap_index(i, earlier)].install(ap);
                    }
                }
            }
        }
    }

    /// Exact sample latency of the currently active crossover.
    #[must_use]
    pub const fn latency(&self) -> usize {
        crossover_latency(self.band_count, self.mode)
    }

    #[must_use]
    pub const fn band_count(&self) -> usize {
        self.band_count
    }

    /// Clear all filter and FFT delay histories.
    pub fn reset(&mut self) {
        for i in 0..MAX_CROSSOVERS {
            self.min.lp[i].reset();
            self.min.hp[i].reset();
        }
        for ap in &mut self.min.ap {
            ap.reset();
        }
        self.lin.reset();
    }

    /// Split one stereo input frame into `band_count` stereo band frames in `out[0..band_count]`.
    #[inline]
    pub fn process_frame(&mut self, input: [f64; 2], out: &mut [[f64; 2]; MAX_BANDS]) {
        if self.band_count <= 1 {
            out[0] = input;
            return;
        }

        match self.mode {
            CrossoverMode::MinimumPhase => self.process_min_phase(input, out),
            CrossoverMode::LinearPhase => self.process_linear_phase(input, out),
        }
    }

    #[inline]
    fn process_min_phase(&mut self, input: [f64; 2], out: &mut [[f64; 2]; MAX_BANDS]) {
        let split_count = self.band_count - 1;
        let mut rem = input;

        for split in 0..split_count {
            if self.min.has_ap[split] {
                for (earlier, slot) in out.iter_mut().enumerate().take(split) {
                    *slot = self.min.ap[ap_index(split, earlier)].process_frame(*slot);
                }
            }
            out[split] = self.min.lp[split].process_frame(rem);
            let mut hi = self.min.hp[split].process_frame(rem);
            if self.min.invert_hp[split] {
                hi = [-hi[0], -hi[1]];
            }
            rem = hi;
        }
        out[split_count] = rem;
    }

    #[inline]
    fn process_linear_phase(&mut self, input: [f64; 2], out: &mut [[f64; 2]; MAX_BANDS]) {
        let split_count = self.band_count - 1;
        let lin = &mut *self.lin;

        let delayed = [lin.dry_delay[0][lin.dry_pos], lin.dry_delay[1][lin.dry_pos]];
        lin.dry_delay[0][lin.dry_pos] = input[0];
        lin.dry_delay[1][lin.dry_pos] = input[1];
        lin.dry_pos += 1;
        if lin.dry_pos >= LINEAR_PHASE_LATENCY {
            lin.dry_pos = 0;
        }

        let mut sum = [0.0_f64; 2];
        for (b, slot) in out.iter_mut().enumerate().take(split_count) {
            let frame = [lin.out_hop[b][0][lin.hop_pos], lin.out_hop[b][1][lin.hop_pos]];
            *slot = [frame[0] - sum[0], frame[1] - sum[1]];
            sum = frame;
        }
        out[split_count] = [delayed[0] - sum[0], delayed[1] - sum[1]];

        lin.curr_hop[0][lin.hop_pos] = input[0];
        lin.curr_hop[1][lin.hop_pos] = input[1];
        lin.hop_pos += 1;

        if lin.hop_pos >= LP_HOP {
            lin.hop_pos = 0;
            for i in 0..split_count {
                if self.current[i] != self.target[i] {
                    self.current[i] = self.target[i];
                    lin.designer
                        .write(self.current[i], self.slopes[i], self.sample_rate, &*lin.r2c, &mut lin.lp_spectra[i]);
                }
            }
            lin.convolve_hop(split_count);
        }
    }
}
