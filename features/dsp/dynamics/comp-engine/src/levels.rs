//! What's around the whole stage, whichever engine plays it: the input's
//! balance, and the level and balance after the mix.

use super::{INPUT_PAN, OUTPUT_LEVEL, OUTPUT_PAN, PAN_MODE, Values};
use dynamics_dsp::comp::{Glide, Place, balance};

/// Playing. A side at rest on unity isn't touched.
pub(crate) struct Levels {
    input: [Glide; 2],
    output: [Glide; 2],
    mid_side: bool,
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

fn at_rest(glides: &[Glide; 2]) -> bool {
    glides.iter().all(|glide| glide.rests_at(1.0))
}

impl Levels {
    pub fn new(values: &Values, rate: f64) -> Self {
        let [input, output] = gains(values).map(|pair| pair.map(|gain| Glide::at(gain, rate)));
        Self {
            input,
            output,
            mid_side: values.0[PAN_MODE] >= 0.5,
            rate,
        }
    }

    pub fn aim(&mut self, values: &Values) {
        let to = gains(values).into_iter().flatten();
        for (glide, gain) in self.input.iter_mut().chain(&mut self.output).zip(to) {
            glide.aim(gain, self.rate);
        }
        self.mid_side = values.0[PAN_MODE] >= 0.5;
    }

    pub fn enter(&mut self, left: &mut [f64], right: &mut [f64]) {
        if !at_rest(&self.input) {
            place(&mut self.input, self.mid_side, left, right);
        }
    }

    /// The peaks that left, dB, where they aren't what the stage metered.
    pub fn leave(&mut self, left: &mut [f64], right: &mut [f64]) -> Option<[f64; 2]> {
        if at_rest(&self.output) {
            return None;
        }
        place(&mut self.output, self.mid_side, left, right);
        Some([&*left, &*right].map(|side| 20.0 * side.iter().fold(1e-6_f64, |peak, x| peak.max(x.abs())).log10()))
    }
}

fn place(glides: &mut [Glide; 2], mid_side: bool, left: &mut [f64], right: &mut [f64]) {
    for (l, r) in left.iter_mut().zip(right) {
        let gains = glides.each_mut().map(Glide::step);
        [*l, *r] = Place { gains, mid_side }.of([*l, *r]);
    }
}
