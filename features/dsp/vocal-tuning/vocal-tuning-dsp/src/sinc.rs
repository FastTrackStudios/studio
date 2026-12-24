//! Reading a recording between its samples.

use std::sync::OnceLock;

/// Samples each value between two samples is made of.
pub(crate) const TAPS: usize = 24;
/// Places between two samples the weights are worked out for; between those
/// they're interpolated.
const STEPS: usize = 256;

type Weights = [f32; TAPS];

/// A windowed sinc's weights for every step from one sample to the next.
/// Worked out once, by whoever first makes a plan.
pub(crate) fn table() -> &'static [Weights] {
    // layout:allow(static) a table of constants, the same for everyone, worked out once
    static TABLE: OnceLock<Vec<Weights>> = OnceLock::new();
    TABLE.get_or_init(|| (0..=STEPS).map(|step| weights(step as f64 / STEPS as f64)).collect())
}

fn weights(aside: f64) -> Weights {
    let half = TAPS as f64 / 2.0;
    let raw: [f64; TAPS] = std::array::from_fn(|tap| {
        let x = tap as f64 - (half - 1.0) - aside;
        let sinc = if x == 0.0 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        // Kaiser's window, near enough: a raised cosine to a power that
        // keeps the band flat to about 20 kHz at 48 kHz.
        let window = (std::f64::consts::FRAC_PI_2 * x / half).cos().max(0.0).powf(1.4);
        sinc * window
    });
    let sum: f64 = raw.iter().sum();
    raw.map(|weight| (weight / sum) as f32)
}

/// The weights to read `aside` (0 to 1) of the way past a sample.
#[inline]
pub(crate) fn between(table: &[Weights], aside: f64) -> Weights {
    let at = aside * STEPS as f64;
    let below = (at as usize).min(STEPS - 1);
    let along = (at - below as f64) as f32;
    let (a, b) = (&table[below], &table[below + 1]);
    std::array::from_fn(|tap| a[tap] + (b[tap] - a[tap]) * along)
}
