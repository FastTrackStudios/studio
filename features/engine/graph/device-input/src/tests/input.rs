//! A track's input, called by hand: the device's channel it takes, on both
//! sides; heard always, never, or only while the transport is stopped; a
//! channel the device hasn't is silence; nothing is allocated.

use crate::{Heard, Hearing, TrackInput, device_input};
use audio::{Audio, AudioBuffer};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// One block of a 4-channel device whose channel `n` plays `n + 1` tenths
/// (frame `k` adds `k` millionths), through a track input `hearing`, the
/// transport `playing`: its two sides.
fn heard(hearing: Hearing, playing: bool) -> [Vec<f32>; 2] {
    let (mut writer, reader) = device_input(4, FRAMES as usize);
    let (_, mut node) = TrackInput::new(reader, hearing);
    let mut device = AudioBuffer::new(4, FRAMES);
    for channel in 0..4 {
        for (k, sample) in device.channel_mut(channel).iter_mut().enumerate() {
            *sample = (channel as f32 + 1.0) / 10.0 + k as f32 / 1e6;
        }
    }
    let mut rig = Rig::new(&node, &FORMAT);
    rig.clear_inputs(FRAMES);
    rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
        offset: 0,
        position: Samples(0),
        playing,
        bpm: 120.0,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    });
    architect::rt::assert_no_alloc(|| {
        writer.write(FRAMES, &device);
        rig.run(&mut node, &Block::new(0, FRAMES, RATE));
    });
    let out = rig.output::<Audio>(0).unwrap();
    [out.channel(0).to_vec(), out.channel(1).to_vec()]
}

fn hearing(channel: u32, heard: Heard) -> Hearing {
    Hearing {
        channel,
        pair: false,
        heard,
    }
}

/// A stereo pair from input 2: input 2 on the left, input 3 on the right.
#[test]
fn a_pair_on_its_two_sides() {
    let [left, right] = heard(
        Hearing {
            channel: 2,
            pair: true,
            heard: Heard::Always,
        },
        true,
    );
    assert_eq!(left, (0..FRAMES).map(|k| 0.3 + k as f32 / 1e6).collect::<Vec<f32>>());
    assert_eq!(right, (0..FRAMES).map(|k| 0.4 + k as f32 / 1e6).collect::<Vec<f32>>());
}

#[test]
fn its_channel_on_both_sides() {
    let [left, right] = heard(hearing(2, Heard::Always), true);
    let expected: Vec<f32> = (0..FRAMES).map(|k| 0.3 + k as f32 / 1e6).collect();
    assert_eq!(left, expected);
    assert_eq!(right, expected);
}

#[test]
fn never_heard_is_silence() {
    let [left, right] = heard(hearing(0, Heard::Never), false);
    assert!(left.iter().chain(&right).all(|sample| *sample == 0.0));
}

#[test]
fn on_auto_it_is_heard_only_while_stopped() {
    let [stopped, _] = heard(hearing(1, Heard::WhileStopped), false);
    let [playing, _] = heard(hearing(1, Heard::WhileStopped), true);
    assert_eq!(stopped[0], 0.2);
    assert!(playing.iter().all(|sample| *sample == 0.0));
}

#[test]
fn a_channel_the_device_hasnt_is_silence() {
    let [left, _] = heard(hearing(9, Heard::Always), true);
    assert!(left.iter().all(|sample| *sample == 0.0));
}

/// Every way of hearing, stopped and playing: a block allocates nothing
/// (`heard` counts the allocator around the write and the run).
#[test]
fn a_block_allocates_nothing_however_the_input_is_heard() {
    for heard_as in [Heard::Always, Heard::Never, Heard::WhileStopped] {
        for playing in [false, true] {
            let _ = heard(hearing(1, heard_as), playing);
        }
    }
}

/// What an input meter shows: the loudest sample either way since it was
/// last read, whatever is monitored.
#[test]
fn a_meter_reads_each_channels_loudest_since_it_last_did_and_allocates_nothing() {
    let (mut writer, reader) = device_input(2, FRAMES as usize);
    let mut device = AudioBuffer::new(1, FRAMES);
    assert_eq!(reader.take_peaks(), [0.0, 0.0]);
    for sample in [0.25, -0.5, 0.125] {
        device.channel_mut(0).fill(0.0);
        device.channel_mut(0)[7] = sample;
        architect::rt::assert_no_alloc(|| writer.write(FRAMES, &device));
    }
    assert_eq!(reader.take_peaks(), [0.5, 0.0], "a channel the device hasn't is silent");
    assert_eq!(reader.take_peaks(), [0.0, 0.0], "counted afresh");
}
