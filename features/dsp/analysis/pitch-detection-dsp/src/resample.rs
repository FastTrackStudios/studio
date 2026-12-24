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
    let reach = (CROSSINGS / cutoff).ceil() as i64;
    let taps = 2 * reach as usize + 1;
    // The weights to read `aside` of the way past a sample.
    let weights = |aside: f64| -> Vec<f32> {
        (0..taps)
            .map(|tap| (look_up(&kernel, (tap as f64 - reach as f64 - aside).abs() * cutoff) * cutoff) as f32)
            .collect()
    };
    // Between whole rates only so many places past a sample come up (one for
    // 48 to 16 kHz, 160 for 44.1), each worked out once.
    let (step, places) = whole_ratio(from, to);
    let known: Vec<Vec<f32>> = (0..places).map(|place| weights(place as f64 / places as f64)).collect();
    let mut own = Vec::new();
    let count = (samples.len() as f64 * to / from).ceil() as usize;
    (0..count)
        .map(|n| {
            let at = n as u64 * step;
            let (below, weights) = if let Some(below) = at.checked_div(places) {
                (below as i64, &known[(at % places) as usize])
            } else {
                let at = n as f64 * from / to;
                own = weights(at.fract());
                (at as i64, &own)
            };
            let first = below - reach;
            let skip = (-first).max(0) as usize;
            let near = samples.get((first + skip as i64) as usize..).unwrap_or(&[]);
            dot(near, &weights[skip.min(taps)..])
        })
        .collect()
}

/// `from / to` as whole numbers without a common factor, when they're
/// whole rates with few enough places between samples; else zeros.
fn whole_ratio(from: f64, to: f64) -> (u64, u64) {
    if from.fract() != 0.0 || to.fract() != 0.0 {
        return (0, 0);
    }
    let (from, to) = (from as u64, to as u64);
    let (mut a, mut b) = (from, to);
    while b > 0 {
        (a, b) = (b, a % b);
    }
    if to / a <= 1024 { (from / a, to / a) } else { (0, 0) }
}

/// The sum of the two multiplied, as long as the shorter, eight at a time.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let count = a.len().min(b.len());
    let ((a, a_rest), (b, b_rest)) = (a[..count].as_chunks::<8>(), b[..count].as_chunks::<8>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    let mut sums = [0.0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for k in 0..8 {
            sums[k] += a[k] * b[k];
        }
    }
    sums.iter().sum::<f32>() + rest
}

fn look_up(kernel: &[f64], crossings: f64) -> f64 {
    let at = crossings * STEPS as f64;
    let index = at as usize;
    let Some(&[a, b]) = kernel.get(index..index + 2).and_then(|pair| pair.first_chunk::<2>()) else {
        return 0.0;
    };
    a + (b - a) * (at - index as f64)
}

/// Half of the kernel, from its centre out.
fn kernel() -> Vec<f64> {
    let beta = 9.0;
    (0..=CROSSINGS as usize * STEPS)
        .map(|n| {
            let x = n as f64 / STEPS as f64;
            let sinc = if n == 0 {
                1.0
            } else {
                (core::f64::consts::PI * x).sin() / (core::f64::consts::PI * x)
            };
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
