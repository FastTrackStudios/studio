//! A track's MIDI out to a port (REAPER's `I_MIDIHWOUT`): a node that
//! sends each message of its input to an output slot on its frame of the
//! block, through [`crate::live::MidiIn::after`], each on its own channel
//! or moved to one.

use held_notes::{Held, channels::Channels};
use midi::{Midi, MidiEvent};
use processor::{Inputs, Outputs, Port, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;

use crate::live::ToPort;

/// A synth's patch: its bank, as the two controllers a synth is told it by
/// (either not sent), and its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patch {
    pub high: Option<u8>,
    pub low: Option<u8>,
    pub program: u8,
}

impl Patch {
    /// Program `program` of bank `bank` (0 to 16383), or of the one it's in.
    pub fn new(bank: Option<u16>, program: u8) -> Patch {
        Patch {
            high: bank.map(|bank| (bank >> 7) as u8 & 0x7f),
            low: bank.map(|bank| bank as u8 & 0x7f),
            program: program & 0x7f,
        }
    }

    /// What puts `channel` (0 to 15) on it: the bank before the program.
    pub fn messages(self, channel: u8) -> impl Iterator<Item = [u8; 3]> {
        let bank = |controller, value: Option<u8>| value.map(|value| [0xb0 | channel, controller, value]);
        let program = Some([0xc0 | channel, self.program, 0]);
        [bank(0, self.high), bank(32, self.low), program].into_iter().flatten()
    }
}

/// Where a track's MIDI goes: an output slot (none while its port isn't
/// open: dropped), and the channel (1 to 16) its channel messages are
/// moved to, or none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sending {
    pub slot: Option<u16>,
    /// Which opening of that port it is ([`crate::MidiPorts::opening`]):
    /// another after it was unplugged, and what's behind it knows nothing.
    pub opening: u32,
    pub channel: Option<u8>,
    /// The patch each channel is put on whatever the track says, by the
    /// channel it leaves on.
    pub patches: [Option<Patch>; 16],
}

impl Sending {
    /// `event` as it leaves: a channel message moved to the channel, if
    /// one is set; anything else as it is.
    pub fn moved(&self, mut event: MidiEvent) -> MidiEvent {
        let status = event.bytes[0];
        if let (0x80..=0xef, Some(channel @ 1..=16)) = (status, self.channel) {
            event.bytes[0] = (status & 0xf0) | (channel - 1);
        }
        event
    }

    /// The channels it puts on a patch, a bit each.
    fn chosen(&self) -> u16 {
        let bits = (0..16).filter(|channel| self.patches[*channel].is_some());
        bits.fold(0, |bits, channel| bits | 1 << channel)
    }
}

/// Whether a message chooses a patch: a program, or the bank before one.
fn chooses(bytes: [u8; 3]) -> bool {
    matches!((bytes[0] & 0xf0, bytes[1]), (0xc0, _) | (0xb0, 0 | 32))
}

/// The node.
pub struct TrackOut {
    to: Producer<ToPort>,
    changes: Consumer<Sending>,
    sending: Sending,
    /// What is down on the synth it goes to: let go of when it goes to
    /// another, or on another channel.
    held: Held,
    /// What the track last said on each of its own channels, sent or not: a
    /// synth it comes to, or plugged in again, is put on it.
    said: Channels,
    /// What the synth it goes to has been told of that, while it's `behind`.
    told: Channels,
    behind: bool,
    /// The channels whose chosen patch hasn't been sent, a bit each.
    owed: u16,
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
        said: Channels::UNSAID,
        told: Channels::UNSAID,
        behind: false,
        owed: sending.chosen(),
    };
    (node, tell)
}

impl TrackOut {
    /// Goes on as `sending` says. Real-time safe.
    fn go(&mut self, sending: Sending) {
        let before = std::mem::replace(&mut self.sending, sending);
        if (before.slot, before.opening, before.channel) == (sending.slot, sending.opening, sending.channel) {
            // Said with what comes next on the channel: what sounds on it
            // may be the song before's.
            let new = (0..16).filter(|channel| before.patches[*channel] != sending.patches[*channel]);
            self.owed = new.fold(self.owed, |bits, channel| bits | 1 << channel) & sending.chosen();
            return;
        }
        if let Some(slot) = before.slot {
            let to = &mut self.to;
            self.held.let_go(0, |event| to.push(ToPort { slot, event }).is_ok());
        }
        self.held = Held::default();
        self.told = Channels::UNSAID;
        self.owed = sending.chosen();
        self.behind = true;
    }

    /// The synth in `slot` put on what the track has said; whether there
    /// was room for all of it. Real-time safe.
    fn catch_up(&mut self, slot: u16) -> bool {
        let (sending, to) = (&self.sending, &mut self.to);
        let mut send = |bytes| {
            let event = sending.moved(MidiEvent {
                offset: 0,
                bytes,
                turn: None,
            });
            let ours = chooses(event.bytes) && sending.patches[usize::from(event.bytes[0] & 0x0f)].is_some();
            ours || to.push(ToPort { slot, event }).is_ok()
        };
        let mut all = self.said.catch_up(&mut self.told, &mut send);
        for (channel, (bend, told)) in (0..16_u8).zip(self.said.bends.iter().zip(&mut self.told.bends)) {
            if let Some([low, high]) = bend.filter(|_| *bend != *told) {
                if send([0xe0 | channel, low, high]) {
                    *told = *bend;
                } else {
                    all = false;
                }
            }
        }
        for channel in 0..16 {
            all &= self.choose(slot, channel, 0);
        }
        all
    }

