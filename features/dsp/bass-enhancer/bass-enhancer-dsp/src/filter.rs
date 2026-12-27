//! Trapezoidal integrators keep the state meaningful as the root moves.
#[derive(Clone, Copy)]
pub struct Corner {
    g: f64,
    order: usize,
}

#[derive(Default)]
pub struct Filter([[f64; 2]; 4]);

#[derive(Clone, Copy)]
pub enum Mode {
    Low,
    High,
    Phase,
}

pub fn pole(state: &mut f64, x: f64, g: f64) -> f64 {
    let d = (x - *state) * g / (1. + g);
    let y = *state + d;
    *state = y + d;
    y
}

impl Corner {
    pub fn new(rate: f64, hz: f64, order: usize) -> Self {
        Self {
            g: (core::f64::consts::PI * (hz / rate).min(0.47)).tan(),
            order,
        }
    }
    pub fn run(self, state: &mut Filter, mut x: f64, mode: Mode) -> f64 {
        let phase = matches!(mode, Mode::Phase);
        let g = self.g;
        if self.order == 1 {
            for s in &mut state.0[..if phase { 1 } else { 2 }] {
                let low = pole(&mut s[0], x, g);
                x = match mode {
                    Mode::Low => low,
                    Mode::High => x - low,
                    Mode::Phase => 2. * low - x,
                };
            }
        } else {
            let sections = if phase { self.order / 2 } else { self.order };
            for (i, [a, b]) in state.0[..sections].iter_mut().enumerate() {
                let k = if self.order == 2 {
                    core::f64::consts::SQRT_2
                } else {
                    [1.8477590650225735, 0.7653668647301796][i % 2]
                };
                let band = (*a + g * (x - *b)) / (1. + g * (g + k));
                let low = *b + g * band;
                *a = 2. * band - *a;
                *b = 2. * low - *b;
                x = match mode {
                    Mode::Low => low,
                    Mode::High => x - k * band - low,
                    Mode::Phase => x - 2. * k * band,
                };
            }
        }
        x
    }
}
