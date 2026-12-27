//! Partitioned overlap-save (UPOLS) Linear-Phase EQ engine.
//!
//! Supports all five FabFilter Pro-Q 4 Linear Phase resolutions with exact
//! Pro-Q 4 latencies at 44.1 / 48 kHz (scaling cleanly for 96 / 192 kHz):
//! - `Low`:      3072 samples (B = 1024, H = 2048, 5 partitions, 4097-tap symmetric FIR)
//! - `Medium`:   5120 samples (B = 1024, H = 4096, 9 partitions, 8193-tap symmetric FIR)
//! - `High`:     9216 samples (B = 1024, H = 8192, 17 partitions, 16385-tap symmetric FIR)
//! - `VeryHigh`: 17408 samples (B = 1024, H = 16384, 33 partitions, 32769-tap symmetric FIR)
//! - `Maximum`:  66560 samples (B = 1024, H = 65536, 129 partitions, 131073-tap symmetric FIR)
//!
//! Every FIR kernel is constructed from the zero-phase stereo 2×2 magnitude
//! matrix `[[H_ll, H_lr], [H_rl, H_rr]]` of the static EQ chain (supporting
//! Stereo, Left, Right, Mid, and Side band placements), inverse-FFT'd, circularly
//! centred at `H`, and symmetrised + Kaiser-windowed (`β = 8.0`) so `h[H - d] == h[H + d]`
//! holds to bit precision. Parameter changes crossfade smoothly over one partition
//! (`B` samples) with a raised-cosine ramp, with zero audio-thread allocations.

use std::sync::{Arc, OnceLock};

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::LinearPhaseResolution;
use crate::runtime::band::Placement;
use crate::runtime::chain::EqChain;
use crate::runtime::oversampler::bessel_i0;

/// Base partition size at 44.1 / 48 kHz.
const BASE_PARTITION: usize = 1024;
/// Maximum partitions across all resolutions (`Maximum`: 2 * 64 + 1 = 129).
const MAX_PARTITIONS: usize = 129;
/// Kaiser window beta for linear-phase FIR sidelobe suppression (> 80 dB).
const KAISER_BETA: f64 = 8.0;

#[inline]
const fn rate_scale(sample_rate: f64) -> usize {
    if sample_rate > 144_000.0 {
        4
    } else if sample_rate > 64_000.0 {
        2
    } else {
        1
    }
}

#[inline]
const fn base_half_length(res: LinearPhaseResolution) -> usize {
    match res {
        LinearPhaseResolution::Low => 2_048,
        LinearPhaseResolution::Medium => 4_096,
        LinearPhaseResolution::High => 8_192,
        LinearPhaseResolution::VeryHigh => 16_384,
        LinearPhaseResolution::Maximum => 65_536,
    }
}

#[inline]
const fn partition_count(res: LinearPhaseResolution) -> usize {
    2 * (base_half_length(res) / BASE_PARTITION) + 1
}

/// Shared read-only FFT plans for a given sample-rate scale (`1`, `2`, or `4`).
struct SharedPlans {
    part_fwd: Arc<dyn RealToComplex<f32>>,
    part_inv: Arc<dyn ComplexToReal<f32>>,
    design_inv: [Arc<dyn ComplexToReal<f64>>; 5],
}

