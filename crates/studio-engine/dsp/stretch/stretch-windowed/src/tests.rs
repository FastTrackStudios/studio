//! The windowed engine through the ABI, as a host plays it.

use std::sync::Arc;

use stretch_abi::{Engine, SliceSource};

use super::{shifter, vtable};

const SR: f64 = 48_000.0;

fn engine() -> Arc<Engine> {
    // SAFETY: this crate's vtable implements the ABI.
    unsafe { Engine::from_static(vtable()) }.expect("engine")
}

fn sine(hz: f64, seconds: f64) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|n| (0.5 * (std::f64::consts::TAU * hz * n as f64 / SR).sin()) as f32)
        .collect()
}

/// `seconds` of output from source frame 0 at `ratio` and `semitones`, in
/// 256-frame renders.
fn play(input: &[f32], ratio: f64, semitones: f32, seconds: f64) -> Vec<f32> {
    let mut voice = engine().create_voice(SR).expect("voice");
    let mut source = SliceSource {
        left: input,
        right: input,
    };
    voice.seek(0.0, ratio, semitones, &mut source);
    let frames = (seconds * SR) as usize;
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    for (lc, rc) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        voice.render(lc, rc, ratio, semitones, &mut source);
    }
    l
}

/// Frequency from upward zero crossings, past the first quarter.
fn frequency(x: &[f32]) -> f64 {
    let s = &x[x.len() / 4..];
    let crossings = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    crossings as f64 * SR / s.len() as f64
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn quality_zero_is_wdls_fifty_and_twenty_five() {
    assert_eq!(shifter::sizes(0), (50, 25, true));
    let s = shifter::Shifter::new(SR, 0);
    assert_eq!(s.window(), (2_400, 1_200));
}

#[test]
fn half_speed_keeps_the_pitch() {
    let out = play(&sine(440.0, 4.0), 0.5, 0.0, 2.0);
    let hz = frequency(&out);
    assert!((hz - 440.0).abs() < 440.0 * 0.02, "{hz} Hz");
    // And the level, more or less: the crossfades dip a little.
    let level = rms(&out[out.len() / 4..]) / (0.5 / std::f64::consts::SQRT_2);
    assert!((0.7..1.1).contains(&level), "level {level}");
}

#[test]
fn an_octave_up_at_speed() {
    let out = play(&sine(440.0, 3.0), 1.0, 12.0, 2.0);
    let hz = frequency(&out);
    assert!((hz - 880.0).abs() < 880.0 * 0.02, "{hz} Hz");
}

#[test]
fn faster_keeps_the_pitch_too() {
    let out = play(&sine(440.0, 6.0), 1.5, 0.0, 2.0);
    let hz = frequency(&out);
    assert!((hz - 440.0).abs() < 440.0 * 0.02, "{hz} Hz");
}

#[test]
fn a_seek_starts_on_the_source_not_half_a_window_late() {
    // A click at frame 4800: at speed it comes out near frame 4800, not
    // 1200 frames (the half window) later.
    let mut input = vec![0.0_f32; 48_000];
    input[4_800] = 1.0;
    let out = play(&input, 1.0, 0.0, 0.5);
    let peak = out
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, _)| i)
        .expect("output");
    assert!(peak.abs_diff(4_800) < 64, "the click came out at {peak}");
}
