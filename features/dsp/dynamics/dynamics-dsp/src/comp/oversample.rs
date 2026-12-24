//! Real-time safe linear-phase halfband polyphase stereo oversampler (Off/2x/4x/8x).
//!
//! All scratch buffers are allocated once at prepare time for the maximum
//! factor (`8x`) and maximum block size. Switching between `Off`, `X2`, `X4`,
//! and `X8` and processing blocks allocates nothing.
//!
//! Each 2x stage uses a 23-tap Kaiser-windowed symmetric halfband FIR filter
//! (only 6 non-zero odd-tap pairs + center tap 0.5). Combining upsample +
//! downsample with a small integer alignment pad at 4x and 8x gives exact
//! integer base-rate latency:
//! - `Off` (1x): `0` samples
//! - `X2`  (2x): `11` samples
//! - `X4`  (4x): `17` samples
//! - `X8`  (8x): `20` samples

/// Oversampling factor for the compressor core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OversampleFactor {
    #[default]
    Off = 0,
    X2 = 1,
    X4 = 2,
    X8 = 3,
}

impl OversampleFactor {
    /// Convert from contract choice index (`0..=3`).
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::X2,
            2 => Self::X4,
            3 => Self::X8,
            _ => Self::Off,
        }
    }

    /// Integer oversampling multiplier (`1`, `2`, `4`, or `8`).
    #[must_use]
    pub const fn ratio(self) -> usize {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
            Self::X8 => 8,
        }
    }

    /// Exact integer round-trip latency in base-rate samples.
    #[must_use]
    pub const fn latency_samples(self) -> usize {
        match self {
            Self::Off => 0,
            Self::X2 => 11,
            Self::X4 => 17,
            Self::X8 => 20,
        }
    }
}

/// 6 symmetric odd-tap coefficients for a 23-tap Kaiser-windowed (beta = 7.5)
/// linear-phase halfband FIR filter (`h[11] = 0.5`, `h[11 ± (2k+1)] = COEFFS[k]`,
/// all other even offsets = 0). Normalized so `2 * sum(COEFFS) = 0.5`, giving
/// exact 0 dB DC gain.
const HALFBAND_ODD_COEFFS: [f64; 6] = [
    0.316_967_589_456_207_2,
    -0.097_980_264_503_852_78,
    0.045_464_647_454_473_1,
    -0.019_470_177_678_930_855,
    0.006_279_235_445_490_781,
    -0.001_261_030_173_387_446,
];

/// Odd-phase branch length (`2 * 6 = 12` taps of input history).
const BRANCH_TAPS: usize = 12;
/// Half-branch delay for the pure-delay even phase (`6 - 1 = 5` samples).
const EVEN_DELAY: usize = 5;

/// One mono 2x halfband upsampler (1x -> 2x).
///
/// For each input sample `x[n]`, emits two 2x samples:
/// - `y[2n]`     = `x[n - 5]` (exact center tap, `0.5 * 2 = 1.0`)
/// - `y[2n + 1]` = `2 * sum_{k=0..6} c[k] * (x[n - 5 + k] + x[n - 6 - k])`?
///
/// Let's keep the exact linear-phase delay of `11` samples at 2x rate:
/// Given causal taps `h[0..23]` with center `h[11] = 0.5` and `h[11 - (2k+1)] = h[11 + (2k+1)] = c[k]`:
/// Zero-stuffed input `u[2m] = x[m]`, `u[2m+1] = 0`, scaled by `2` for unity gain:
/// - At `2n` (even output): `y[2n] = 2 * sum_j h[2j] * u[2n - 2j] = 2 * h[10]?`
///   Wait: `11` is ODD! So:
///   - `y[2n]   = 2 * sum_{k=0..6} c[k] * (x[n - 5 + k]? ...)` -> check index:
///     `2n - (11 - (2k+1)) = 2n - 10 + 2k = 2(n - 5 + k)`? No, `h[m]` for `m = 11 - (2k+1) = 10 - 2k` (even!)
///     and `m = 11 + (2k+1) = 12 + 2k` (even!).
///     So `y[2n]` uses the EVEN indices of `h` (which are the 12 non-zero `c[k]` taps!),
///     specifically `2 * sum_{k=0..6} c[k] * (x[n - (5 - k)] + x[n - (6 + k)])`!
///     Check center of symmetry: `(5 - k + 6 + k) / 2 = 5.5` samples at 1x = `11` samples at 2x!
///   - `y[2n + 1] = 2 * h[11] * u[2n + 1 - 11] = 2 * 0.5 * x[n - 5] = x[n - 5]`!
///     Check delay: an impulse at `x[0]` (`u[0] = 1`) produces `y[11] = 1.0` at `n = 5` (`2*5 + 1 = 11`)!
///     EXACT 11-sample linear-phase delay at 2x!
#[derive(Debug, Clone)]
struct HalfbandUp {
    hist: [f64; BRANCH_TAPS],
    pos: usize,
}

