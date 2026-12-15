//! A synced pre-delay follows the transport's tempo from the reverb's
//! `timeline` input, as the plug-in's followed the host's: an eighth note
//! is 250 ms at 120 bpm and 500 ms at 60, the tail's first sound that long
//! after the click. With no timeline (run by hand) it plays its free time.

use audio::Audio;
use reverb::id;
use reverb_engine::{Reverb, Values};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 512;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// All wet, its pre-delay synced to an eighth note (or free at 20 ms).
fn eighth_pre_delay() -> Values {
    let mut values = Values::default();
    let at = |name: &str| reverb::position(name).expect("a reverb parameter");
    values.0[at(id::MIX)] = 1.0;
    values.0[at(id::PREDELAY_SYNC)] = 1.0;
    // An eighth: its place among the note values (`dsp_core::time::MusicalTime::ALL`).
    values.0[at(id::PREDELAY_NOTE)] = 9.0;
    values
}

/// Where the reverb first sounds after a click on frame 1,000, the
/// transport at `bpm` (or no timeline).
fn first_sound(bpm: Option<f64>) -> usize {
    let (_, mut reverb) = Reverb::with_values(eighth_pre_delay(), RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    while heard.len() < 48_000 {
        rig.clear_inputs(FRAMES);
        let start = block.start as usize;
        if (start..start + FRAMES as usize).contains(&1_000) {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[1_000 - start] = 1.0;
            }
        }
        if let Some(bpm) = bpm {
            rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(start as i64),
                playing: true,
                bpm,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
        }
        rig.run(&mut reverb, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    heard.iter().position(|s| s.abs() > 1e-6).expect("the reverb sounds")
}

#[test]
fn a_synced_pre_delay_follows_the_tempo() {
    let at_120 = first_sound(Some(120.0));
    let at_60 = first_sound(Some(60.0));
    // The tail starts at the pre-delay (the algorithm adds a few frames of
    // its own, the same at both tempos).
    assert!((1_000 + 12_000..1_000 + 12_000 + 2_000).contains(&at_120), "{at_120}");
    assert_eq!(at_60 - at_120, 12_000, "250 ms more at half the tempo");
}

#[test]
fn with_no_timeline_a_synced_pre_delay_plays_its_free_time() {
    let free = first_sound(None);
    // 20 ms (960 frames), the contract's default free pre-delay.
    assert!((1_000 + 960..1_000 + 960 + 2_000).contains(&free), "{free}");
    assert!(free < 1_000 + 12_000);
}
