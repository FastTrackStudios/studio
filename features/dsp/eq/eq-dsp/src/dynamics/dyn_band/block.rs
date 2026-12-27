//! One band at a time. Inline the linked left and right filters into
//! the selected loop so their fused operations can issue together.
use super::DynBand;

pub(super) type Render = unsafe fn(&mut DynBand, &mut [f64], &mut [f64], &[f64], &[f64]);

pub(super) fn select() -> Render {
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx512f") {
            return avx512;
        }
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            return avx2;
        }
    }
    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("neon") {
        return neon;
    }
    render
}

#[inline(always)]
fn render(band: &mut DynBand, left: &mut [f64], right: &mut [f64], side: &[f64], difference: &[f64]) {
    for (((l, r), s), d) in left.iter_mut().zip(right).zip(side).zip(difference) {
        band.tick_linked(l, r, *s, *d);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn avx512(b: &mut DynBand, l: &mut [f64], r: &mut [f64], s: &[f64], d: &[f64]) {
    render(b, l, r, s, d);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn avx2(b: &mut DynBand, l: &mut [f64], r: &mut [f64], s: &[f64], d: &[f64]) {
    render(b, l, r, s, d);
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn neon(b: &mut DynBand, l: &mut [f64], r: &mut [f64], s: &[f64], d: &[f64]) {
    render(b, l, r, s, d);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_block_matches_scalar_through_edits_and_silence() {
        let mut runs: Vec<Render> = vec![render];
        runs.push(select());
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            runs.push(avx2);
        }
        for run in runs {
            let mut b = DynBand::new(48000.);
            b.params.enabled = true;
            b.params.range_db = 9.;
            b.detector.params.auto = true;
            b.detector.params.adaptive = true;
            b.update(48000.);
            let mut reference = b.clone();
            b.render = run;
            for k in 0..320 {
                if k == 180 {
                    for band in [&mut b, &mut reference] {
                        band.params.range_db = -5.;
                        band.update(48000.);
                    }
                }
                let side: [f64; 257] = std::array::from_fn(|i| {
                    if k % 7 == 0 {
                        0.
                    } else {
                        (dsp_core::num::count_to_f64(i + k) * 0.027).sin()
                    }
                });
                let diff = side.map(|v| v * 0.3);
                let (mut l, mut r) = (side, diff);
                let (mut x, mut y) = (l, r);
                render(&mut reference, &mut x, &mut y, &side, &diff);
                b.process_block(&mut l, &mut r, &side, &diff);
                assert_eq!(l.map(f64::to_bits), x.map(f64::to_bits));
                assert_eq!(r.map(f64::to_bits), y.map(f64::to_bits));
            }
        }
    }
}
