//! The plain-Rust SwiftF0 against the original (`swift-f0` 9495fd31 on ONNX
//! Runtime), and at the rates takes come in.

use std::f64::consts::TAU;

use crate::swift_f0::{HOP, RATE, SwiftF0};

/// A buzzy tone at 196 Hz gliding to 233 Hz between 0.4 s and 0.6 s, silent
/// from 1.0 s.
fn glide(rate: f64) -> Vec<f32> {
    let mut phase = 0.0;
    (0..(rate * 1.2) as usize)
        .map(|n| {
            let t = n as f64 / rate;
            phase += TAU * 196.0 * 2f64.powf(3.0 / 12.0 * ((t - 0.4) / 0.2).clamp(0.0, 1.0)) / rate;
            let sum: f64 = (1..9).map(|k| (f64::from(k) * phase).sin() / f64::from(k)).sum();
            if t < 1.0 { (sum * 0.2) as f32 } else { 0.0 }
        })
        .collect()
}

#[test]
fn it_answers_what_the_original_answers() {
    let frames = SwiftF0::new().track_16k(&glide(RATE));
    // Every sixth frame, from the original.
    let original = [
        (195.78, 0.02),
        (196.12, 0.992),
        (196.13, 0.996),
        (196.13, 0.996),
        (196.5, 0.991),
        (209.8, 0.981),
        (228.4, 0.97),
        (233.91, 0.95),
        (233.86, 0.963),
        (233.91, 0.956),
        (233.86, 0.98),
    ];
    for (n, (hz, confidence)) in original.into_iter().enumerate() {
        let frame = frames[n * 6];
        assert!(
            (frame.hz - hz).abs() < 0.02 && (frame.confidence - confidence).abs() < 0.002,
            "frame {}: {frame:?}, not {hz} at {confidence}",
            n * 6
        );
    }
}

#[test]
fn a_take_at_another_rate_reads_the_same() {
    let tracker = SwiftF0::new();
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let frames = tracker.track(&glide(rate), rate);
        assert!((frames[15].hz - 196.0).abs() < 0.6, "{rate}: {:?}", frames[15]);
        assert!((frames[50].hz - 233.08).abs() < 1.2, "{rate}: {:?}", frames[50]);
        assert_eq!(frames[70].voiced(), None);
    }
}

#[test]
fn a_long_take_comes_out_as_if_run_whole() {
    // Two windows and a bit: frames either side of a join agree with the
    // same audio met in the middle of a window.
    let one = glide(RATE);
    let long: Vec<f32> = one.iter().cycle().take(HOP * 600).copied().collect();
    let tracker = SwiftF0::new();
    let (whole, late) = (tracker.track_16k(&long), tracker.track_16k(&long[HOP * 100..]));
    for frame in 220..250 {
        let (a, b) = (whole[frame], late[frame - 100]);
        assert!(
            (a.confidence - b.confidence).abs() < 1e-3 && (a.confidence < 0.5 || (a.hz - b.hz).abs() < 0.05),
            "{frame}: {a:?} {b:?}"
        );
    }
}

#[test]
fn no_audio_has_no_frames() {
    assert!(SwiftF0::new().track(&[], 48_000.0).is_empty());
}