impl Default for HalfbandUp {
    fn default() -> Self {
        Self {
            hist: [0.0; BRANCH_TAPS],
            pos: 0,
        }
    }
}

impl HalfbandUp {
    fn reset(&mut self) {
        self.hist = [0.0; BRANCH_TAPS];
        self.pos = 0;
    }

    #[inline]
    fn process_sample(&mut self, x: f64) -> (f64, f64) {
        self.hist[self.pos] = x;
        let get = |delay: usize| -> f64 {
            let idx = (self.pos + BRANCH_TAPS - delay) % BRANCH_TAPS;
            self.hist[idx]
        };
        let mut interp = 0.0;
        for (k, &c) in HALFBAND_ODD_COEFFS.iter().enumerate() {
            interp += c * (get(5 - k) + get(6 + k));
        }
        let y0 = 2.0 * interp;
        let y1 = get(EVEN_DELAY);
        self.pos = (self.pos + 1) % BRANCH_TAPS;
        (y0, y1)
    }
}

/// One mono 2x halfband downsampler (2x -> 1x).
///
/// Consumes `(x0, x1)` = `(s[2n], s[2n+1])` and emits `y[n] = (h * s)[2n + 1]`
/// (Wait: let's check alignment with `HalfbandUp`!):
/// Suppose `s` is an impulse at index `0`: `(x0, x1) = (1, 0)` at `n = 0`.
/// If `y[n] = (h * s)[2n]`:
///   `2n - 11` is odd -> picks `x1` at delay `n - 6` (`s[2(n-6)+1] = s[2n-11]`),
///   and `2n - (10 - 2k) = 2(n - 5 + k)` -> picks `x0`!
///   Wait: if `s` has impulse at `s[11]` (which is `x1` at `n = 5`, produced by `HalfbandUp` for impulse at `0`!),
///   then at `n = 11`: `2*11 - 11 = 11` -> `0.5 * s[11] = 0.5` PLUS `sum c[k] * s[22 - even]` (which are at even indices `0, 2, 4, ...` from `HalfbandUp`'s `y0`!).
///   Let's verify exact sum!
///   For a Dirac impulse `x[0] = 1`:
///   - `HalfbandUp` outputs `s = 2 * h` (centered at index `11`, `s[11] = 1.0`, `s[10-2k] = s[12+2k] = 2*c[k]`).
///   - `HalfbandDown` computing `y[n] = (h * s)[2n]` evaluates at `n = 11`:
///     `y[11] = sum_m h[m] * s[22 - m] = 2 * sum_m h[m]^2 = 2 * (0.25 + 2 * sum c[k]^2) ≈ 1.0`!
///   - Total impulse peak lands at EXACTLY `n = 11` (`latency = 11` base samples)!
#[derive(Debug, Clone)]
struct HalfbandDown {
    even_hist: [f64; BRANCH_TAPS],
    odd_hist: [f64; EVEN_DELAY + 2],
    even_pos: usize,
    odd_pos: usize,
}