fn shared_plans(scale: usize) -> &'static SharedPlans {
    // layout:allow(static) immutable read-only FFT plan tables, initialized once per rate scale
    static PLANS_1X: OnceLock<SharedPlans> = OnceLock::new();
    // layout:allow(static) immutable read-only FFT plan tables, initialized once per rate scale
    static PLANS_2X: OnceLock<SharedPlans> = OnceLock::new();
    // layout:allow(static) immutable read-only FFT plan tables, initialized once per rate scale
    static PLANS_4X: OnceLock<SharedPlans> = OnceLock::new();

    let cell = match scale {
        4 => &PLANS_4X,
        2 => &PLANS_2X,
        _ => &PLANS_1X,
    };
    cell.get_or_init(|| {
        let mut p32 = RealFftPlanner::<f32>::new();
        let part_fft = 2 * BASE_PARTITION * scale;
        let part_fwd = p32.plan_fft_forward(part_fft);
        let part_inv = p32.plan_fft_inverse(part_fft);

        let mut p64 = RealFftPlanner::<f64>::new();
        let design_inv = [
            p64.plan_fft_inverse(2 * base_half_length(LinearPhaseResolution::Low) * scale),
            p64.plan_fft_inverse(2 * base_half_length(LinearPhaseResolution::Medium) * scale),
            p64.plan_fft_inverse(2 * base_half_length(LinearPhaseResolution::High) * scale),
            p64.plan_fft_inverse(2 * base_half_length(LinearPhaseResolution::VeryHigh) * scale),
            p64.plan_fft_inverse(2 * base_half_length(LinearPhaseResolution::Maximum) * scale),
        ];
        SharedPlans {
            part_fwd,
            part_inv,
            design_inv,
        }
    })
}

/// Real 2×2 zero-phase stereo transfer matrix at a single frequency bin.
#[derive(Clone, Copy)]
struct RealStereoMatrix {
    ll: f64,
    lr: f64,
    rl: f64,
    rr: f64,
}

impl RealStereoMatrix {
    const IDENTITY: Self = Self {
        ll: 1.0,
        lr: 0.0,
        rl: 0.0,
        rr: 1.0,
    };

    #[inline]
    fn apply_band(self, mag: f64, placement: Placement) -> Self {
        match placement {
            Placement::Stereo => Self {
                ll: self.ll * mag,
                lr: self.lr * mag,
                rl: self.rl * mag,
                rr: self.rr * mag,
            },
            Placement::Left => Self {
                ll: self.ll * mag,
                lr: self.lr * mag,
                ..self
            },
            Placement::Right => Self {
                rl: self.rl * mag,
                rr: self.rr * mag,
                ..self
            },
            Placement::Mid => {
                let s = 0.5 * (1.0 + mag);
                let d = 0.5 * (mag - 1.0);
                Self {
                    ll: s * self.ll + d * self.rl,
                    lr: s * self.lr + d * self.rr,
                    rl: d * self.ll + s * self.rl,
                    rr: d * self.lr + s * self.rr,
                }
            }
            Placement::Side => {
                let s = 0.5 * (1.0 + mag);
                let d = 0.5 * (1.0 - mag);
                Self {
                    ll: s * self.ll + d * self.rl,
                    lr: s * self.lr + d * self.rr,
                    rl: d * self.ll + s * self.rl,
                    rr: d * self.lr + s * self.rr,
                }
            }
        }
    }
}

/// Preallocated, zero-allocation partitioned linear-phase stereo convolver.
pub struct LinearPhaseEngine {
    sample_rate: f64,
    scale: usize,
    part_size: usize,
    part_bins: usize,
    resolution: LinearPhaseResolution,
    active_parts: usize,
    /// True once audio/kernels have been written (avoids faulting zero pages in ZeroLatency).
    touched: bool,
    /// Pending kernel rebuild flag (rebuilt on next partition boundary with smooth crossfade).
    dirty: bool,
    /// True once at least one kernel has been built for the current resolution.
    kernel_valid: bool,
    /// Stereo routing optimization flags for the current kernel.
    is_mono_curve: bool,
    has_cross: bool,

    // Partition-size overlap-save IO buffers (size = part_size).
    prev_in: [Vec<f32>; 2],
    curr_in: [Vec<f32>; 2],
    out_buf: [Vec<f32>; 2],
    old_out: [Vec<f32>; 2],
    pos: usize,
    /// Half-raised-cosine fade table of length `part_size` (0 → 1).
    fade: Vec<f32>,

