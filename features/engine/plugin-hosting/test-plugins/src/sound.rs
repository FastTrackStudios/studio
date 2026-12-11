//! What the test plug-ins play, worked out by hand: the same functions the
//! plug-ins call, so a test compares a host's output with them.

/// The gain-and-delay effect's delay and latency, in frames.
pub const DELAY: u32 = 64;

/// What the gain-and-delay effect multiplies by at `gain_db`, flipped by `invert`.
pub fn gain_factor(gain_db: f64, invert: bool) -> f32 {
    let gain = 10f64.powf(gain_db / 20.0) as f32;
    if invert { -gain } else { gain }
}

/// Frame `t` after a note-on of the synth: `key`, `amplitude` loud (its
/// Level times the velocity, 0 to 1), moved `octave` octaves, at `rate`.
pub fn sample(key: u8, octave: f64, amplitude: f64, t: u64, rate: f64) -> f32 {
    let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0 + octave);
    (amplitude * (std::f64::consts::TAU * hz * t as f64 / rate).sin()) as f32
}