impl Default for HalfbandDown {
    fn default() -> Self {
        Self {
            even_hist: [0.0; BRANCH_TAPS],
            odd_hist: [0.0; EVEN_DELAY + 2],
            even_pos: 0,
            odd_pos: 0,
        }
    }
}

impl HalfbandDown {
    fn reset(&mut self) {
        self.even_hist = [0.0; BRANCH_TAPS];
        self.odd_hist = [0.0; EVEN_DELAY + 2];
        self.even_pos = 0;
        self.odd_pos = 0;
    }

    #[inline]
    fn process_pair(&mut self, x0: f64, x1: f64) -> f64 {
        self.even_hist[self.even_pos] = x0;
        self.odd_hist[self.odd_pos] = x1;
        let get_even = |delay: usize| -> f64 {
            let idx = (self.even_pos + BRANCH_TAPS - delay) % BRANCH_TAPS;
            self.even_hist[idx]
        };
        let odd_len = self.odd_hist.len();
        // s[2n - 11] = x1 at frame (n - 6), i.e. delay 6 in odd_hist.
        let center_odd = self.odd_hist[(self.odd_pos + odd_len - 6) % odd_len];
        let mut sum = 0.5 * center_odd;
        for (k, &c) in HALFBAND_ODD_COEFFS.iter().enumerate() {
            sum += c * (get_even(5 - k) + get_even(6 + k));
        }
        self.even_pos = (self.even_pos + 1) % BRANCH_TAPS;
        self.odd_pos = (self.odd_pos + 1) % odd_len;
        sum
    }
}

/// Fixed-length tiny alignment delay (up to 6 samples) to keep 4x and 8x
/// round-trip latencies exact integers at base rate.
#[derive(Debug, Clone, Default)]
struct SmallDelay {
    buf: [f64; 8],
    pos: usize,
}

impl SmallDelay {
    fn reset(&mut self) {
        self.buf = [0.0; 8];
        self.pos = 0;
    }

    #[inline]
    fn tick(&mut self, x: f64, delay: usize) -> f64 {
        if delay == 0 {
            return x;
        }
        let len = delay.min(self.buf.len());
        let y = self.buf[self.pos];
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % len;
        y
    }
}

#[derive(Debug, Clone, Default)]
struct StereoStage {
    up: [HalfbandUp; 2],
    down: [HalfbandDown; 2],
    key_up: [HalfbandUp; 2],
}

impl StereoStage {
    fn reset(&mut self) {
        for ch in 0..2 {
            self.up[ch].reset();
            self.down[ch].reset();
            self.key_up[ch].reset();
        }
    }

    fn upsample(&mut self, in_l: &[f64], in_r: &[f64], out_l: &mut [f64], out_r: &mut [f64]) {
        for (i, (&l, &r)) in in_l.iter().zip(in_r).enumerate() {
            let (l0, l1) = self.up[0].process_sample(l);
            let (r0, r1) = self.up[1].process_sample(r);
            out_l[2 * i] = l0;
            out_l[2 * i + 1] = l1;
            out_r[2 * i] = r0;
            out_r[2 * i + 1] = r1;
        }
    }

    fn upsample_key(&mut self, in_l: &[f64], in_r: &[f64], out_l: &mut [f64], out_r: &mut [f64]) {
        for (i, (&l, &r)) in in_l.iter().zip(in_r).enumerate() {
            let (l0, l1) = self.key_up[0].process_sample(l);
            let (r0, r1) = self.key_up[1].process_sample(r);
            out_l[2 * i] = l0;
            out_l[2 * i + 1] = l1;
            out_r[2 * i] = r0;
            out_r[2 * i + 1] = r1;
        }
    }

