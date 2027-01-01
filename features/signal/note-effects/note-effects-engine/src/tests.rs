//! The processors by hand: a block at a time, frames compared with what is
//! worked out here.

use midi::{Midi, MidiEvent};
use note_effects::{BYPASS, NoteEffect};
use parameters::Normalized;
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

use crate::{NoteEffects, NoteEffectsController, NoteEffectsProcessor};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 256,
};

mod conformance {
    // The processor contract's promises, kept by the one with the most to it.
    processor_conformance::suite!(|| crate::NoteEffects::new(note_effects::NoteEffect::Arpeggiator, time::SampleRate::constant(48_000)).1);
}

struct Played {
    controller: NoteEffectsController,
    processor: NoteEffectsProcessor,
    rig: Rig,
    block: Block,
    out: Vec<(u64, [u8; 3])>,
}

impl Played {
    fn new(effect: NoteEffect) -> Played {
        let (controller, processor) = NoteEffects::new(effect, RATE);
        let rig = Rig::new(&processor, &FORMAT);
        Played {
            controller,
            processor,
            rig,
            block: Block::new(0, 512, RATE),
            out: Vec::new(),
        }
    }

    /// Put `bpm` on the timeline from the next block's first frame.
    fn play(&mut self, bpm: f64) {
        self.rig.input::<Timeline>(1).expect("a timeline").push(TimelineEvent {
            position: Samples(self.block.start as i64),
            playing: true,
            bpm,
            ..TimelineEvent::default()
        });
    }

    fn until(&mut self, to: u64, notes: &[(u64, [u8; 3])]) {
        while self.block.start < to {
            let midi = self.rig.input::<Midi>(0).expect("notes in");
            for (frame, bytes) in notes {
                if let Some(offset) = self.block.offset_of(*frame) {
                    midi.push(MidiEvent {
                        offset,
                        bytes: *bytes,
                        turn: None,
                    });
                }
            }
            let (rig, processor, block) = (&mut self.rig, &mut self.processor, &self.block);
            architect::rt::assert_no_alloc(|| rig.run(processor, block));
            let out = self.rig.output::<Midi>(0).expect("notes out");
            self.out
                .extend(out.iter().map(|event| (self.block.start + u64::from(event.offset), event.bytes)));
            self.rig.clear_inputs(512);
            self.block = self.block.next();
        }
    }

    fn starts(&self) -> Vec<u64> {
        let starts = self.out.iter().filter(|(_, bytes)| bytes[0] == 0x90);
        starts.map(|(at, _)| *at).collect()
    }
}

#[test]
fn an_arp_follows_the_transports_tempo_from_one_event_and_allocates_nothing() {
    let mut played = Played::new(NoteEffect::Arpeggiator);
    played.play(60.0);
    // A sixteenth at 60 bpm is 12,000 frames.
    played.until(40_000, &[(0, [0x90, 60, 100])]);
    assert_eq!(played.starts(), [0, 12_000, 24_000, 36_000]);
}

#[test]
fn a_tempo_change_mid_block_moves_the_steps_after_it() {
    let mut played = Played::new(NoteEffect::Arpeggiator);
    played.play(120.0);
    played.until(5_120, &[(0, [0x90, 60, 100])]);
    // From frame 5,220, half as fast: 780 frames at 120 are left.
    played.rig.input::<Timeline>(1).expect("a timeline").push(TimelineEvent {
        offset: 100,
        position: Samples(5_220),
        playing: true,
        bpm: 60.0,
        quarters_past: 5_220.0 / 48_000.0,
        ..TimelineEvent::default()
    });
    played.until(20_000, &[]);
    assert_eq!(played.starts(), [0, 5_220 + 2 * 780, 5_220 + 2 * 780 + 12_000]);
}

#[test]
fn its_values_and_its_envelopes_are_heard_from_a_blocks_start() {
    let mut played = Played::new(NoteEffect::Transpose);
    // −48 to 48: three quarters of the way is 24 up.
    played.controller.set_all([(0, Normalized::new(0.75)), (99, Normalized::new(1.0))]);
    played.until(512, &[(10, [0x90, 40, 100]), (20, [0x80, 40, 0])]);
    assert_eq!(played.out, [(10, [0x90, 64, 100]), (20, [0x80, 64, 0])]);
    played.out.clear();
    played.processor.automate(512, 0, 0.5);
    played.until(1_024, &[(600, [0x90, 40, 100])]);
    assert_eq!(played.out, [(600, [0x90, 40, 100])]);
}

#[test]
fn every_note_on_has_an_off_when_the_block_is_bypassed_or_removed() {
    for effect in NoteEffect::ALL {
        let mut played = Played::new(effect);
        played.play(120.0);
        played.until(6_200, &[(0, [0x90, 60, 100]), (6_100, [0x90, 64, 100])]);
        played.processor.automate(played.block.start, BYPASS, 1.0);
        played.until(7_000, &[]);
        let mut held = held_notes::Held::default();
        for (_, bytes) in &played.out {
            held.heard(&MidiEvent {
                offset: 0,
                bytes: *bytes,
                turn: None,
            });
        }
        assert_eq!(held, held_notes::Held::default(), "{effect:?}");
    }
}

#[test]
fn it_says_its_block_and_has_no_latency() {
    for effect in NoteEffect::ALL {
        let (_, processor) = NoteEffects::new(effect, RATE);
        assert_eq!((processor.name(), processor.latency()), (effect.name(), 0));
    }
}
