//! Dynamic phase uses the gain difference across each edge to tune a
//! low shelf. Equal gains leave only a scalar, with no phase rotation.
//! The state-variable realization keeps integrator history when gain moves.
#[derive(Default, Clone, Copy)]
pub(super) struct Shelf {
    frequency: f64,
    band: [f64; 2],
    low: [f64; 2],
}

impl Shelf {
    pub fn tune(&mut self, hz: f64, rate: f64) {
        self.frequency = (core::f64::consts::PI * hz / rate).tan();
    }
    pub fn reset(&mut self) {
        self.band = [0.; 2];
        self.low = [0.; 2];
    }
    pub fn process(&mut self, audio: &mut [f64; 2], ratio: f64) {
        // Move the pole and zero symmetrically around the crossover.
        let a = ratio.sqrt();
        let g = self.frequency / a.sqrt();
        let k = core::f64::consts::SQRT_2;
        let scale = 1. / (1. + g * (g + k));
        for (i, x) in audio.iter_mut().enumerate() {
            let b = (self.band[i] + g * (*x - self.low[i])) * scale;
            let l = self.low[i] + g * b;
            self.band[i] = 2. * b - self.band[i];
            self.low[i] = 2. * l - self.low[i];
            *x += k * (a - 1.) * b + (ratio - 1.) * l;
        }
    }
}