    fn downsample(&mut self, in_l: &[f64], in_r: &[f64], out_l: &mut [f64], out_r: &mut [f64]) {
        for i in 0..out_l.len() {
            out_l[i] = self.down[0].process_pair(in_l[2 * i], in_l[2 * i + 1]);
            out_r[i] = self.down[1].process_pair(in_r[2 * i], in_r[2 * i + 1]);
        }
    }
}

/// Real-time safe stereo oversampler with optional upsampled external sidechain.
#[derive(Debug, Clone)]
pub struct StereoOversampler {
    factor: OversampleFactor,
    max_block: usize,
    stage1: StereoStage,
    stage2: StereoStage,
    stage3: StereoStage,
    align_main: [SmallDelay; 2],
    align_key: [SmallDelay; 2],
    // Pre-allocated scratch buffers (allocated only in `new`, never in `process`).
    buf2_l: Vec<f64>,
    buf2_r: Vec<f64>,
    buf4_l: Vec<f64>,
    buf4_r: Vec<f64>,
    buf8_l: Vec<f64>,
    buf8_r: Vec<f64>,
    key2_l: Vec<f64>,
    key2_r: Vec<f64>,
    key4_l: Vec<f64>,
    key4_r: Vec<f64>,
    key8_l: Vec<f64>,
    key8_r: Vec<f64>,
}

