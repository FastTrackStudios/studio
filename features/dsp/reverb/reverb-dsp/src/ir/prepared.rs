//! Pre-FFT'd impulse responses, ready to swap into a partitioned
//! convolver with zero FFT cost on the audio thread.
//!
//! The hard part of changing IRs in real time is the FFT precompute:
//! for a 5 s IR at 48 kHz with a 512-sample partition that's ~470
//! forward FFTs of length 1024. That work belongs on a worker thread.
//! Once it's done, the audio thread just needs to swap the partition
//! vectors and resize its input-history ring.
//!
//! [`PreparedIr`] / [`PreparedIrPair`] are the wire format between the
//! loader thread and the audio thread.

use dsp_core::num;

use std::f64::consts::PI;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

/// Partition size in samples. Sets latency (BLOCK / `sample_rate`) and
/// per-block FFT size (2 × BLOCK). 512 → ~10.7 ms @ 48 kHz.
pub const BLOCK: usize = 512;
/// FFT frame size for overlap-save. Must be 2 × BLOCK.
pub const FFT_LEN: usize = BLOCK * 2;
/// Number of complex bins in each real FFT result.
pub const SPECTRUM_LEN: usize = FFT_LEN / 2 + 1;

/// Lay one partition of an IR out for its transform: the taps, then
/// silence. The convolver transforms the block before and the block with
/// it, and keeps the second half of the product, which is the half that
/// hasn't wrapped round. With the taps in the second half instead, what is
/// kept is the wrapped half: some of the output 1024 samples later than the
/// rest (#1670).
pub(crate) fn write_partition(padded: &mut [f64; FFT_LEN], taps: &[f64]) {
    padded.fill(0.0);
    for (to, tap) in padded.iter_mut().zip(taps.iter().take(BLOCK)) {
        *to = *tap;
    }
}

/// The most `ir` turns any one frequency up by: at least that, and at most
/// 1.09 times it. 0 for an empty IR. Allocates, and transforms four times the
/// IR's length: a background thread's work, as preparing it is.
///
/// The transform sees the response at its own frequencies only. Between two
/// of them the response of `len` taps rises above the higher by no more than
/// `1 / cos(π (len − 1) / 2N)`, `N` the transform's length: a trigonometric
/// polynomial of degree `(len − 1) / 2`, held at `N` even points (Ehlich and
/// Zeller, 1964).
#[must_use]
pub(crate) fn strongest(ir: &[f64]) -> f64 {
    if ir.is_empty() {
        return 0.0;
    }
    let padded_len = ir.len().saturating_mul(4).next_power_of_two();
    // A planner of its own: a worker's lives as long as the app, and would
    // hold on to the tables of every length it met.
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(padded_len);
    let mut padded = fft.make_input_vec();
    for (to, tap) in padded.iter_mut().zip(ir) {
        *to = *tap;
    }
    let mut spectrum = fft.make_output_vec();
    if fft.process(&mut padded, &mut spectrum).is_err() {
        // Can't happen with the lengths it gave; the taps' sum is a bound too.
        return ir.iter().map(|tap| tap.abs()).sum();
    }
    let highest = spectrum.iter().map(|bin| bin.norm_sqr()).fold(0.0, f64::max).sqrt();
    let between = PI * num::count_to_f64(ir.len().saturating_sub(1)) / (2.0 * num::count_to_f64(padded_len));
    highest / between.cos()
}

/// Single-channel pre-FFT'd IR.
#[derive(Clone)]
pub struct PreparedIr {
    /// One `Vec<Complex>` per partition. Length = `ceil(ir_len / BLOCK)`.
    pub partitions: Vec<Vec<Complex<f64>>>,
    /// Compensation gain to apply to the IFFT output.
    pub gain: f64,
    /// The most the IR, played with `gain`, turns any one frequency up by
    /// (an upper bound, [`strongest`]). What feeds its output back divides
    /// by this, or it doesn't fade.
    pub peak: f64,
    /// Original IR length in samples (for diagnostics / UI).
    pub original_len: usize,
}

