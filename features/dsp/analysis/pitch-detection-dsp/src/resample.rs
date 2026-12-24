//! Mono audio at another rate, by a Kaiser-windowed sinc.


/// Zero crossings either side of the kernel's centre.
const CROSSINGS: f64 = 16.0;
/// Kernel samples per zero crossing; between them it's interpolated.
const STEPS: usize = 256;

/// `samples` at `from` Hz as they'd be at `to` Hz, starting on the same
/// instant; cut off just under the lower of the two Nyquists.
pub fn resample(samples: &[f32], from: f64, to: f64) -> Vec<f32> {
    if from == to {
        return samples.to_vec();
    }
    let cutoff = (to / from).min(1.0) * 0.95;
    let kernel = kernel();
    let reach = CROSSINGS / cutoff;
    let count = (samples.len() as f64 * to / from).ceil() as usize;
    (0..count)
        .map(|n| {
            let centre = n as f64 * from / to;
            let first = (centre - reach).ceil().max(0.0) as usize;
            let last = ((centre + reach).floor() as usize + 1).min(samples.len());
            let sum: f64 = samples[first.min(last)..last]
                .iter()
                .enumerate()
                .map(|(k, x)| f64::from(*x) * look_up(&kernel, ((first + k) as f64 - centre).abs() * cutoff))
                .sum();
            (sum * cutoff) as f32
        })
        .collect()
}

fn look_up(kernel: &[f64], crossings: f64) -> f64 {
    let at = crossings * STEPS as f64;
    let index = at as usize;
    let Some(&[a, b]) = kernel.get(index..index + 2).and_then(|pair| pair.first_chunk::<2>()) else { return 0.0 };
    a + (b - a) * (at - index as f64)
}

/// Half of the kernel, from its centre out.
fn kernel() -> Vec<f64> {
    let beta = 9.0;
    (0..=CROSSINGS as usize * STEPS)
        .map(|n| {
            let x = n as f64 / STEPS as f64;
            let sinc = if n == 0 { 1.0 } else { (core::f64::consts::PI * x).sin() / (core::f64::consts::PI * x) };
            let edge = 1.0 - (x / CROSSINGS).powi(2);
            sinc * bessel_i0(beta * edge.max(0.0).sqrt()) / bessel_i0(beta)
        })
        .collect()
}

/// The modified Bessel function of order zero, by its series.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}