    /// `channel` put on its chosen patch, if that's still to do; whether
    /// it is on it. Real-time safe.
    fn choose(&mut self, slot: u16, channel: u8, offset: u32) -> bool {
        let bit = 1 << channel;
        if self.owed & bit == 0 {
            return true;
        }
        let Some(patch) = self.sending.patches[usize::from(channel)] else {
            return true;
        };
        let sent = patch.messages(channel).all(|bytes| {
            let event = MidiEvent { offset, bytes, turn: None };
            self.to.push(ToPort { slot, event }).is_ok()
        });
        if sent {
            self.owed &= !bit;
        }
        sent
    }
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
            if sending != self.sending {
                self.go(sending);
            }
        }
        if let (true, Some(slot)) = (self.behind, self.sending.slot) {
            self.behind = !self.catch_up(slot);
        }
        let Some(midi) = inputs.get::<Midi>(0) else { return };
        for event in midi.iter() {
            self.said.say(event.bytes);
            let Some(slot) = self.sending.slot else { continue };
            let event = self.sending.moved(*event);
            let [status, _, value] = event.bytes;
            let channel = status & 0x0f;
            if status < 0xf0 && self.sending.patches[usize::from(channel)].is_some() {
                let ours = chooses(event.bytes);
                if ours || (status & 0xf0 == 0x90 && value > 0) {
                    self.choose(slot, channel, event.offset);
                }
                if ours {
                    continue;
                }
            }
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
            ..Sending::default()
        };
        assert_eq!(to_10.moved(on_1), MidiEvent::note_on(7, 9, 60, 100));
        assert_eq!(
            Sending {
                slot: Some(0),
                ..Sending::default()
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
                channel: Some(2),
                ..Sending::default()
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
            ..Sending::default()
        };
        assert!(tell.push(on_5).is_ok());
        play(&mut rig, &mut node);
        let left: Vec<_> = std::iter::from_fn(|| sent.pop().ok()).map(|out| (out.slot, out.event)).collect();
        assert_eq!(left, [(3, MidiEvent::note_off(0, 1, 60)), (3, MidiEvent::note_on(12, 4, 60, 100))]);
        // To another synth with the key down: it comes up on the first.
        let elsewhere = Sending {
            slot: Some(4),
            ..Sending::default()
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

    /// A node on `sending`, and what it sends of each block's messages.
    fn playing(sending: Sending) -> (impl FnMut(&[[u8; 3]]) -> Vec<[u8; 3]>, Producer<Sending>) {
        let (to, mut sent) = RingBuffer::new(256);
        let (mut node, tell) = track_out(to, sending);
        let format = processor::Format {
            max_frames: 480,
            channels: 2,
            events: 64,
        };
        let mut rig = processor::Rig::new(&node, &format);
        let block = Block::new(0, 480, time::SampleRate::constant(48_000));
        let play = move |messages: &[[u8; 3]]| {
            rig.clear_inputs(480);
            for bytes in messages {
                rig.input::<Midi>(0).unwrap().push(MidiEvent {
                    offset: 7,
                    bytes: *bytes,
                    turn: None,
                });
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut node, &block));
            std::iter::from_fn(|| sent.pop().ok()).map(|out| out.event.bytes).collect()
        };
        (play, tell)
    }

    const ON: [u8; 3] = [0x90, 60, 100];

    #[test]
    fn a_replugged_port_gets_the_current_state_again() {
        let port = |slot, opening| Sending {
            slot,
            opening,
            channel: Some(3),
            ..Sending::default()
        };
        let (mut play, mut tell) = playing(port(Some(1), 1));
        let song = [[0xb0, 0, 1], [0xb0, 32, 2], [0xc0, 9, 0], [0xb0, 7, 90], [0xe0, 0, 80], ON];
        assert_eq!(play(&song).len(), song.len());
        assert!(tell.push(port(None, 1)).is_ok());
        assert_eq!(play(&[]), [[0x82, 60, 0], [0xe2, 0, 64]], "what it held is let go");
        assert!(play(&[[0xb0, 7, 70], [0xc0, 11, 0]]).is_empty(), "it's unplugged");
        assert!(tell.push(port(Some(1), 2)).is_ok());
        let on = [
            [0xb2, 0, 1],
            [0xb2, 7, 70],
            [0xb2, 32, 2],
            [0xc2, 11, 0],
            [0xe2, 0, 80],
            [0x92, 60, 100],
        ];
        assert_eq!(play(&[ON]), on, "as it is now, before the next note");
        assert_eq!(play(&[ON]), [[0x92, 60, 100]], "once");
    }

    #[test]
    fn a_chosen_patch_replaces_the_songs_on_its_channel_and_allocates_nothing() {
        let mut chosen = Sending {
            slot: Some(1),
            ..Sending::default()
        };
        chosen.patches[2] = Some(Patch::new(Some(130), 12));
        let (mut play, mut tell) = playing(chosen);
        assert_eq!(play(&[[0x92, 60, 0]]), [[0x92, 60, 0]], "a key coming up asks for nothing");
        let song = [[0xb2, 0, 9], [0xc2, 3, 0], [0xb2, 7, 100], [0x92, 60, 100], [0xc0, 3, 0]];
        let sent = [
            [0xb2, 0, 1],
            [0xb2, 32, 2],
            [0xc2, 12, 0],
            [0xb2, 7, 100],
            [0x92, 60, 100],
            [0xc0, 3, 0],
        ];
        assert_eq!(play(&song), sent);
        assert!(play(&[[0xc2, 4, 0]]).is_empty(), "nor the song's next");
        // Another, with a song that says nothing of patches.
        chosen.patches[2] = Some(Patch::new(None, 5));
        assert!(tell.push(chosen).is_ok());
        assert!(play(&[]).is_empty());
        assert_eq!(play(&[[0x92, 62, 100]]), [[0xc2, 5, 0], [0x92, 62, 100]]);
    }
}
