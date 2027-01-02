//! The mastering section beside the mix: switched on it is never louder,
//! and as loud as the mix once it's matched.

use audio::Audio;
use processor::{Format, Rig};
use time::{Block, SampleRate};

use crate::mastering::{Controller, MasteringMatch};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 480;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A 1 kHz sine at what `mix` and `mastered` say of each block (a hundredth
/// of a second), heard mastered from block `on`: each block's peak.
fn played(blocks: u32, on: u32, mix: impl Fn(u32) -> f32, mastered: impl Fn(u32) -> f32) -> (Vec<f32>, Option<f64>) {
    let (peaks, control) = heard(blocks, on, mix, mastered);
    (peaks, control.louder_db())
}

fn heard(blocks: u32, on: u32, mix: impl Fn(u32) -> f32, mastered: impl Fn(u32) -> f32) -> (Vec<f32>, Controller) {
    let (control, mut node) = MasteringMatch::new(RATE);
    let mut rig = Rig::new(&node, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut peaks = Vec::new();
    for n in 0..blocks {
        control.hear(n >= on);
        rig.clear_inputs(FRAMES);
        for (port, gain) in [(0, mastered(n)), (1, mix(n))] {
            for channel in 0..2 {
                for k in 0..FRAMES {
                    let phase = (n * FRAMES + k) as f32 / 48.0 * std::f32::consts::TAU;
                    rig.input::<Audio>(port).unwrap().channel_mut(channel)[k as usize] = gain * phase.sin();
                }
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut node, &block));
        let out = rig.output::<Audio>(0).unwrap().channel(0)[..FRAMES as usize].iter();
        peaks.push(out.fold(0.0f32, |most, sample| most.max(sample.abs())));
        block = block.next();
    }
    (peaks, control)
}

#[test]
fn it_is_said_to_be_heard_only_once_it_is() {
    let after = |blocks, on| heard(blocks, on, |_| 0.1, |_| 0.4).1.is_heard();
    assert!(!after(40, 0), "asked for, and its level not known yet");
    assert!(after(100, 0));
    assert!(!after(100, 200), "never asked for");
}

#[test]
fn switched_on_it_is_as_loud_as_the_mix_at_once_and_never_louder() {
    let (peaks, louder) = played(300, 150, |_| 0.1, |_| 0.4);
    let most = peaks.iter().copied().fold(0.0, f32::max);
    assert!(most < 0.1005, "never above the mix: {most}");
    let least = peaks.iter().copied().fold(1.0, f32::min);
    assert!(least > 0.0995, "nor below it: {least}");
    assert!((louder.unwrap() - 12.04).abs() < 0.05, "{louder:?}");
}

#[test]
fn switched_on_before_anything_played_it_waits_until_it_knows_how_loud_it_is() {
    let (peaks, _) = played(200, 0, |_| 0.1, |_| 0.8);
    assert!(peaks.iter().all(|peak| *peak < 0.1005), "{peaks:?}");
}

#[test]
fn a_quieter_section_is_heard_as_quiet_as_it_is() {
    let (peaks, louder) = played(300, 100, |_| 0.2, |_| 0.1);
    assert!((peaks[299] - 0.1).abs() < 1e-3, "never turned up: {}", peaks[299]);
    assert!((louder.unwrap() + 6.02).abs() < 0.05, "{louder:?}");
}

#[test]
fn a_quiet_verse_after_a_loud_chorus_does_not_stand_out() {
    // The limiter lifts the verse by 12 dB, and the chorus not at all.
    let chorus = |n| n < 600;
    let (peaks, _) = played(
        1_200,
        100,
        |n| if chorus(n) { 0.5 } else { 0.05 },
        |n| if chorus(n) { 0.5 } else { 0.2 },
    );
    let chorus_most = peaks[..600].iter().copied().fold(0.0, f32::max);
    assert!(chorus_most < 0.501, "{chorus_most}");
    // Never as loud as the chorus it follows, and within 1 dB of the mix
    // once the chorus is out of the 0.4 s it's judged over.
    assert!(peaks[600..].iter().all(|peak| *peak <= 0.201), "{:?}", &peaks[598..620]);
    let late = peaks[1_100..].iter().copied().fold(0.0, f32::max);
    assert!(late < 0.0565, "{late}");
}

/// The mix is heard, a loud chorus ends, and it's switched on in the verse
/// the limiter lifts by 12 dB: judged by the chorus it would jump by those.
#[test]
fn switched_on_in_a_quiet_verse_just_after_a_chorus_it_does_not_jump() {
    let chorus = |n| n < 600;
    for after in [610, 620, 650, 700, 800] {
        let (peaks, _) = played(
            1_400,
            after,
            |n| if chorus(n) { 0.5 } else { 0.05 },
            |n| if chorus(n) { 0.5 } else { 0.2 },
        );
        let most = peaks[after as usize..].iter().copied().fold(0.0, f32::max);
        assert!(most < 0.0565, "on {after}: {most} beside a mix of 0.05");
    }
}

#[test]
fn silence_and_a_broken_effect_change_nothing_of_it() {
    let (peaks, louder) = played(50, 0, |_| 0.0, |_| 0.0);
    assert!(peaks.iter().all(|peak| *peak == 0.0) && louder.is_none());
    let broken = |n| if (120..130).contains(&n) { f32::NAN } else { 0.4 };
    let (peaks, louder) = played(400, 100, |_| 0.1, broken);
    assert!(peaks.iter().all(|peak| peak.is_finite() && *peak < 0.1005), "{peaks:?}");
    assert!((louder.unwrap() - 12.04).abs() < 1.0, "{louder:?}");
}