impl PreparedIr {
    /// Empty IR — convolver will produce silence.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            partitions: Vec::new(),
            gain: 1.0,
            peak: 0.0,
            original_len: 0,
        }
    }

    #[must_use]
    pub const fn num_partitions(&self) -> usize {
        self.partitions.len()
    }

    /// Build a `PreparedIr` from time-domain samples. Allocates and
    /// FFTs every partition — heavy work, meant for a background thread.
    #[must_use]
    pub fn build(ir: &[f64]) -> Self {
        let mut planner = RealFftPlanner::<f64>::new();
        Self::build_with_planner(ir, &mut planner)
    }

    /// Same as [`Self::build`] but reuses an existing planner — useful
    /// inside loops or long-lived workers that prepare many IRs.
    ///
    /// # Panics
    ///
    /// Panics if the FFT computation fails.
    pub fn build_with_planner(ir: &[f64], planner: &mut RealFftPlanner<f64>) -> Self {
        let mut prepared = Self::build_unmeasured(ir, planner);
        prepared.peak = prepared.gain * num::count_to_f64(FFT_LEN) * strongest(ir);
        prepared
    }

    /// [`Self::build_with_planner`] with `peak` left at 0, for an IR whose
    /// peak is known without measuring it.
    pub(crate) fn build_unmeasured(ir: &[f64], planner: &mut RealFftPlanner<f64>) -> Self {
        if ir.is_empty() {
            return Self::empty();
        }

        let fft_fwd = planner.plan_fft_forward(FFT_LEN);
        let num_partitions = ir.len().div_ceil(BLOCK);

        let mut partitions = Vec::with_capacity(num_partitions);
        let mut padded = [0.0_f64; FFT_LEN];

        for p in 0..num_partitions {
            let start = p.saturating_mul(BLOCK);
            let end = start.saturating_add(BLOCK).min(ir.len());

            write_partition(&mut padded, ir.get(start..end).unwrap_or_default());

            let mut spec = vec![Complex::new(0.0, 0.0); SPECTRUM_LEN];
            // process() uses its input as scratch: hand it a copy.
            let mut input = padded;
            #[expect(
                clippy::expect_used,
                reason = "IR preparation, not the render path; buffer lengths are \
                          fixed at construction so this cannot fail, and a silently \
                          zeroed partition would be a worse failure than a panic"
            )]
            fft_fwd.process(&mut input, &mut spec).expect("FFT failed");
            partitions.push(spec);
        }

        let ir_energy: f64 = ir.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
        let gain = 1.0 / (num::count_to_f64(FFT_LEN) * ir_energy * 0.5).max(1.0);

        Self {
            partitions,
            gain,
            peak: 0.0,
            original_len: ir.len(),
        }
    }
}

/// Stereo bundle ready to ship to the audio thread.
#[derive(Clone)]
pub struct PreparedIrPair {
    pub left: PreparedIr,
    pub right: PreparedIr,
    /// Destination IR slot (dual-IR morph). Defaults to A.
    pub slot: crate::algorithm::IrSlot,
    /// True when this pair is the return leg of an Impulse-param
    /// re-preparation — the receiver must swap WITHOUT resetting
    /// impulse params or marking a user IR as loaded.
    pub reshape: bool,
    /// The un-shaped time-domain IR, carried along so the Impulse
    /// engine can re-shape later without re-decoding from disk.
    /// `Arc` so audio-thread clones are allocation-free.
    #[expect(
        clippy::type_complexity,
        reason = "IR payload tuple is load-bearing: \
                                                 Arc-wrapped vecs for audio-thread \
                                                 allocation-free sharing"
    )]
    pub raw: Option<(std::sync::Arc<Vec<f64>>, std::sync::Arc<Vec<f64>>)>,
    /// True-stereo cross legs (L→R, R→L), prepared. `None` = plain
    /// stereo. Boxed so the common case stays small.
    pub cross: Option<Box<(PreparedIr, PreparedIr)>>,
    /// Un-shaped cross originals, mirroring `raw`.
    #[expect(
        clippy::type_complexity,
        reason = "IR payload tuple is load-bearing: \
                                                 Arc-wrapped vecs for audio-thread \
                                                 allocation-free sharing"
    )]
    pub cross_raw: Option<(std::sync::Arc<Vec<f64>>, std::sync::Arc<Vec<f64>>)>,
}

