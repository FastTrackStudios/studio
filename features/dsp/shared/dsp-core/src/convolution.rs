//! Schedule the delayed partitions of an overlap-save convolution by sample.
//! The nearest partition needs the last input sample. All older ones use
//! complete input spectra, so accumulate those while the next block fills.

use core::ops::Range;

/// One share per shortest processing quantum. Independent of device blocks.
pub const STEP: usize = 16;

/// The delayed partitions still needed by the next inverse transform.
#[derive(Clone, Copy)]
pub struct Sweep {
    next: usize,
}

impl Default for Sweep {
    fn default() -> Self {
        Self { next: 1 }
    }
}

impl Sweep {
    /// Call every [`STEP`] samples, starting at sample zero of a partition.
    /// A kernel replacement can restart the sum partway through a block.
    #[inline]
    pub fn share(&mut self, at: usize, block: usize, count: usize) -> Range<usize> {
        let left = block.saturating_sub(at).div_ceil(STEP).max(1);
        let first = self.next;
        self.next = first.saturating_add(count.saturating_sub(first).div_ceil(left));
        first..self.next
    }

    /// Complete a partial round (for example after a late preset change)
    /// and begin the next. The caller adds partition zero separately.
    #[inline]
    pub fn finish(&mut self, count: usize) -> Range<usize> {
        core::mem::take(self).next..count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_tail_is_paid_for_evenly_before_the_last_sample() {
        for count in [0usize, 1, 63, 750] {
            let mut sweep = Sweep::default();
            let mut done = Vec::new();
            for at in (0..512).step_by(STEP) {
                let part = sweep.share(at, 512, count);
                assert!(part.len() <= count.saturating_sub(1).div_ceil(512 / STEP));
                done.extend(part);
            }
            assert!(sweep.finish(count).is_empty());
            assert_eq!(done, (1..count).collect::<Vec<_>>());
            assert_eq!(sweep.finish(count), 1..count);
        }
    }
}