    // Frequency-domain delay line: [ch][part * part_bins + bin].
    fdl: [Vec<Complex<f32>>; 2],
    fdl_head: usize,

    // Partitioned kernels [ll, rr, lr, rl], reserved for all resolutions.
    kernels: [Vec<Complex<f32>>; 4],

    // Preallocated scratch for partition FFT/IFFT and kernel synthesis (zero RT alloc).
    part_time: Vec<f32>,
    part_freq: Vec<Complex<f32>>,
    part_fwd_scratch: Vec<Complex<f32>>,
    part_inv_scratch: Vec<Complex<f32>>,
    accum: [Vec<Complex<f32>>; 2],

    design_freq: Vec<Complex<f64>>,
    design_time: Vec<f64>,
    design_scratch: Vec<Complex<f64>>,
    /// Reusable per-bin real stereo matrix for kernel design (length = max_design_bins).
    matrix_bins: Vec<[f64; 4]>,
    /// Reusable symmetric FIR buffer (length = 2 * max_half + 1).
    fir_buf: Vec<f64>,
}

impl LinearPhaseEngine {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let sample_rate = sample_rate.max(1.0);
        let scale = rate_scale(sample_rate);
        let part_size = BASE_PARTITION * scale;
        let part_fft = 2 * part_size;
        let part_bins = part_size + 1;

        let plans = shared_plans(scale);
        let max_half = base_half_length(LinearPhaseResolution::Maximum) * scale;
        let max_design_n = 2 * max_half;
        let max_design_bins = max_half + 1;
        let max_design_scratch = plans.design_inv.iter().map(|p| p.get_scratch_len()).max().unwrap_or(0);

        let fdl_len = MAX_PARTITIONS * part_bins;
        let fade: Vec<f32> = (0..part_size)
            .map(|i| {
                let t = (i as f64 + 0.5) / part_size as f64;
                (0.5 * (1.0 - (core::f64::consts::PI * t).cos())) as f32
            })
            .collect();

        let zero_c32 = Complex::new(0.0_f32, 0.0_f32);
        let zero_c64 = Complex::new(0.0_f64, 0.0_f64);

