//! A track's MIDI out to a port (REAPER's `I_MIDIHWOUT`): a node that
//! sends each message of its input to an output slot on its frame of the
//! block, through [`crate::live::MidiIn::after`], each on its own channel
//! or moved to one.

use held_notes::Held;
use midi::{Midi, MidiEvent};
use processor::{Inputs, Outputs, Port, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;

use crate::live::ToPort;

/// Where a track's MIDI goes: an output slot (none while its port isn't
/// open: dropped), and the channel (1 to 16) its channel messages are
/// moved to, or none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sending {
    pub slot: Option<u16>,
    pub channel: Option<u8>,
}

impl Sending {
    /// `event` as it leaves: a channel message moved to the channel, if
    /// one is set; anything else as it is.
    pub fn moved(self, mut event: MidiEvent) -> MidiEvent {
        let status = event.bytes[0];
        if let (0x80..=0xef, Some(channel @ 1..=16)) = (status, self.channel) {
            event.bytes[0] = (status & 0xf0) | (channel - 1);
        }
        event
    }
}

/// The node.
pub struct TrackOut {
    to: Producer<ToPort>,
    changes: Consumer<Sending>,
    sending: Sending,
    /// What is down on the synth it goes to: let go of when it goes to
    /// another, or on another channel.
    held: Held,
}

/// A node sending into `to` as `sending` says, and where to tell it
/// another.
pub fn track_out(to: Producer<ToPort>, sending: Sending) -> (TrackOut, Producer<Sending>) {
    let (tell, changes) = RingBuffer::new(8);
    let node = TrackOut {
        to,
        changes,
        sending,
        held: Held::default(),
    };
    (node, tell)
}

const PORTS: &[Port] = &[Port::input::<Midi>("in")];

impl Processor for TrackOut {
    fn name(&self) -> &'static str {
        "midi output"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        while let Ok(sending) = self.changes.pop() {
            if sending == self.sending {
                continue;
            }
            if let Some(slot) = self.sending.slot {
                let to = &mut self.to;
                self.held.let_go(0, |event| to.push(ToPort { slot, event }).is_ok());
            }
            self.held = Held::default();
            self.sending = sending;
        }
        let (Some(slot), Some(midi)) = (self.sending.slot, inputs.get::<Midi>(0)) else {
            return;
        };
        for event in midi.iter() {
            let event = self.sending.moved(*event);
            if self.to.push(ToPort { slot, event }).is_ok() {
                self.held.heard(&event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_message_is_moved_to_the_channel_and_anything_else_is_left() {
        let on_1 = MidiEvent::note_on(7, 0, 60, 100);
        let to_10 = Sending {
            slot: Some(0),
            channel: Some(10),
        };
        assert_eq!(to_10.moved(on_1), MidiEvent::note_on(7, 9, 60, 100));
        assert_eq!(
            Sending {
                slot: Some(0),
                channel: None
            }
            .moved(on_1),
            on_1,
            "its own channel"
        );
        let clock = MidiEvent {
            offset: 0,
            bytes: [0xf8, 0, 0],
            turn: None,
        };
        assert_eq!(to_10.moved(clock), clock, "a system message has no channel");
    }

    /// A block's messages leave for the slot it's told, moved to its
    /// channel; with no slot, nothing leaves.
    #[test]
    fn a_block_s_messages_go_to_the_slot_it_is_told() {
        let (to, mut sent) = RingBuffer::new(16);
        let (mut node, mut tell) = track_out(to, Sending::default());
        let format = processor::Format {
            max_frames: 480,
            channels: 2,
            events: 64,
        };
        let mut rig = processor::Rig::new(&node, &format);
        let block = Block::new(0, 480, time::SampleRate::constant(48_000));
        let play = |rig: &mut processor::Rig, node: &mut TrackOut| {
            rig.clear_inputs(480);
            rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(12, 0, 60, 100));
            rig.run(node, &block);
        };
        play(&mut rig, &mut node);
        assert!(sent.pop().is_err(), "nowhere to go: dropped");
        assert!(
            tell.push(Sending {
                slot: Some(3),
                channel: Some(2)
            })
            .is_ok()
        );
        play(&mut rig, &mut node);
        assert_eq!(
            sent.pop(),
            Ok(ToPort {
                slot: 3,
                event: MidiEvent::note_on(12, 1, 60, 100)
            })
        );
        assert!(sent.pop().is_err(), "once");
        // Another channel, the key still down: it comes up where it went down.
        let on_5 = Sending {
            slot: Some(3),
            channel: Some(5),
        };
        assert!(tell.push(on_5).is_ok());
        play(&mut rig, &mut node);
        let left: Vec<_> = std::iter::from_fn(|| sent.pop().ok()).map(|out| (out.slot, out.event)).collect();
        assert_eq!(left, [(3, MidiEvent::note_off(0, 1, 60)), (3, MidiEvent::note_on(12, 4, 60, 100))]);
        // To another synth with the key down: it comes up on the first.
        let elsewhere = Sending {
            slot: Some(4),
            channel: None,
        };
        assert!(tell.push(elsewhere).is_ok());
        play(&mut rig, &mut node);
        let left: Vec<_> = std::iter::from_fn(|| sent.pop().ok()).collect();
        let up = ToPort {
            slot: 3,
            event: MidiEvent::note_off(0, 4, 60),
        };
        let on = ToPort {
            slot: 4,
            event: MidiEvent::note_on(12, 0, 60, 100),
        };
        assert_eq!(left, [up, on]);
    }
}
