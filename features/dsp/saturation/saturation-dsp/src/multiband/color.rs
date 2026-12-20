//! Post-distortion tone controls and channel balance.
use eq_dsp::{Filter, FilterProcessor, Steepness};

pub(super) fn balance([left, right]: [f64; 2], pan: f64) -> [f64; 2] {
    [left * (1.0 - pan.clamp(0., 1.)), right * (1.0 + pan.clamp(-1., 0.))]
}

pub(super) fn matrix([a, b]: [f64; 2], mid_side: bool) -> [f64; 2] {
    if mid_side {
        [
            (a + b) * core::f64::consts::FRAC_1_SQRT_2,
            (a - b) * core::f64::consts::FRAC_1_SQRT_2,
        ]
    } else {
        [a, b]
    }
}

#[derive(Default)]
pub(super) struct Color {
    filters: [FilterProcessor; 4],
    db: [f64; 4],
    active: [bool; 4],
}

impl Color {
    pub fn configure(&mut self, values: [f64; 4], rate: f64) {
        for (i, db) in values.into_iter().enumerate() {
            let gain_db = db.clamp(-24., 24.);
            if (gain_db - self.db[i]).abs() < 0.01 {
                continue;
            }
            let frequency_hz = f64::min([125., 600., 2500., 7000.][i], rate * 0.44);
            let q = 0.7;
            let filter = match i {
                0 => Filter::LowShelf {
                    frequency_hz,
                    gain_db,
                    q,
                    steepness: Steepness::Order1,
                },
                1 => Filter::Bell {
                    frequency_hz,
                    gain_db,
                    q: 0.85,
                    steepness: Steepness::Order2,
                },
                _ => Filter::HighShelf {
                    frequency_hz,
                    gain_db,
                    q,
                    steepness: if i == 2 { Steepness::Order1 } else { Steepness::Order2 },
                },
            };
            if self.filters[i].configure(filter, rate).is_ok() {
                self.active[i] = true;
                self.db[i] = gain_db;
            }
        }
    }
    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }
    pub fn process(&mut self, mut pair: [f64; 2]) -> [f64; 2] {
        for (f, on) in self.filters.iter_mut().zip(self.active) {
            if on {
                pair = f.process_frame(pair);
            }
        }
        pair
    }
}