        Self {
            sample_rate,
            scale,
            part_size,
            part_bins,
            resolution: LinearPhaseResolution::Medium,
            active_parts: partition_count(LinearPhaseResolution::Medium),
            touched: false,
            dirty: true,
            kernel_valid: false,
            is_mono_curve: true,
            has_cross: false,
            prev_in: [vec![0.0; part_size], vec![0.0; part_size]],
            curr_in: [vec![0.0; part_size], vec![0.0; part_size]],
            out_buf: [vec![0.0; part_size], vec![0.0; part_size]],
            old_out: [vec![0.0; part_size], vec![0.0; part_size]],
            pos: 0,
            fade,
            // Reserve the maximum on the control thread. Zero-latency
            // EQ never needs to write these pages. The first linear
            // kernel initializes only the partitions it will read.
            fdl: core::array::from_fn(|_| Vec::with_capacity(fdl_len)),
            fdl_head: 0,
            kernels: core::array::from_fn(|_| Vec::with_capacity(fdl_len)),
            part_time: vec![0.0; part_fft],
            part_freq: vec![zero_c32; part_bins],
            part_fwd_scratch: vec![zero_c32; plans.part_fwd.get_scratch_len()],
            part_inv_scratch: vec![zero_c32; plans.part_inv.get_scratch_len()],
            accum: [vec![zero_c32; part_bins], vec![zero_c32; part_bins]],
            design_freq: Vec::with_capacity(max_design_bins),
            design_time: vec![0.0; max_design_n],
            design_scratch: vec![zero_c64; max_design_scratch],
            matrix_bins: Vec::with_capacity(max_design_bins),
            fir_buf: vec![0.0; max_design_n + 1],
        }
    }

    #[must_use]
    pub const fn resolution(&self) -> LinearPhaseResolution {
        self.resolution
    }

    /// Exact impulse latency in samples for the active resolution (`B + H`).
    #[must_use]
    pub fn latency(&self) -> usize {
        self.resolution.latency_samples(self.sample_rate)
    }

    /// Switch resolution. Clears delay state when the resolution changes so the
    /// new impulse length starts cleanly. Zero allocations.
    pub fn set_resolution(&mut self, res: LinearPhaseResolution) {
        if self.resolution == res {
            return;
        }
        self.resolution = res;
        self.active_parts = partition_count(res);
        self.dirty = true;
        self.kernel_valid = false;
        self.reset();
    }

    /// Mark the FIR kernel dirty so it is rebuilt smoothly on the next block/partition.
    pub const fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Clear audio history without reallocating.
    pub fn reset(&mut self) {
        if !self.touched {
            return;
        }
        for ch in 0..2 {
            self.prev_in[ch].fill(0.0);
            self.curr_in[ch].fill(0.0);
            self.out_buf[ch].fill(0.0);
            self.old_out[ch].fill(0.0);
            self.fdl[ch].fill(Complex::new(0.0, 0.0));
        }
        self.pos = 0;
        self.fdl_head = 0;
    }

    /// Rebuild partitioned symmetric FIR kernels in-place from `chain`'s current
    /// static bands. Zero heap allocations.
    pub fn rebuild_from_chain(&mut self, chain: &EqChain) {
        self.touched = true;
        let res_idx = self.resolution.to_index();
        let half = base_half_length(self.resolution) * self.scale;
        let design_n = 2 * half;
        let design_bins = half + 1;
        let fir_len = design_n + 1;
        let num_parts = partition_count(self.resolution);
        self.active_parts = num_parts;
        // A rebuild at unchanged resolution keeps the entire input
        // history. A resolution change resets it before this point.
        for line in &mut self.fdl {
            line.resize(num_parts * self.part_bins, Complex::new(0., 0.));
        }

        // Determine stereo routing mode across active bands.
        let mut is_mono_curve = true;
        let mut has_cross = false;
        for b in chain.bands() {
            if !b.enabled {
                continue;
            }
            match b.placement {
                Placement::Stereo => {}
                Placement::Left | Placement::Right => {
                    is_mono_curve = false;
                }
                Placement::Mid | Placement::Side => {
                    is_mono_curve = false;
                    has_cross = true;
                }
            }
        }
        self.is_mono_curve = is_mono_curve;
        self.has_cross = has_cross;

        // Evaluate zero-phase real stereo 2x2 transfer matrix at every design bin.
        self.matrix_bins.clear();
        let bin_hz = self.sample_rate / design_n as f64;
        for k in 0..design_bins {
            let hz = k as f64 * bin_hz;
            let mut m = RealStereoMatrix::IDENTITY;
            for b in chain.bands() {
                if !b.enabled {
                    continue;
                }
                let mag = b.magnitude_linear(hz, self.sample_rate);
                m = m.apply_band(mag, b.placement);
            }
            self.matrix_bins.push([m.ll, m.rr, m.lr, m.rl]);
        }

        // Synthesize symmetric windowed FIR kernels and partition-FFT them.
        // Slot order: 0 = ll, 1 = rr, 2 = lr, 3 = rl.
        let active_slots: usize = if is_mono_curve {
            1
        } else if !has_cross {
            2
        } else {
            4
        };
        let plans = shared_plans(self.scale);
        let design_inv = &plans.design_inv[res_idx];
        let part_fwd = &plans.part_fwd;
        let inv_design_n = 1.0 / design_n as f64;
        let inv_part_fft = 1.0_f32 / (2 * self.part_size) as f32;
        let i0_beta = bessel_i0(KAISER_BETA);
        let half_f = half as f64;

        for slot in 0..active_slots {
            // Load real frequency response for this matrix entry.
            self.design_freq.clear();
            self.design_freq
                .extend(self.matrix_bins.iter().map(|bin| Complex::new(bin[slot], 0.)));
            // Inverse real FFT -> circular zero-phase impulse in design_time[0..design_n].
            let _ = design_inv.process_with_scratch(
                &mut self.design_freq[..design_bins],
                &mut self.design_time[..design_n],
                &mut self.design_scratch[..design_inv.get_scratch_len()],
            );

            // Centre at `half`, enforce bit-exact even symmetry, and apply symmetric Kaiser window.
            self.fir_buf[half] = self.design_time[0] * inv_design_n;
            for d in 1..half {
                let r = d as f64 / half_f;
                let w = bessel_i0(KAISER_BETA * (1.0 - r * r).max(0.0).sqrt()) / i0_beta;
                let sym = 0.5 * (self.design_time[d] + self.design_time[design_n - d]) * inv_design_n * w;
                self.fir_buf[half - d] = sym;
                self.fir_buf[half + d] = sym;
            }
            // Edge taps d = half: identical on both ends.
            let edge_w = 1.0 / i0_beta;
            let edge = self.design_time[half] * inv_design_n * edge_w;
            self.fir_buf[0] = edge;
            self.fir_buf[2 * half] = edge;

            // Partition into `num_parts` zero-padded 2*B FFTs with scaling baked in.
            self.kernels[slot].clear();
            for p in 0..num_parts {
                let start = p * self.part_size;
                let end = (start + self.part_size).min(fir_len);
                let count = end.saturating_sub(start);
                self.part_time.fill(0.0);
                for i in 0..count {
                    self.part_time[i] = (self.fir_buf[start + i] as f32) * inv_part_fft;
                }
                let _ = part_fwd.process_with_scratch(&mut self.part_time, &mut self.part_freq, &mut self.part_fwd_scratch);
                self.kernels[slot].extend_from_slice(&self.part_freq);
            }
        }

        self.dirty = false;
        self.kernel_valid = true;
    }

    /// Convolve the current FDL with the active kernels into `dst[0..2][0..part_size]`.
    fn convolve_into(&mut self, into_old: bool) {
        let plans = shared_plans(self.scale);
        let num_parts = self.active_parts;
        let bins = self.part_bins;
        let part_size = self.part_size;

        self.accum[0].fill(Complex::new(0.0, 0.0));
        self.accum[1].fill(Complex::new(0.0, 0.0));

        for p in 0..num_parts {
            let fdl_idx = (self.fdl_head + num_parts - p) % num_parts;
            let f_off = fdl_idx * bins;
            let k_off = p * bins;

            let xl = &self.fdl[0][f_off..f_off + bins];
            let xr = &self.fdl[1][f_off..f_off + bins];
            let h_ll = &self.kernels[0][k_off..k_off + bins];
            let [acc_l, acc_r] = &mut self.accum;

            if self.is_mono_curve {
                for k in 0..bins {
                    let h = h_ll[k];
                    acc_l[k] += h * xl[k];
                    acc_r[k] += h * xr[k];
                }
            } else if !self.has_cross {
                let h_rr = &self.kernels[1][k_off..k_off + bins];
                for k in 0..bins {
                    acc_l[k] += h_ll[k] * xl[k];
                    acc_r[k] += h_rr[k] * xr[k];
                }
            } else {
                let h_rr = &self.kernels[1][k_off..k_off + bins];
                let h_lr = &self.kernels[2][k_off..k_off + bins];
                let h_rl = &self.kernels[3][k_off..k_off + bins];
                for k in 0..bins {
                    let l = xl[k];
                    let r = xr[k];
                    acc_l[k] += h_ll[k] * l + h_lr[k] * r;
                    acc_r[k] += h_rl[k] * l + h_rr[k] * r;
                }
            }
        }

        // Inverse FFT each channel and keep the second half (overlap-save).
        for ch in 0..2 {
            // RealFFT requires purely real DC and Nyquist bins.
            self.accum[ch][0].im = 0.0;
            self.accum[ch][bins - 1].im = 0.0;
            let _ = plans
                .part_inv
                .process_with_scratch(&mut self.accum[ch], &mut self.part_time, &mut self.part_inv_scratch);
            let target = if into_old { &mut self.old_out[ch] } else { &mut self.out_buf[ch] };
            target.copy_from_slice(&self.part_time[part_size..2 * part_size]);
        }
    }

    /// Process a stereo block in-place. Zero heap allocations.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64], chain: &EqChain) {
        self.touched = true;
        if !self.kernel_valid {
            self.rebuild_from_chain(chain);
        }

        let part_size = self.part_size;
        let mut idx = 0;
        let len = left.len().min(right.len());

        while idx < len {
            let chunk = (len - idx).min(part_size - self.pos);
            let p0 = self.pos;
            for i in 0..chunk {
                let sample_l = left[idx + i];
                let sample_r = right[idx + i];
                left[idx + i] = f64::from(self.out_buf[0][p0 + i]);
                right[idx + i] = f64::from(self.out_buf[1][p0 + i]);
                self.curr_in[0][p0 + i] = sample_l as f32;
                self.curr_in[1][p0 + i] = sample_r as f32;
            }
            self.pos += chunk;
            idx += chunk;

            if self.pos == part_size {
                self.step_partition(chain);
                self.pos = 0;
            }
        }
    }

    fn step_partition(&mut self, chain: &EqChain) {
        let plans = shared_plans(self.scale);
        let part_size = self.part_size;
        let bins = self.part_bins;
        let num_parts = self.active_parts;

        // Advance circular FDL head and FFT [prev_in, curr_in] for each channel.
        self.fdl_head = (self.fdl_head + 1) % num_parts;
        let dst_off = self.fdl_head * bins;
        for ch in 0..2 {
            self.part_time[..part_size].copy_from_slice(&self.prev_in[ch]);
            self.part_time[part_size..2 * part_size].copy_from_slice(&self.curr_in[ch]);
            let _ = plans
                .part_fwd
                .process_with_scratch(&mut self.part_time, &mut self.part_freq, &mut self.part_fwd_scratch);
            self.fdl[ch][dst_off..dst_off + bins].copy_from_slice(&self.part_freq);
            self.prev_in[ch].copy_from_slice(&self.curr_in[ch]);
        }

        if self.dirty {
            // Smooth raised-cosine crossfade between old kernel and newly rebuilt kernel.
            self.convolve_into(true);
            self.rebuild_from_chain(chain);
            self.convolve_into(false);
            for ch in 0..2 {
                for i in 0..part_size {
                    let w = self.fade[i];
                    self.out_buf[ch][i] = self.old_out[ch][i] * (1.0 - w) + self.out_buf[ch][i] * w;
                }
            }
        } else {
            self.convolve_into(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_partitions_stay_empty_and_resolution_changes_never_allocate() {
        let mut engine = LinearPhaseEngine::new(48000.);
        assert!(engine.fdl.iter().chain(&engine.kernels).all(Vec::is_empty));
        let chain = EqChain::new();
        let (mut l, mut r) = ([0.; 1024], [0.; 1024]);
        dsp_core::golden::assert_no_alloc(|| {
            for res in [
                LinearPhaseResolution::Maximum,
                LinearPhaseResolution::Low,
                LinearPhaseResolution::Maximum,
            ] {
                engine.set_resolution(res);
                engine.process(&mut l, &mut r, &chain);
                assert_eq!(engine.fdl[0].len(), partition_count(res) * engine.part_bins);
                assert!(engine.fdl.iter().flatten().all(|&x| x == Complex::new(0., 0.)));
                l[0] = 1.;
                engine.process(&mut l, &mut r, &chain);
                l.fill(0.);
                r.fill(0.);
            }
        });
    }
}
