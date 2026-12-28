//! One incident per continuous stretch of missing output. The device and
//! Guard still publish their separate raw counters for diagnosis.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

#[derive(Default)]
pub(crate) struct Dropouts {
    pub(crate) count: Arc<AtomicU64>,
    pub(crate) driver: Arc<AtomicU64>,
    errors: u64,
    short: u64,
    sounding: bool,
    missing: bool,
}

impl Dropouts {
    pub(crate) fn block(&mut self, late: bool, sounding: bool, short: u64, playing: bool) {
        let errors = self.driver.load(Relaxed);
        // Only an absent scheduled feed counts. A present feed full of
        // zeros (including a fade or delay fill) is never a shortage.
        let missing = (playing && self.short != short) || (late && (self.sounding || sounding)) || errors != self.errors;
        if missing && !self.missing {
            self.count.fetch_add(1, Relaxed);
        }
        self.missing = missing;
        self.sounding = sounding;
        self.short = short;
        self.errors = errors;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_device_and_guard_faults_count_once_until_recovery() {
        let mut gaps = Dropouts::default();
        gaps.block(false, true, 0, true);
        gaps.block(true, false, 1, true);
        gaps.driver.fetch_add(1, Relaxed);
        for short in 2..=200 {
            gaps.block(false, false, short, true);
        }
        assert_eq!(gaps.count.load(Relaxed), 1);
        gaps.block(false, true, 200, true);
        gaps.block(false, false, 201, true);
        assert_eq!(gaps.count.load(Relaxed), 2);
        gaps.block(false, true, 201, true);
        gaps.block(true, true, 201, true);
        assert_eq!(gaps.count.load(Relaxed), 3);
    }

    #[test]
    fn silence_and_stopped_shortages_do_not_report_dropouts() {
        let mut gaps = Dropouts::default();
        gaps.block(true, false, 1, false);
        gaps.block(false, false, 1, true);
        gaps.block(true, false, 1, true);
        assert_eq!(gaps.count.load(Relaxed), 0);
        gaps.block(false, false, 2, true);
        assert_eq!(gaps.count.load(Relaxed), 1);
    }
}
