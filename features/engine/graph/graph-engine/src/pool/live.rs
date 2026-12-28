//! How many helpers the part of the graph left to the device needs.
//! Start a new graph at full width. Time the whole pass including wakes
//! and waits. Keep at least half the period for the rest of the callback.
//! Halve only after a run with room for twice the work, grow much faster
//! under pressure. One late wake in isolation should not change the team.

#[derive(Default)]
pub(super) struct Live {
    schedule: Option<u64>,
    helpers: usize,
    light: u8,
    busy: u8,
}

impl Live {
    pub(super) fn start(&mut self, schedule: u64, available: usize) -> usize {
        if self.schedule != Some(schedule) {
            *self = Self {
                schedule: Some(schedule),
                helpers: available,
                ..Self::default()
            };
        }
        self.helpers
    }

    pub(super) fn observe(&mut self, elapsed: u64, period: u64, available: usize) {
        if elapsed < period / 5 {
            self.busy = 0;
            self.light += 1;
            if self.light == 16 {
                self.helpers /= 2;
                self.light = 0;
            }
        } else if elapsed > period / 2 {
            self.light = 0;
            self.busy += 1;
            if self.busy == 2 {
                self.helpers = (2 * self.helpers + 1).min(available);
                self.busy = 0;
            }
        } else {
            self.light = 0;
            self.busy = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Live;

    #[test]
    fn comfortable_blocks_park_every_helper_and_one_stall_does_not_wake_them() {
        let mut live = Live::default();
        assert_eq!(live.start(1, 7), 7);
        for expected in [3, 1, 0] {
            for _ in 0..16 {
                live.observe(90, 667, 7);
            }
            assert_eq!(live.start(1, 7), expected);
        }
        for _ in 0..100 {
            live.observe(900, 667, 7);
            live.observe(200, 667, 7);
        }
        assert_eq!(live.start(1, 7), 0);
        assert_eq!(live.start(2, 7), 7);
    }

    #[test]
    fn sustained_pressure_recruits_workers_up_to_the_limit() {
        let mut live = Live::default();
        live.start(1, 5);
        for _ in 0..48 {
            live.observe(90, 667, 5);
        }
        for expected in [1, 3, 5, 5] {
            live.observe(340, 667, 5);
            live.observe(340, 667, 5);
            assert_eq!(live.start(1, 5), expected);
        }
    }
}
