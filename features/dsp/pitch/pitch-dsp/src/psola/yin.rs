//! YIN difference function. Neighbouring lags can share the same
//! input load without reordering the additions for any lag.
pub(super) fn period(samples: &[f64], min: usize, max: usize) -> usize {
    if min >= max {
        return 0;
    }
    // For silence all scores tie at zero. The original search chooses
    // the first legal period, which affects grain positions on wake.
    if samples.iter().all(|x| *x == 0.) {
        return min;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx512f") {
            // SAFETY: the host supports AVX-512F.
            return unsafe { wide(samples, min, max) };
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the host supports AVX2.
            return unsafe { avx2(samples, min, max) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("neon") {
        // SAFETY: the host supports NEON.
        return unsafe { neon(samples, min, max) };
    }
    search::<1>(samples, min, max)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn wide(s: &[f64], min: usize, max: usize) -> usize {
    search::<16>(s, min, max)
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn avx2(s: &[f64], min: usize, max: usize) -> usize {
    search::<8>(s, min, max)
}
#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn neon(s: &[f64], min: usize, max: usize) -> usize {
    search::<4>(s, min, max)
}

#[inline(always)]
fn search<const N: usize>(s: &[f64], min: usize, max: usize) -> usize {
    let (mut sum, mut last, mut best, mut at) = (0., 1., f64::MAX, 0);
    for first in (1..=max).step_by(N) {
        let count = N.min(max - first + 1);
        let mut diffs = [0.; N];
        // Shared prefix, then the extra terms of the shorter lags.
        let common = s.len() - (first + count - 1);
        if count == N {
            for (&x, others) in s.iter().zip(s[first..].array_windows::<N>()) {
                for (diff, y) in diffs.iter_mut().zip(others) {
                    let d = x - y;
                    *diff += d * d;
                }
            }
        }
        for (i, mut diff) in diffs.into_iter().take(count).enumerate() {
            let lag = first + i;
            let from = if count == N { common } else { 0 };
            for (x, y) in s[from..].iter().zip(&s[from + lag..]) {
                let d = x - y;
                diff += d * d;
            }
            sum += diff;
            let value = if sum > 1e-12 { diff * lag as f64 / sum } else { 0. };
            // One following value confirms a trough. Later scores
            // cannot change the earliest one below threshold.
            if lag > min && last < 0.15 && value > last {
                return lag - 1;
            }
            if lag >= min && lag < max && value < best {
                best = value;
                at = lag;
            }
            last = value;
        }
    }
    if best < 0.5 { at } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reference(recent: &[f64], min: usize, max_lag: usize) -> usize {
        let mut cmnd_vals = vec![1.; max_lag + 1];
        let threshold = 0.15;
        cmnd_vals.fill(1.0);
        let mut running_sum = 0.0f64;

        // The same terms in the same order as reading the ring per term, so
        // the detected period is bit-for-bit what it was.
        for lag in 1..=max_lag {
            let mut diff = 0.0f64;
            for (a, b) in recent.iter().zip(&recent[lag..]) {
                let d = a - b;
                diff += d * d;
            }
            running_sum += diff;
            cmnd_vals[lag] = if running_sum > 1e-12 {
                diff * lag as f64 / running_sum
            } else {
                0.0
            };
        }

        let mut best_lag = 0usize;
        let mut best_val = f64::MAX;

        for lag in min..max_lag {
            let val = cmnd_vals[lag];
            if val < best_val {
                best_val = val;
                best_lag = lag;
            }
            if val < threshold && cmnd_vals[lag + 1] > val {
                return lag;
            }
        }

        if best_val < 0.5 && best_lag >= min { best_lag } else { 0 }
    }

    #[test]
    fn grouped_lags_match_full_search_through_silence_ties_and_partial_windows() {
        for n in [65, 127, 511, 1024, 2048] {
            for kind in 0..6 {
                let s: Vec<_> = (0..n)
                    .map(|i| match kind {
                        0 => 0.,
                        1 => 0.25,
                        2 => {
                            if i % 13 == 0 {
                                1.
                            } else {
                                0.
                            }
                        }
                        3 => (i as f64 * 0.43).sin(),
                        4 => (i as f64 * 0.043).sin() * 1e-8,
                        _ => ((i * i + 7) as f64 * 8.331).sin(),
                    })
                    .collect();
                for max in [n / 2, n / 2 - 3] {
                    let expected = reference(&s, 24, max);
                    assert_eq!(period(&s, 24, max), expected);
                    assert_eq!(search::<1>(&s, 24, max), expected);
                    assert_eq!(search::<4>(&s, 24, max), expected);
                    assert_eq!(search::<8>(&s, 24, max), expected);
                    assert_eq!(search::<16>(&s, 24, max), expected);
                }
            }
        }
    }
}
