//! What's around the whole stage, whichever engine plays it: the input's
//! balance, and the level and balance after the mix.

use super::{INPUT_PAN, OUTPUT_LEVEL, OUTPUT_PAN, PAN_MODE, Values};
use dynamics_dsp::comp::{Pan, balance};

/// Playing. A side at rest on unity isn't touched.
pub(crate) struct Levels {
    input: Pan,
    output: Pan,
    rate: f64,
}

/// The input's two gains and the output's.
fn gains(values: &Values) -> [[f64; 2]; 2] {
    let v = &values.0;
    let level = if v[OUTPUT_LEVEL] == 0.0 {
        1.0
    } else {
        10_f64.powf(v[OUTPUT_LEVEL] / 20.0)
    };
    [balance(v[INPUT_PAN]), balance(v[OUTPUT_PAN]).map(|gain| gain * level)]
}

fn mid_side(values: &Values) -> bool {
    values.0[PAN_MODE] >= 0.5
}

impl Levels {
    pub fn new(values: &Values, rate: f64) -> Self {
        let [input, output] = gains(values).map(|pair| Pan::at(pair, mid_side(values), rate));
        Self { input, output, rate }
    }

    pub fn aim(&mut self, values: &Values) {
        let [input, output] = gains(values);
        self.input.aim(input, mid_side(values), self.rate);
        self.output.aim(output, mid_side(values), self.rate);
    }

    pub fn enter(&mut self, left: &mut [f64], right: &mut [f64]) {
        if !self.input.rests_at(1.0) {
            place(&mut self.input, left, right);
        }
    }

    /// The peaks that left, dB, where they aren't what the stage metered.
    pub fn leave(&mut self, left: &mut [f64], right: &mut [f64]) -> Option<[f64; 2]> {
        if self.output.rests_at(1.0) {
            return None;
        }
        place(&mut self.output, left, right);
        Some([&*left, &*right].map(|side| 20.0 * side.iter().fold(1e-6_f64, |peak, x| peak.max(x.abs())).log10()))
    }
}

fn place(pan: &mut Pan, left: &mut [f64], right: &mut [f64]) {
    for (l, r) in left.iter_mut().zip(right) {
        [*l, *r] = pan.step([*l, *r]);
    }
}