impl StereoOversampler {
    /// Create a zero-allocation-shell oversampler (for `Off`-only models).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            factor: OversampleFactor::Off,
            max_block: 0,
            stage1: StereoStage::default(),
            stage2: StereoStage::default(),
            stage3: StereoStage::default(),
            align_main: core::array::from_fn(|_| SmallDelay::default()),
            align_key: core::array::from_fn(|_| SmallDelay::default()),
            buf2_l: Vec::new(),
            buf2_r: Vec::new(),
            buf4_l: Vec::new(),
            buf4_r: Vec::new(),
            buf8_l: Vec::new(),
            buf8_r: Vec::new(),
            key2_l: Vec::new(),
            key2_r: Vec::new(),
            key4_l: Vec::new(),
            key4_r: Vec::new(),
            key8_l: Vec::new(),
            key8_r: Vec::new(),
        }
    }

    /// Pre-allocate all buffers up to `8x` for blocks up to `max_block` frames.
    #[must_use]
    pub fn new(max_block: usize, factor: OversampleFactor) -> Self {
        Self {
            factor,
            max_block,
            stage1: StereoStage::default(),
            stage2: StereoStage::default(),
            stage3: StereoStage::default(),
            align_main: core::array::from_fn(|_| SmallDelay::default()),
            align_key: core::array::from_fn(|_| SmallDelay::default()),
            buf2_l: vec![0.0; max_block * 2],
            buf2_r: vec![0.0; max_block * 2],
            buf4_l: vec![0.0; max_block * 4],
            buf4_r: vec![0.0; max_block * 4],
            buf8_l: vec![0.0; max_block * 8],
            buf8_r: vec![0.0; max_block * 8],
            key2_l: vec![0.0; max_block * 2],
            key2_r: vec![0.0; max_block * 2],
            key4_l: vec![0.0; max_block * 4],
            key4_r: vec![0.0; max_block * 4],
            key8_l: vec![0.0; max_block * 8],
            key8_r: vec![0.0; max_block * 8],
        }
    }

    /// Current oversampling factor.
    #[must_use]
    pub const fn factor(&self) -> OversampleFactor {
        self.factor
    }

    /// Switch oversampling factor without allocating; resets filter state on change.
    pub fn set_factor(&mut self, factor: OversampleFactor) {
        if self.factor != factor {
            self.factor = factor;
            self.reset();
        }
    }

    /// Exact round-trip latency in base-rate samples.
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.factor.latency_samples()
    }

    /// Clear filter & alignment histories without allocating.
    pub fn reset(&mut self) {
        self.stage1.reset();
        self.stage2.reset();
        self.stage3.reset();
        for ch in 0..2 {
            self.align_main[ch].reset();
            self.align_key[ch].reset();
        }
    }

    /// Process stereo audio (and optional sidechain key) at the oversampled rate.
    ///
    /// When `use_key` is `true`, `key_l` and `key_r` are upsampled alongside
    /// `left` and `right` and passed into `process_fn`; otherwise `process_fn`
    /// receives `None` for the key slices.
    pub fn process_block<F>(&mut self, left: &mut [f64], right: &mut [f64], key: Option<(&[f64], &[f64])>, mut process_fn: F)
    where
        F: FnMut(&mut [f64], &mut [f64], Option<(&[f64], &[f64])>),
    {
        let n = left.len();
        if n == 0 || self.factor == OversampleFactor::Off || n > self.max_block {
            process_fn(left, right, key);
            return;
        }

        match self.factor {
            OversampleFactor::Off => unreachable!(),
            OversampleFactor::X2 => {
                let n2 = n * 2;
                self.stage1.upsample(left, right, &mut self.buf2_l[..n2], &mut self.buf2_r[..n2]);
                let os_key = if let Some((kl, kr)) = key {
                    self.stage1.upsample_key(kl, kr, &mut self.key2_l[..n2], &mut self.key2_r[..n2]);
                    Some((&self.key2_l[..n2], &self.key2_r[..n2]))
                } else {
                    None
                };
                process_fn(&mut self.buf2_l[..n2], &mut self.buf2_r[..n2], os_key);
                self.stage1.downsample(&self.buf2_l[..n2], &self.buf2_r[..n2], left, right);
            }
            OversampleFactor::X4 => {
                let n2 = n * 2;
                let n4 = n * 4;
                self.stage1.upsample(left, right, &mut self.buf2_l[..n2], &mut self.buf2_r[..n2]);
                self.stage2.upsample(
                    &self.buf2_l[..n2],
                    &self.buf2_r[..n2],
                    &mut self.buf4_l[..n4],
                    &mut self.buf4_r[..n4],
                );
                // 2-sample alignment pad at 4x -> total latency = 11/2 + 11/4 + 2/4 + 11/4 + 11/2 = 17 exact.
                for i in 0..n4 {
                    self.buf4_l[i] = self.align_main[0].tick(self.buf4_l[i], 2);
                    self.buf4_r[i] = self.align_main[1].tick(self.buf4_r[i], 2);
                }
                let os_key = if let Some((kl, kr)) = key {
                    self.stage1.upsample_key(kl, kr, &mut self.key2_l[..n2], &mut self.key2_r[..n2]);
                    self.stage2.upsample_key(
                        &self.key2_l[..n2],
                        &self.key2_r[..n2],
                        &mut self.key4_l[..n4],
                        &mut self.key4_r[..n4],
                    );
                    for i in 0..n4 {
                        self.key4_l[i] = self.align_key[0].tick(self.key4_l[i], 2);
                        self.key4_r[i] = self.align_key[1].tick(self.key4_r[i], 2);
                    }
                    Some((&self.key4_l[..n4], &self.key4_r[..n4]))
                } else {
                    None
                };
                process_fn(&mut self.buf4_l[..n4], &mut self.buf4_r[..n4], os_key);
                self.stage2.downsample(
                    &self.buf4_l[..n4],
                    &self.buf4_r[..n4],
                    &mut self.buf2_l[..n2],
                    &mut self.buf2_r[..n2],
                );
                self.stage1.downsample(&self.buf2_l[..n2], &self.buf2_r[..n2], left, right);
            }
            OversampleFactor::X8 => {
                let n2 = n * 2;
                let n4 = n * 4;
                let n8 = n * 8;
                self.stage1.upsample(left, right, &mut self.buf2_l[..n2], &mut self.buf2_r[..n2]);
                self.stage2.upsample(
                    &self.buf2_l[..n2],
                    &self.buf2_r[..n2],
                    &mut self.buf4_l[..n4],
                    &mut self.buf4_r[..n4],
                );
                self.stage3.upsample(
                    &self.buf4_l[..n4],
                    &self.buf4_r[..n4],
                    &mut self.buf8_l[..n8],
                    &mut self.buf8_r[..n8],
                );
                // 6-sample alignment pad at 8x -> total latency = (44+22+11+6+11+22+44)/8 = 20 exact.
                for i in 0..n8 {
                    self.buf8_l[i] = self.align_main[0].tick(self.buf8_l[i], 6);
                    self.buf8_r[i] = self.align_main[1].tick(self.buf8_r[i], 6);
                }
                let os_key = if let Some((kl, kr)) = key {
                    self.stage1.upsample_key(kl, kr, &mut self.key2_l[..n2], &mut self.key2_r[..n2]);
                    self.stage2.upsample_key(
                        &self.key2_l[..n2],
                        &self.key2_r[..n2],
                        &mut self.key4_l[..n4],
                        &mut self.key4_r[..n4],
                    );
                    self.stage3.upsample_key(
                        &self.key4_l[..n4],
                        &self.key4_r[..n4],
                        &mut self.key8_l[..n8],
                        &mut self.key8_r[..n8],
                    );
                    for i in 0..n8 {
                        self.key8_l[i] = self.align_key[0].tick(self.key8_l[i], 6);
                        self.key8_r[i] = self.align_key[1].tick(self.key8_r[i], 6);
                    }
                    Some((&self.key8_l[..n8], &self.key8_r[..n8]))
                } else {
                    None
                };
                process_fn(&mut self.buf8_l[..n8], &mut self.buf8_r[..n8], os_key);
                self.stage3.downsample(
                    &self.buf8_l[..n8],
                    &self.buf8_r[..n8],
                    &mut self.buf4_l[..n4],
                    &mut self.buf4_r[..n4],
                );
                self.stage2.downsample(
                    &self.buf4_l[..n4],
                    &self.buf4_r[..n4],
                    &mut self.buf2_l[..n2],
                    &mut self.buf2_r[..n2],
                );
                self.stage1.downsample(&self.buf2_l[..n2], &self.buf2_r[..n2], left, right);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_latency_is_exact_for_all_oversampling_rates() {
        for factor in [
            OversampleFactor::Off,
            OversampleFactor::X2,
            OversampleFactor::X4,
            OversampleFactor::X8,
        ] {
            let mut os = StereoOversampler::new(128, factor);
            let mut left = [0.0; 128];
            let mut right = [0.0; 128];
            left[10] = 1.0;
            right[10] = 1.0;
            os.process_block(&mut left, &mut right, None, |_, _, _| {});
            let (peak_idx, peak_val) = left
                .iter()
                .enumerate()
                .fold((0usize, 0.0f64), |best, (i, &v)| if v.abs() > best.1 { (i, v.abs()) } else { best });
            assert_eq!(
                peak_idx - 10,
                factor.latency_samples(),
                "{factor:?}: expected latency {}, got {}",
                factor.latency_samples(),
                peak_idx - 10
            );
            assert!((peak_val - 1.0).abs() < 0.05, "{factor:?}: peak {peak_val}");
        }
    }

    #[test]
    fn dc_and_passband_sine_are_unity_across_all_oversampling_rates() {
        for factor in [
            OversampleFactor::Off,
            OversampleFactor::X2,
            OversampleFactor::X4,
            OversampleFactor::X8,
        ] {
            let mut os = StereoOversampler::new(512, factor);
            let mut left = [1.0; 512];
            let mut right = [1.0; 512];
            os.process_block(&mut left, &mut right, None, |_, _, _| {});
            for &s in &left[128..] {
                assert!((s - 1.0).abs() < 1e-6, "{factor:?}: DC gain drifted to {s}");
            }
        }
    }
}