impl PreparedIrPair {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            left: PreparedIr::empty(),
            right: PreparedIr::empty(),
            slot: crate::algorithm::IrSlot::A,
            reshape: false,
            raw: None,
            cross: None,
            cross_raw: None,
        }
    }

    /// Build a stereo prepared IR using a single planner instance.
    /// Slot A, not a reshape, no raw retention — use the field syntax
    /// to override.
    #[must_use]
    pub fn build(left: &[f64], right: &[f64]) -> Self {
        let mut planner = RealFftPlanner::<f64>::new();
        Self {
            left: PreparedIr::build_with_planner(left, &mut planner),
            right: PreparedIr::build_with_planner(right, &mut planner),
            slot: crate::algorithm::IrSlot::A,
            reshape: false,
            raw: None,
            cross: None,
            cross_raw: None,
        }
    }
}

/// Buffers displaced by an audio-thread IR swap, routed to a worker for
/// deallocation (dropping them on the audio thread would free there).
/// Dropping the enum is the disposal.
pub enum IrTrash {
    Prepared(PreparedIr),
    Raw(std::sync::Arc<Vec<f64>>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp_core::golden::signal::{noise, widen};

    /// The response's magnitude at `points` frequencies up to half the rate,
    /// each summed tap by tap: the strongest.
    fn dense(ir: &[f64], points: usize) -> f64 {
        (0..=points)
            .map(|k| {
                let w = PI * num::count_to_f64(k) / num::count_to_f64(points);
                let turn = Complex::from_polar(1.0, w);
                ir.iter().rev().fold(Complex::new(0.0, 0.0), |sum, tap| sum * turn + *tap).norm()
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn the_strongest_frequency_is_never_understated_and_hardly_over() {
        let tone =
            |hz: f64, len: usize| -> Vec<f64> { (0..len).map(|n| (2.0 * PI * hz * num::count_to_f64(n) / 48_000.0).sin()).collect() };
        let mut two_taps = vec![0.0; 64];
        two_taps[0] = 1.0;
        two_taps[37] = -0.8;
        let irs: [(&str, Vec<f64>); 9] = [
            ("one tap", vec![0.0, 0.0, -0.7, 0.0]),
            ("length 1", vec![0.3]),
            ("length 2", vec![1.0, -1.0]),
            ("two taps", two_taps),
            ("noise", widen(&noise(1000, 7))),
            ("noise, a power of two long", widen(&noise(1024, 8))),
            // Bins of the 4096 the transform takes are 11.7 Hz apart.
            ("a tone on a bin", tone(937.5, 1024)),
            ("a tone between bins", tone(943.359_375, 1024)),
            ("a tone between bins, an odd length", tone(5_005.0, 777)),
        ];
        for (name, ir) in irs {
            let (bound, dense) = (strongest(&ir), dense(&ir, 1 << 15));
            assert!(bound >= dense * (1.0 - 1e-12), "{name}: {bound} is under {dense}");
            assert!(bound <= dense * 1.09, "{name}: {bound} is far over {dense}");
        }
        assert_eq!(strongest(&[]).to_bits(), 0.0_f64.to_bits());
        assert_eq!(PreparedIr::build(&[]).peak.to_bits(), 0.0_f64.to_bits());
    }

    /// With the make-up gain in it: a lone tap comes out twice as loud.
    #[test]
    fn the_peak_is_of_the_ir_as_it_is_played() {
        let mut ir = vec![0.0; 700];
        ir[600] = 0.25;
        let peak = PreparedIr::build(&ir).peak;
        assert!((2.0..2.0 * 1.09).contains(&peak), "{peak}");
    }
}
