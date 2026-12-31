//! MIDI coming in, into tracks: what a track's MIDI input feeds into its
//! MIDI path (its first instrument, its MIDI outlet), monitored as its
//! strip says.
//!
//! - [`MidiIn`] runs on the audio thread once a block, before the graph:
//!   it reads every input ([`InputReader::read_block`]) and hands each
//!   message to every [`Tap`] whose [`Route`] takes it.
//! - [`LiveInput`] is a tap's node in the graph: what its tap was handed
//!   this block, on its `out`, while it's [`Heard`]. A note or a sustain
//!   pedal it let through is ended when hearing stops or its route is
//!   another, so nothing hangs.
//! - [`MidiInControl`] is the control side: it gives the audio thread the
//!   reader once the ports are open, and makes, re-routes and drops taps.
//!   Whatever the audio thread stops using comes back here to be freed.
//!
//! The audio thread never allocates, locks or waits: taps are a fixed
//! array, and everything crosses in preallocated rings.
//!
//! **The recorder's tap.** [`MidiIn::block_with`] hands every channel
//! message, with its input slot and its frame of the block, to whoever
//! asks beside the taps: the engine pushes them onto the recorder's MIDI
//! ring, which records each armed track's input by its slot and channel,
//! whether or not the track hears it.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

use held_notes::{Held, Shared};
use midi::{Midi, MidiEvent};
use processor::{Event as _, Inputs, Outputs, Port, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;
use transport::Timeline;

use crate::{Clock, InputReader, OutputWriter};

/// Tracks whose input can be heard at once.
pub const TAPS: usize = 64;
/// Nodes that can send MIDI to the ports at once.
pub const OUTS: usize = 64;
/// Messages one sending node holds within a block.
const OUT_LEN: usize = 256;

/// A message a node sends to an output slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToPort {
    pub slot: u16,
    pub event: MidiEvent,
}

/// A sending node's number, while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutId(usize);
/// Messages one tap holds within a block.
const TAP_LEN: usize = 256;
/// Changes crossing to the audio thread, and things crossing back, between
/// two blocks.
const CROSSING: usize = 128;

/// Which messages a track takes: from one input slot or every one, on one
/// channel (1 to 16) or every one. Channel messages only: clock, transport
/// and other system messages are the transport link's, not a track's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub slot: Option<usize>,
    pub channel: Option<u8>,
}

impl Route {
    pub fn takes(&self, slot: usize, event: &MidiEvent) -> bool {
        let status = event.bytes[0];
        (0x80..0xf0).contains(&status)
            && self.slot.is_none_or(|only| only == slot)
            && self.channel.is_none_or(|channel| channel == (status & 0x0f) + 1)
    }
}

/// When a track's input is heard (the strip's monitoring).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Heard {
    Never = 0,
    Always = 1,
    /// Tape style: while the transport is stopped.
    WhileStopped = 2,
}

impl Heard {
    fn of(word: u8) -> Heard {
        match word {
            1 => Heard::Always,
            2 => Heard::WhileStopped,
            _ => Heard::Never,
        }
    }

    pub fn now(self, playing: bool) -> bool {
        match self {
            Heard::Never => false,
            Heard::Always => true,
            Heard::WhileStopped => !playing,
        }
    }
}

/// A tap's number, while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TapId(usize);

struct Tap {
    route: Route,
    to: Producer<MidiEvent>,
}

/// A sending node's ring, and what it has sounding out there.
struct Out {
    from: Consumer<ToPort>,
    held: Held,
    /// The slot that's held on.
    slot: u16,
}

#[expect(
    clippy::large_enum_variant,
    reason = "sent to the audio thread whole through a queue; boxing here would allocate where it is made"
)]
enum ToAudio {
    Reader(InputReader, Clock),
    Writer(OutputWriter),
    Out(usize, Consumer<ToPort>),
    Unout(usize),
    Tap(usize, Route, Producer<MidiEvent>),
    Route(usize, Route),
    Untap(usize),
}

