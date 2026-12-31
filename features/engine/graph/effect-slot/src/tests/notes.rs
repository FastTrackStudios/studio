//! A slot over a MIDI effect: bypassed by being told, and what it has
//! sounding known to whoever ends it.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use curve::Point;
use midi::{Midi, MidiEvent};
use processor::{Direction, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, Samples};
use transport::{Timeline, TimelineEvent};

use super::slot::{FORMAT, RATE};
use crate::{BYPASS_LANE, EffectSlot, EffectSlotController, Lanes, Unavailable};

const NOTES: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Midi>("midi")];

/// An octave up; off, as it came. It counts how often it's told.
struct Octave {
    off: bool,
    told: Arc<AtomicUsize>,
}

impl Processor for Octave {
    fn name(&self) -> &'static str {
        "octave"
    }
    fn ports(&self) -> &[Port] {
        NOTES
    }
    fn automate(&mut self, _: u64, lane: u32, value: f64) {
        if lane == BYPASS_LANE {
            self.off = value >= 0.5;
            self.told.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Midi>(0)) else {
            return;
        };
        for event in input.iter() {
            let [status, key, value] = event.bytes;
            let key = if self.off { key } else { key + 12 };
            out.push(MidiEvent {
                bytes: [status, key, value],
                ..*event
            });
        }
    }
}

struct Played {
    slot: EffectSlot,
    controller: EffectSlotController,
    told: Arc<AtomicUsize>,
    rig: Rig,
    block: Block,
}

impl Played {
    fn new(on: bool) -> Played {
        let told = Arc::new(AtomicUsize::new(0));
        let effect = Octave {
            off: false,
            told: told.clone(),
        };
        let (controller, slot) = EffectSlot::new(Box::new(effect), RATE, 2, on, 1.0);
        Played {
            rig: Rig::new(&slot, &FORMAT),
            slot,
            controller,
            told,
            block: Block::new(0, 256, RATE),
        }
    }

    /// The keys started in a block with these messages.
    fn hear(&mut self, messages: &[[u8; 3]]) -> Vec<u8> {
        self.rig.clear_inputs(256);
        let midi = self.rig.input::<Midi>(0).expect("notes in");
        for bytes in messages {
            midi.push(MidiEvent {
                offset: 0,
                bytes: *bytes,
                turn: None,
            });
        }
        // An envelope is read where the song is.
        let mut inputs = self.slot.ports().iter().filter(|port| port.direction == Direction::Input);
        let timeline = inputs.position(|port| port.name == "timeline").expect("a timeline");
        self.rig.input::<Timeline>(timeline).unwrap().push(TimelineEvent {
            position: Samples(self.block.start as i64),
            playing: true,
            bpm: 120.0,
            ..TimelineEvent::default()
        });
        self.rig.run(&mut self.slot, &self.block);
        self.block = self.block.next();
        let out = self.rig.output::<Midi>(0).expect("notes out");
        out.iter().filter_map(MidiEvent::started_note).map(|(key, _)| key).collect()
    }
}

const DOWN: [u8; 3] = [0x90, 60, 100];
const UP: [u8; 3] = [0x80, 60, 0];

#[test]
fn a_midi_effect_is_told_once_that_it_is_bypassed() {
    let mut played = Played::new(true);
    assert_eq!(played.hear(&[DOWN, UP]), [72]);
    assert_eq!(played.told.load(Ordering::Relaxed), 1, "how it is, before its first block");
    played.controller.follow(false, 1.0);
    played.hear(&[]);
    assert_eq!(played.hear(&[DOWN, UP]), [60], "it still runs: its notes pass through it");
    assert_eq!(played.told.load(Ordering::Relaxed), 2);
    // One that opens bypassed is told so before its first note.
    assert_eq!(Played::new(false).hear(&[DOWN, UP]), [60]);
}

#[test]
fn its_bypass_envelope_tells_it_too() {
    let mut played = Played::new(true);
    played.controller.play(Lanes::new([(BYPASS_LANE, vec![Point::new(0.0, 1.0)])]));
    played.hear(&[]);
    assert_eq!(played.hear(&[DOWN, UP]), [60]);
}

/// Taken out with a key down, the notes it left sounding can be ended by
/// whoever took it out.
#[test]
fn what_it_has_sounding_is_known_outside_it() {
    let mut played = Played::new(true);
    played.hear(&[DOWN]);
    let held = played.controller.holds().expect("it's a MIDI effect");
    let (mut lets_go, _) = held_notes::LetGo::new(held);
    let mut rig = Rig::new(&lets_go, &FORMAT);
    rig.run(&mut lets_go, &played.block);
    let ended: Vec<[u8; 3]> = rig.output::<Midi>(0).expect("notes out").iter().map(|event| event.bytes).collect();
    assert!(ended.iter().any(|bytes| bytes[..2] == [0x80, 72]), "{ended:?}");
    // One of sound has none.
    let (sound, _) = EffectSlot::new(Box::new(Unavailable::default()), RATE, 2, true, 1.0);
    assert!(sound.holds().is_none());
}

#[test]
fn notes_go_through_one_that_cant_be_found() {
    let mut missing = Unavailable::notes();
    let mut rig = Rig::new(&missing, &FORMAT);
    rig.input::<Midi>(0).expect("notes in").push(MidiEvent::note_on(5, 0, 60, 100));
    rig.run(&mut missing, &Block::new(0, 256, RATE));
    let out: Vec<_> = rig.output::<Midi>(0).expect("notes out").iter().copied().collect();
    assert_eq!(out, [MidiEvent::note_on(5, 0, 60, 100)]);
}
