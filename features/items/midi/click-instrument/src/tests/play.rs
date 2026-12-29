//! The click instrument by hand: MIDI in, sound out, frames compared. And
//! no allocation while it plays.

use crate::{ClickInstrument, LEVEL};
use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_conventions::click;
use processor::{Format, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: 256,
    channels: 2,
    events: 16,
};

/// Run `blocks` blocks of 256, with `events` as (frame from the start,
/// event); the left channel.
fn run(events: &[(u32, MidiEvent)], blocks: u32) -> Vec<f32> {
    let mut instrument = ClickInstrument::new(RATE);
    let mut rig = Rig::new(&instrument, &FORMAT);
    let mut left = Vec::new();
    let mut block = Block::new(0, 256, RATE);
    for n in 0..blocks {
        rig.clear_inputs(256);
        let input = rig.input::<Midi>(0).expect("a MIDI input");
        for (at, event) in events.iter().filter(|(at, _)| at / 256 == n) {
            assert!(input.push(MidiEvent {
                offset: at % 256,
                ..*event
            }));
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut instrument, &block));
        left.extend_from_slice(rig.output::<Audio>(0).expect("an audio output").channel(0));
        block = block.next();
    }
    left
}

#[test]
fn a_click_note_sounds_on_its_own_frame_as_loud_as_its_velocity() {
    let left = run(
        &[
            (300, MidiEvent::note_on(0, 9, click::ACCENT, 127)),
            (2_000, MidiEvent::note_on(0, 9, click::BEAT, 0)),
            (2_100, MidiEvent::note_on(0, 0, click::SIXTEENTH, 64)),
        ],
        12,
    );
    assert!(left[..300].iter().all(|sample| *sample == 0.0), "silent before it");
    assert_eq!(left[300], LEVEL, "full level on its first frame at velocity 127");
    assert_eq!(left[300 + 960], 0.0, "20 ms later it's over");
    assert!(left[2_000..2_100].iter().all(|sample| *sample == 0.0), "velocity 0 is a note-off");
    assert_eq!(left[2_100], LEVEL * 64.0 / 127.0);
}

#[test]
fn other_notes_and_messages_are_ignored() {
    let left = run(
        &[
            (10, MidiEvent::note_on(0, 0, 64, 100)),
            (20, MidiEvent::note_off(0, 0, click::ACCENT)),
            (
                30,
                MidiEvent {
                    offset: 0,
                    bytes: [0xb0, 7, 100],
                    turn: None,
                },
            ),
        ],
        2,
    );
    assert!(left.iter().all(|sample| *sample == 0.0));
}

#[test]
fn a_new_click_cuts_the_one_sounding() {
    let left = run(
        &[
            (0, MidiEvent::note_on(0, 0, click::BEAT, 127)),
            (100, MidiEvent::note_on(0, 0, click::EIGHTH, 127)),
        ],
        6,
    );
    assert_eq!((left[0], left[100]), (LEVEL, LEVEL), "the second starts from its first sample");
    assert_ne!(left[100 + 959], 0.0, "and lasts its own 20 ms");
    assert_eq!(left[100 + 960], 0.0);
}

/// Notes that start, cut one another and end: a block allocates nothing
/// (`run` counts the allocator around every block).
#[test]
fn a_block_allocates_nothing_while_notes_start_cut_and_end() {
    let _ = run(
        &[
            (10, MidiEvent::note_on(0, 9, click::ACCENT, 127)),
            (300, MidiEvent::note_on(0, 9, click::BEAT, 100)),
            (310, MidiEvent::note_on(0, 9, click::BEAT, 0)),
            (900, MidiEvent::note_on(0, 0, click::SIXTEENTH, 64)),
        ],
        12,
    );
}

#[test]
fn short_sine_notes_keep_their_frequency_level_and_end() {
    for (note, hz, gain, frames) in [(click::HIGH_TONE, 1760.0_f64, 0.5, 205), (click::LOW_TONE, 880.0, 0.25, 218)] {
        let left = run(&[(240, MidiEvent::note_on(0, 0, note, 127))], 2);
        for (n, sample) in left[240..].iter().enumerate() {
            let want = if n < frames {
                gain * (std::f64::consts::TAU * hz * n as f64 / 48000.0).sin()
            } else {
                0.0
            };
            assert!((f64::from(*sample) - want).abs() < 1e-6);
        }
    }
}
