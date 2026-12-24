//! An amp and a cabinet made here: a one-cell LSTM `.nam` with fixed
//! weights and a short decaying impulse response, small and causal,
//! so no model file is needed.

use amp_sim_dsp::NamProcessor;

pub const RATE: u32 = 48_000;

/// The capture's bytes: a `.nam` (JSON) LSTM, one layer of `HIDDEN`, its
/// weights a fixed ramp. `which` picks one of two different captures.
pub fn capture_bytes(which: u32) -> Vec<u8> {
    const HIDDEN: usize = 3;
    // A cell: 4·H rows of (1 + H) inputs, 4·H gate biases, the initial
    // hidden and cell state; then the head: H weights and a bias.
    let count = 4 * HIDDEN * (1 + HIDDEN) + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
    let weights: Vec<String> = (0..count)
        .map(|k| {
            let w = ((k as f64 * 0.37 + f64::from(which) * 1.3).sin()) * 0.6;
            format!("{w:.6}")
        })
        .collect();
    format!(
        r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": {RATE}, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
        weights.join(", ")
    )
    .into_bytes()
}

/// The capture as `amp-sim-dsp` loads it, prepared for blocks of `max_frames`.
pub fn capture(which: u32, max_frames: u32) -> NamProcessor {
    NamProcessor::from_bytes(&capture_bytes(which), format!("test-{which}"), f64::from(RATE), max_frames as usize)
        .expect("the test capture loads")
}

/// Sound in: bursts of a ramp and silence, different per side.
#[allow(dead_code, reason = "each test target of the crate uses part of this module")]
pub fn input(n: usize, channel: usize) -> f32 {
    if (n / 2_000) % 3 == 2 {
        0.0
    } else {
        (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.5
    }
}

/// A cabinet's impulse response: a decaying, alternating tail of `taps`.
pub fn cabinet_ir(taps: usize) -> Vec<f32> {
    (0..taps)
        .map(|k| 0.9_f32.powi(k as i32) * if k % 3 == 1 { -0.5 } else { 0.7 })
        .collect()
}

/// The amp, and (`cab`) the cabinet, as the engine plays them.
pub fn models(which: u32, cab: bool, max_frames: u32) -> crate::Models {
    crate::Models {
        amp: capture(which, max_frames),
        cab: cab.then(|| amp_sim_dsp::Convolver::from_ir(cabinet_ir(300), "test cab")),
    }
}
