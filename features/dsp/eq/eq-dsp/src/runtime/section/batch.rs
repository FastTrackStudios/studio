//! Run independent sections between control changes. The graph owns the
//! schedule. Each section keeps its own history across changes of lane.

use super::{Channel, Tdf2Section, Tdf2State};

/// One section and its stereo samples for a single, fixed-coefficient span.
/// Borrowing the section exclusively prevents scheduling it twice.
pub struct SectionLane<'a> {
    pub section: &'a mut Tdf2Section,
    pub left: &'a mut [f64],
    pub right: &'a mut [f64],
}

/// Select once while preparing the processor. A batch has no audio state.
#[derive(Clone, Copy)]
pub struct SectionBatch(unsafe fn(&mut [SectionLane<'_>], usize));

impl Default for SectionBatch {
    fn default() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("avx512f") {
                return Self(avx512);
            }
            if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                return Self(avx2);
            }
        }
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("neon") {
            return Self(neon);
        }
        Self(scalar)
    }
}

impl SectionBatch {
    /// Process in place. Split at the earliest control change among all
    /// lanes, apply it to the affected sections, then pass the next span.
    /// Returns false without touching samples or history for unequal spans.
    #[must_use]
    pub fn process(self, lanes: &mut [SectionLane<'_>]) -> bool {
        let frames = lanes.first().map_or(0, |lane| lane.left.len());
        if lanes.iter().any(|lane| lane.left.len() != frames || lane.right.len() != frames) {
            return false;
        }
        // SAFETY: construction is private and checks the selected CPU features.
        unsafe { (self.0)(lanes, frames) }
        true
    }
}

fn scalar(lanes: &mut [SectionLane<'_>], _: usize) {
    for lane in lanes {
        for (left, right) in lane.left.iter_mut().zip(&mut *lane.right) {
            *left = lane.section.tick(*left, 0);
            *right = lane.section.tick(*right, 1);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn avx512(lanes: &mut [SectionLane<'_>], frames: usize) {
    run::<8>(lanes, frames)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn avx2(lanes: &mut [SectionLane<'_>], frames: usize) {
    run::<4>(lanes, frames)
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn neon(lanes: &mut [SectionLane<'_>], frames: usize) {
    run::<2>(lanes, frames)
}

// Inlining gives the fixed-size inner loop the caller's FMA and vector width.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn run<const N: usize>(lanes: &mut [SectionLane<'_>], frames: usize) {
    for group in lanes.chunks_mut(N) {
        let mut coeffs = [[0.; 5]; N];
        for (c, lane) in coeffs.iter_mut().zip(&*group) {
            *c = lane.section.coeffs();
        }
        for side in 0..2 {
            let ch = Channel::new(side);
            let mut history = [Tdf2State { s1: 0., s2: 0. }; N];
            for (h, lane) in history.iter_mut().zip(&*group) {
                *h = lane.section.state[ch];
            }
            for frame in 0..frames {
                let mut samples = [0.; N];
                for (value, lane) in samples.iter_mut().zip(&*group) {
                    *value = if side == 0 { lane.left[frame] } else { lane.right[frame] };
                }
                for i in 0..N {
                    let [b0, b1, b2, a1, a2] = coeffs[i];
                    let s = &mut history[i];
                    let x = samples[i];
                    let y = x.mul_add(b0, s.s1);
                    s.s1 = x.mul_add(b1, -(y * a1)) + s.s2;
                    s.s2 = x.mul_add(b2, -(y * a2));
                    samples[i] = y;
                }
                for (value, lane) in samples.iter().zip(&mut *group) {
                    if side == 0 {
                        lane.left[frame] = *value;
                    } else {
                        lane.right[frame] = *value;
                    }
                }
            }
            for (h, lane) in history.iter().zip(&mut *group) {
                lane.section.state[ch] = *h;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn section_batch_preserves_each_history_across_edits() {
        let mut methods = vec![SectionBatch::default(), SectionBatch(scalar)];
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            methods.push(SectionBatch(avx2));
        }
        for batch in methods {
            let mut bank = vec![(Tdf2Section::new(), [0.; 47], [0.; 47]); 11];
            let mut serial = bank.clone();
            for b in 0..20 {
                for (i, ((section, l, r), (reference, a, c))) in bank.iter_mut().zip(&mut serial).enumerate() {
                    if b == i {
                        section.reset();
                        reference.reset();
                    }
                    let coeffs = [1., -0.91, 0.31, 0.5 + i as f64 * 0.01, -0.2, b as f64 * 0.003];
                    section.set_coeffs(coeffs);
                    reference.set_coeffs(coeffs);
                    for j in 0..47 {
                        l[j] = (i + b + j) as f64 * 0.01;
                        r[j] = if j == i { 1. } else { 0. };
                        if (b + i) % 4 != 0 {
                            a[j] = reference.tick(l[j], 0);
                            c[j] = reference.tick(r[j], 1);
                        }
                    }
                }
                let mut lanes: Vec<_> = bank
                    .iter_mut()
                    .enumerate()
                    .filter(|(i, _)| (i + b) % 4 != 0)
                    .map(|(_, (section, left, right))| SectionLane { section, left, right })
                    .collect();
                if b % 2 == 1 {
                    lanes.reverse();
                }
                assert!(batch.process(&mut lanes));
                for (i, ((s, l, r), (reference, a, c))) in bank.iter_mut().zip(&mut serial).enumerate() {
                    if (b + i) % 4 != 0 {
                        assert_eq!((l, r), (a, c));
                    }
                    for ch in 0..2 {
                        assert_eq!(s.tick(-0.25, ch), reference.tick(-0.25, ch));
                    }
                }
            }
        }
    }
    #[test]
    fn section_batch_refuses_unequal_spans_before_rendering() {
        let batch = SectionBatch::default();
        assert!(batch.process(&mut []));
        let mut section = Tdf2Section::new();
        section.set_coeffs([1., -0.5, 0., 0.5, 0., 0.]);
        let mut left = [1., 1.];
        let mut right = [1.];
        assert!(!batch.process(&mut [SectionLane {
            section: &mut section,
            left: &mut left,
            right: &mut right
        }]));
        assert_eq!(left, [1., 1.]);
        assert_eq!(right, [1.]);
        assert_eq!(section.tick(0., 0), 0.);
    }
}