#[expect(
    clippy::large_enum_variant,
    reason = "handed back from the audio thread whole through a queue; boxing here would allocate there"
)]
enum FromAudio {
    Tap(#[allow(dead_code)] Producer<MidiEvent>),
    Out(#[allow(dead_code)] Consumer<ToPort>),
    Writer(#[allow(dead_code)] OutputWriter),
    Reader(#[allow(dead_code)] InputReader, #[allow(dead_code)] Clock),
}

/// The audio thread's end: call [`block`](Self::block) at every block's
/// start, before the graph.
pub struct MidiIn {
    reader: Option<(InputReader, Clock)>,
    taps: [Option<Tap>; TAPS],
    writer: Option<OutputWriter>,
    outs: [Option<Out>; OUTS],
    /// When this block started, on the ports' clock.
    block_us: u64,
    changes: Consumer<ToAudio>,
    back: Producer<FromAudio>,
}

/// The control side's end.
pub struct MidiInControl {
    changes: Producer<ToAudio>,
    back: Consumer<FromAudio>,
    used: [bool; TAPS],
    outs_used: [bool; OUTS],
}

/// A new pair: the audio thread's, the control side's.
pub fn midi_in() -> (MidiIn, MidiInControl) {
    let (changes, from_control) = RingBuffer::new(CROSSING);
    let (back, from_audio) = RingBuffer::new(CROSSING);
    (
        MidiIn {
            reader: None,
            taps: std::array::from_fn(|_| None),
            writer: None,
            outs: std::array::from_fn(|_| None),
            block_us: 0,
            changes: from_control,
            back,
        },
        MidiInControl {
            changes,
            back: from_audio,
            used: [false; TAPS],
            outs_used: [false; OUTS],
        },
    )
}

impl MidiIn {
    /// Take what the control side changed, then hand every message that
    /// came in for this block (of `frames` at `rate`) to the taps that take
    /// it. Never allocates, locks or waits.
    pub fn block(&mut self, frames: u32, rate: u32) {
        self.block_with(frames, rate, |_, _| {});
    }

    /// [`block`](Self::block), and every channel message that came in also
    /// to `also` (its input slot, the message at its frame of the block):
    /// the recorder's tap, which records each armed track's input whatever
    /// its monitoring. Never allocates, locks or waits (if `also` doesn't).
    pub fn block_with(&mut self, frames: u32, rate: u32, mut also: impl FnMut(usize, MidiEvent)) {
        while let Ok(change) = self.changes.pop() {
            match change {
                ToAudio::Reader(reader, clock) => {
                    if let Some((old, clock)) = self.reader.replace((reader, clock)) {
                        let _ = self.back.push(FromAudio::Reader(old, clock));
                    }
                }
                ToAudio::Tap(at, route, to) => {
                    if let Some(old) = self.taps.get_mut(at).and_then(|tap| tap.replace(Tap { route, to })) {
                        let _ = self.back.push(FromAudio::Tap(old.to));
                    }
                }
                ToAudio::Route(at, route) => {
                    if let Some(Some(tap)) = self.taps.get_mut(at) {
                        // The keys down there won't be heard coming up.
                        if tap.route != route {
                            let _ = tap.to.push(LET_GO);
                        }
                        tap.route = route;
                    }
                }
                ToAudio::Untap(at) => {
                    if let Some(old) = self.taps.get_mut(at).and_then(Option::take) {
                        let _ = self.back.push(FromAudio::Tap(old.to));
                    }
                }
                ToAudio::Writer(writer) => {
                    if let Some(old) = self.writer.replace(writer) {
                        let _ = self.back.push(FromAudio::Writer(old));
                    }
                }
                ToAudio::Out(at, from) => {
                    let out = Out {
                        from,
                        held: Held::default(),
                        slot: 0,
                    };
                    if let Some(old) = self.outs.get_mut(at).and_then(|at| at.replace(out)) {
                        self.gone(old, frames, rate);
                    }
                }
                ToAudio::Unout(at) => {
                    if let Some(old) = self.outs.get_mut(at).and_then(Option::take) {
                        self.gone(old, frames, rate);
                    }
                }
            }
        }
        let Some((reader, clock)) = &mut self.reader else { return };
        self.block_us = clock.now_us();
        let taps = &mut self.taps;
        reader.read_block(self.block_us, frames, rate, |slot, event| {
            if (0x80..0xf0).contains(&event.bytes[0]) {
                also(slot, event);
            }
            for tap in taps.iter_mut().flatten() {
                if tap.route.takes(slot, &event) {
                    let _ = tap.to.push(event);
                }
            }
        });
    }
}

impl MidiIn {
    /// After the graph: every message the sending nodes made this block,
    /// to its output, to leave by the stamping rule ([`crate::stamp`]).
    /// Never allocates, locks or waits.
    pub fn after(&mut self, frames: u32, rate: u32) {
        let (Some(writer), block_us) = (&mut self.writer, self.block_us) else {
            for out in self.outs.iter_mut().flatten() {
                while out.from.pop().is_ok() {}
            }
            return;
        };
        // The nodes' together in the order they leave: they're sent in turn,
        // and one behind a later one would wait for it.
        let first = |outs: &mut [Option<Out>; OUTS]| {
            let next = |(at, out): (usize, &mut Option<Out>)| Some((out.as_mut()?.from.peek().ok()?.event.offset, at));
            outs.iter_mut().enumerate().filter_map(next).min().map(|(_, at)| at)
        };
        while let Some(out) = first(&mut self.outs).and_then(|at| self.outs[at].as_mut()) {
            if let Ok(ToPort { slot, event }) = out.from.pop() {
                if writer.send(usize::from(slot), block_us, frames, rate, event) {
                    out.held.heard(&event);
                    out.slot = slot;
                }
            }
        }
    }

    /// A node that sent is gone: what it left sounding ends, straight after
    /// the last block it sent.
    fn gone(&mut self, mut out: Out, frames: u32, rate: u32) {
        if let Some(writer) = &mut self.writer {
            let (slot, block_us) = (usize::from(out.slot), self.block_us);
            out.held
                .let_go(frames.saturating_sub(1), |event| writer.send(slot, block_us, frames, rate, event));
        }
        let _ = self.back.push(FromAudio::Out(out.from));
    }
}

impl MidiInControl {
    /// Hand the audio thread the ports' writer.
    pub fn give_writer(&mut self, writer: OutputWriter) -> bool {
        self.tidy();
        self.changes.push(ToAudio::Writer(writer)).is_ok()
    }

    /// A ring for a node that sends to the ports: its id, and the end the
    /// node pushes [`ToPort`]s into. `None` when every one is in use.
    pub fn out(&mut self) -> Option<(OutId, Producer<ToPort>)> {
        self.tidy();
        let at = self.outs_used.iter().position(|used| !used)?;
        let (to, from) = RingBuffer::new(OUT_LEN);
        self.changes.push(ToAudio::Out(at, from)).ok()?;
        self.outs_used[at] = true;
        Some((OutId(at), to))
    }

    /// Stop sending what a node's ring holds; its number is free again.
    pub fn unout(&mut self, out: OutId) -> bool {
        self.tidy();
        let sent = self.changes.push(ToAudio::Unout(out.0)).is_ok();
        if sent {
            self.outs_used[out.0] = false;
        }
        sent
    }

    fn tidy(&mut self) {
        while self.back.pop().is_ok() {}
    }

    /// Hand the audio thread the ports' reader and their clock.
    pub fn give_reader(&mut self, reader: InputReader, clock: Clock) -> bool {
        self.tidy();
        self.changes.push(ToAudio::Reader(reader, clock)).is_ok()
    }

    /// A new tap taking `route`, heard as `heard` says: its id, and its
    /// node for the graph. `None` when every tap is in use.
    pub fn tap(&mut self, route: Route, heard: Heard) -> Option<(TapId, LiveInput, Arc<AtomicU8>)> {
        self.tidy();
        let at = self.used.iter().position(|used| !used)?;
        let (to, from) = RingBuffer::new(TAP_LEN);
        self.changes.push(ToAudio::Tap(at, route, to)).ok()?;
        self.used[at] = true;
        let hearing = Arc::new(AtomicU8::new(heard as u8));
        Some((TapId(at), LiveInput::new(from, hearing.clone()), hearing))
    }

    /// Take `route` from now on.
    pub fn route(&mut self, tap: TapId, route: Route) -> bool {
        self.changes.push(ToAudio::Route(tap.0, route)).is_ok()
    }

    /// Stop handing a tap anything; its number is free again.
    pub fn untap(&mut self, tap: TapId) -> bool {
        self.tidy();
        let sent = self.changes.push(ToAudio::Untap(tap.0)).is_ok();
        if sent {
            self.used[tap.0] = false;
        }
        sent
    }
}

/// Set how a tap's input is heard.
pub fn set_heard(hearing: &AtomicU8, heard: Heard) {
    hearing.store(heard as u8, Ordering::Release);
}

/// Between a tap and its node: let go of all that was let through. A
/// system message, which no route takes, so none that came in reads so.
const LET_GO: MidiEvent = MidiEvent {
    offset: 0,
    bytes: [0xff, 0, 0],
    turn: None,
};

/// A track's MIDI input in the graph: what its tap was handed this block,
/// on `out`, while heard.
pub struct LiveInput {
    from: Consumer<MidiEvent>,
    hearing: Arc<AtomicU8>,
    /// Notes, pedals and wheels let through, still held…
    held: Held,
    /// …the same, for what ends it once this has left the graph.
    shared: Arc<Shared>,
    told: Held,
    /// Its hold is over and didn't fit the block it ended in.
    ending: bool,
    /// One the block before had no room for, and how many behind it in
    /// `from` are that block's too: a key coming up is late, never lost.
    waiting: Option<MidiEvent>,
    late: usize,
}

impl LiveInput {
    fn new(from: Consumer<MidiEvent>, hearing: Arc<AtomicU8>) -> LiveInput {
        LiveInput {
            from,
            hearing,
            held: Held::default(),
            shared: Arc::default(),
            told: Held::default(),
            ending: false,
            waiting: None,
            late: 0,
        }
    }

    /// What it holds, to be let go once it has left the graph.
    pub fn held(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    fn tell(&mut self) {
        if self.held != self.told {
            self.told = self.held;
            self.shared.store(&self.held);
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Midi>("out")];

impl Processor for LiveInput {
    fn name(&self) -> &'static str {
        "midi input"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let playing = inputs
            .get::<Timeline>(0)
            .and_then(|timeline| timeline.iter().next())
            .is_some_and(|event| event.playing);
        let heard = Heard::of(self.hearing.load(Ordering::Acquire)).now(playing);
        let Some(out) = outputs.get_mut::<Midi>(0) else {
            while self.from.pop().is_ok() {}
            return;
        };
        if !heard {
            while self.from.pop().is_ok() {}
            (self.waiting, self.late) = (None, 0);
            // What it let through ends as hearing stops.
            self.ending = !self.held.end(0, out);
            self.tell();
            return;
        }
        if self.ending {
            self.ending = !self.held.end(0, out);
        }
        loop {
            let event = if let Some(event) = self.waiting.take() {
                event
            } else if let Ok(event) = self.from.pop() {
                let late = self.late > 0;
                self.late = self.late.saturating_sub(1);
                if late { event.at(0) } else { event }
            } else {
                break;
            };
            let gone = if event == LET_GO {
                self.held.end(0, out)
            } else {
                let gone = out.push(event);
                if gone {
                    self.held.heard(&event);
                }
                gone
            };
            if !gone {
                self.waiting = Some(event.at(0));
                self.late = self.from.slots();
                break;
            }
        }
        self.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_takes_its_slot_and_channel_and_never_system_messages() {
        let on_2 = MidiEvent::note_on(0, 1, 60, 100);
        assert!(Route { slot: None, channel: None }.takes(3, &on_2));
        assert!(
            Route {
                slot: Some(3),
                channel: Some(2)
            }
            .takes(3, &on_2)
        );
        assert!(
            !Route {
                slot: Some(4),
                channel: None
            }
            .takes(3, &on_2),
            "another input"
        );
        assert!(
            !Route {
                slot: None,
                channel: Some(1)
            }
            .takes(3, &on_2),
            "another channel"
        );
        let clock = MidiEvent {
            offset: 0,
            bytes: [0xf8, 0, 0],
            turn: None,
        };
        assert!(!Route { slot: None, channel: None }.takes(3, &clock), "the transport link's");
    }

    /// What a tap's node put out for `events`, one block of them at a time.
    fn heard(node: &mut LiveInput, rig: &mut processor::Rig) -> Vec<[u8; 3]> {
        rig.run(node, &Block::new(0, 64, time::SampleRate::constant(48_000)));
        let out = rig.output::<Midi>(0).expect("an output");
        out.iter().map(|event| event.bytes).collect()
    }

    #[test]
    fn keys_and_pedal_are_let_go_of_when_hearing_stops_or_the_route_is_another() {
        let format = processor::Format {
            max_frames: 64,
            channels: 2,
            events: 64,
        };
        let on_1 = Route {
            slot: Some(0),
            channel: Some(1),
        };
        let (key, pedal) = (MidiEvent::note_on(0, 0, 60, 100).bytes, [0xb0, 64, 127]);
        let (up, pedal_up) = (MidiEvent::note_off(0, 0, 60).bytes, [0xb0, 64, 0]);
        for route_changes in [true, false] {
            let (mut audio, mut control) = midi_in();
            let clock = Clock::manual(1_000);
            let (reader, mut handing) = crate::queues::reader();
            let (mut to, queue) = RingBuffer::new(8);
            assert!(handing.to_audio.push(crate::queues::Handoff { slot: 0, queue }).is_ok());
            assert!(control.give_reader(reader, clock.clone()));
            let (tap, mut node, hearing) = control.tap(on_1, Heard::Always).unwrap();
            let mut rig = processor::Rig::new(&node, &format);
            for bytes in [pedal, key] {
                to.push(crate::Stamped { at_us: 900, bytes }).unwrap();
            }
            audio.block(64, 48_000);
            assert_eq!(heard(&mut node, &mut rig), [pedal, key]);
            if route_changes {
                assert!(control.route(
                    tap,
                    Route {
                        slot: Some(0),
                        channel: Some(2)
                    }
                ));
            } else {
                set_heard(&hearing, Heard::Never);
            }
            audio.block(64, 48_000);
            assert_eq!(heard(&mut node, &mut rig), [up, pedal_up], "route changed: {route_changes}");
            audio.block(64, 48_000);
            assert!(heard(&mut node, &mut rig).is_empty(), "once");
        }
    }

    /// More in a block than fits: the rest is the next block's, in order, so
    /// a key coming up is late, not lost.
    #[test]
    fn what_a_block_has_no_room_for_is_the_next_ones() {
        let format = processor::Format {
            max_frames: 64,
            channels: 2,
            events: 4,
        };
        let (mut to, from) = RingBuffer::new(16);
        let mut node = LiveInput::new(from, Arc::new(AtomicU8::new(Heard::Always as u8)));
        let mut rig = processor::Rig::new(&node, &format);
        let block = Block::new(0, 64, time::SampleRate::constant(48_000));
        let mut heard = |node: &mut LiveInput| -> Vec<MidiEvent> {
            rig.run(node, &block);
            rig.output::<Midi>(0).expect("an output").iter().copied().collect()
        };
        for pitch in 60..63 {
            to.push(MidiEvent::note_on(5, 0, pitch, 100)).unwrap();
        }
        for pitch in 60..63 {
            to.push(MidiEvent::note_off(50, 0, pitch)).unwrap();
        }
        assert_eq!(heard(&mut node).len(), 4);
        to.push(MidiEvent::note_on(9, 0, 72, 100)).unwrap();
        let next = [
            MidiEvent::note_off(0, 0, 61),
            MidiEvent::note_off(0, 0, 62),
            MidiEvent::note_on(9, 0, 72, 100),
        ];
        assert_eq!(heard(&mut node), next);
        assert!(heard(&mut node).is_empty());
    }

    /// Its cable pulled with a key and the pedal down and the pitch wheel up.
    #[test]
    fn an_input_that_is_gone_lets_go_of_its_keys_and_wheel() {
        let (mut reader, mut handing) = crate::queues::reader();
        let (mut to, queue) = RingBuffer::new(8);
        assert!(handing.to_audio.push(crate::queues::Handoff { slot: 3, queue }).is_ok());
        for bytes in [[0xb1, 64, 100], [0x91, 60, 90], [0x91, 64, 90], [0x81, 64, 0], [0xe1, 0, 96]] {
            to.push(crate::Stamped { at_us: 10, bytes }).unwrap();
        }
        let mut block = |now| {
            let mut out = Vec::new();
            reader.read_block(now, 64, 48_000, |slot, event| out.push((slot, event.bytes)));
            out
        };
        assert_eq!(block(1_000).len(), 5);
        assert!(block(2_000).is_empty(), "still there");
        drop(to);
        assert_eq!(block(3_000), [(3, [0x81, 60, 0]), (3, [0xb1, 64, 0]), (3, [0xe1, 0, 64])]);
        assert!(block(4_000).is_empty(), "once");
    }

    /// A synth outside holds what it was last told: its song left with a
    /// key and the pedal down, both come up.
    #[test]
    fn a_node_that_sent_lets_go_of_its_notes_as_it_goes() {
        let (mut audio, mut control) = midi_in();
        let (writer, mut sent) = crate::queues::writer(Arc::default(), Arc::default());
        assert!(control.give_writer(writer));
        let (out, mut to) = control.out().unwrap();
        audio.block(64, 48_000);
        for bytes in [[0xb2, 64, 127], [0x92, 60, 100], [0x92, 64, 100], [0x82, 64, 0]] {
            let event = MidiEvent {
                offset: 63,
                bytes,
                turn: None,
            };
            to.push(ToPort { slot: 5, event }).unwrap();
        }
        audio.after(64, 48_000);
        let mut heard = || {
            let left = std::iter::from_fn(|| sent.pop().ok());
            left.map(|out| (out.slot, out.due_us, out.bytes)).collect::<Vec<_>>()
        };
        let last = heard().last().unwrap().1;
        assert!(control.unout(out));
        audio.block(64, 48_000);
        assert_eq!(heard(), [(5, last, [0x82, 60, 0]), (5, last, [0xb2, 64, 0])]);
        audio.block(64, 48_000);
        assert!(heard().is_empty(), "once");
    }

    /// Standing by for another computer: that one's notes and clock are the
    /// gear's. Let go, what's sent from then on leaves, and nothing from
    /// before it.
    #[test]
    fn nothing_leaves_while_it_is_held() {
        let (mut audio, mut control) = midi_in();
        let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (writer, mut sent) = crate::queues::writer(Arc::default(), hold.clone());
        assert!(control.give_writer(writer));
        let (_, mut to) = control.out().unwrap();
        for key in [60, 62] {
            audio.block(64, 48_000);
            let event = MidiEvent::note_on(0, 0, key, 100);
            to.push(ToPort { slot: 0, event }).unwrap();
            audio.after(64, 48_000);
            hold.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        let keys: Vec<_> = std::iter::from_fn(|| sent.pop().ok()).map(|out| out.bytes[1]).collect();
        assert_eq!(keys, [62]);
    }

    /// A clock beside a track's notes: neither holds the other up.
    #[test]
    fn what_two_nodes_send_leaves_in_the_order_it_sounds() {
        let (mut audio, mut control) = midi_in();
        let (writer, mut sent) = crate::queues::writer(Arc::default(), Arc::default());
        assert!(control.give_writer(writer));
        let (_, mut notes) = control.out().unwrap();
        let (_, mut clock) = control.out().unwrap();
        audio.block(64, 48_000);
        let at = |slot, offset| ToPort {
            slot,
            event: MidiEvent::note_on(offset, 0, 60, 100),
        };
        notes.push(at(0, 40)).unwrap();
        clock.push(at(1, 10)).unwrap();
        clock.push(at(1, 50)).unwrap();
        audio.after(64, 48_000);
        let slots: Vec<_> = std::iter::from_fn(|| sent.pop().ok()).map(|out| out.slot).collect();
        assert_eq!(slots, [1, 0, 1]);
    }

    #[test]
    fn heard_follows_monitoring() {
        assert_eq!(
            [
                Heard::Always.now(true),
                Heard::Never.now(false),
                Heard::WhileStopped.now(false),
                Heard::WhileStopped.now(true)
            ],
            [true, false, true, false]
        );
    }

    #[test]
    fn taps_are_reused_once_dropped_and_run_out_at_their_number() {
        let (_, mut control) = midi_in();
        let route = Route { slot: None, channel: None };
        let (first, _, _) = control.tap(route, Heard::Always).unwrap();
        assert!(control.untap(first));
        let (again, _, _) = control.tap(route, Heard::Always).unwrap();
        assert_eq!(again, first, "a dropped tap's number is used again");
    }
}
