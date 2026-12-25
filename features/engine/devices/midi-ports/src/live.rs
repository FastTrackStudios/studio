//! MIDI coming in, into tracks: what a track's MIDI input feeds into its
//! MIDI path (its first instrument, its MIDI outlet), monitored as its
//! strip says.
//!
//! - [`MidiIn`] runs on the audio thread once a block, before the graph:
//!   it reads every input ([`InputReader::read_block`]) and hands each
//!   message to every [`Tap`] whose [`Route`] takes it.
//! - [`LiveInput`] is a tap's node in the graph: what its tap was handed
//!   this block, on its `out`, while it's [`Heard`]. A note it let through
//!   is ended when hearing stops, so nothing hangs.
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

use midi::{Midi, MidiEvent};
use processor::{Events, Inputs, Outputs, Port, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;
use transport::Timeline;

use crate::{
    Clock, InputReader, OutputWriter,
    queues::{INPUT_SLOTS, RESET},
};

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
    to: Producer<Handed>,
}

/// A message on its way to a tap, and the input slot it came in on (none:
/// every slot's, a [`RESET`] alone).
struct Handed {
    slot: Option<u8>,
    event: MidiEvent,
}

impl Tap {
    /// What it let through ends: nothing after says so.
    fn end(&mut self) {
        let _ = self.to.push(Handed { slot: None, event: RESET });
    }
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
    Tap(usize, Route, Producer<Handed>),
    Route(usize, Route),
    Untap(usize),
}

#[expect(
    clippy::large_enum_variant,
    reason = "handed back from the audio thread whole through a queue; boxing here would allocate there"
)]
enum FromAudio {
    Tap(#[allow(dead_code)] Producer<Handed>),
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
    outs: [Option<Consumer<ToPort>>; OUTS],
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
                        if tap.route != route {
                            tap.end();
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
                    if let Some(old) = self.outs.get_mut(at).and_then(|out| out.replace(from)) {
                        let _ = self.back.push(FromAudio::Out(old));
                    }
                }
                ToAudio::Unout(at) => {
                    if let Some(old) = self.outs.get_mut(at).and_then(Option::take) {
                        let _ = self.back.push(FromAudio::Out(old));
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
                let over = event.bytes[0] == RESET.bytes[0] && tap.route.slot.is_none_or(|only| only == slot);
                if over || tap.route.takes(slot, &event) {
                    let slot = u8::try_from(slot).ok();
                    let _ = tap.to.push(Handed { slot, event });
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
                while out.pop().is_ok() {}
            }
            return;
        };
        for out in self.outs.iter_mut().flatten() {
            while let Ok(ToPort { slot, event }) = out.pop() {
                writer.send(usize::from(slot), block_us, frames, rate, event);
            }
        }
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

/// A track's MIDI input in the graph: what its tap was handed this block,
/// on `out`, while heard.
pub struct LiveInput {
    from: Consumer<Handed>,
    hearing: Arc<AtomicU8>,
    /// What each input slot has let through and not ended.
    held: [Held; INPUT_SLOTS],
    /// The slots whose hold is over and didn't fit the block it ended in.
    ending: u16,
}

/// What's held of one input.
#[derive(Debug, Clone, Copy, Default)]
struct Held {
    /// Notes: a bit per channel and pitch.
    notes: [u128; 16],
    /// Channels whose [`LEANED_ON`] controllers and bend are off their rest.
    leaned: [u16; LEANED_ON.len()],
    bent: u16,
}

/// Controllers a hand or foot holds, which spring back to 0: the
/// modulation wheel, the sustain and sostenuto pedals.
const LEANED_ON: [u8; 3] = [1, 64, 66];

impl Held {
    fn heard(&mut self, event: &MidiEvent) {
        let [status, first, second] = event.bytes;
        let (channel, on) = (usize::from(status & 0x0f), 1u16 << (status & 0x0f));
        let set = |bits: &mut u16, held: bool| if held { *bits |= on } else { *bits &= !on };
        let bit = 1u128 << (first & 0x7f);
        match status & 0xf0 {
            0x90 if second > 0 => self.notes[channel] |= bit,
            0x80 | 0x90 => self.notes[channel] &= !bit,
            0xb0 => {
                if let Some(at) = LEANED_ON.iter().position(|controller| *controller == first) {
                    set(&mut self.leaned[at], second > 0);
                }
            }
            0xe0 => set(&mut self.bent, (first, second) != (0, 0x40)),
            _ => {}
        }
    }

    /// End it from `offset`. Whether it all fitted.
    fn end(&mut self, offset: u32, out: &mut Events<MidiEvent>) -> bool {
        for (channel, notes) in self.notes.iter_mut().enumerate() {
            while *notes != 0 {
                if !out.push(MidiEvent::note_off(offset, channel as u8, notes.trailing_zeros() as u8)) {
                    return false;
                }
                *notes &= *notes - 1;
            }
        }
        for (controller, channels) in LEANED_ON.iter().zip(&mut self.leaned) {
            while *channels != 0 {
                let bytes = [0xb0 | channels.trailing_zeros() as u8, *controller, 0];
                if !out.push(MidiEvent { offset, bytes }) {
                    return false;
                }
                *channels &= *channels - 1;
            }
        }
        while self.bent != 0 {
            let bytes = [0xe0 | self.bent.trailing_zeros() as u8, 0, 0x40];
            if !out.push(MidiEvent { offset, bytes }) {
                return false;
            }
            self.bent &= self.bent - 1;
        }
        true
    }
}

impl LiveInput {
    fn new(from: Consumer<Handed>, hearing: Arc<AtomicU8>) -> LiveInput {
        LiveInput {
            from,
            hearing,
            held: [Held::default(); INPUT_SLOTS],
            ending: 0,
        }
    }

    /// End what the slots of `ending` hold, those that don't fit next block.
    fn end(&mut self, ending: u16, offset: u32, out: &mut Events<MidiEvent>) {
        for (slot, held) in self.held.iter_mut().enumerate() {
            let slot = 1u16 << slot;
            if ending & slot != 0 {
                if held.end(offset, out) {
                    self.ending &= !slot;
                } else {
                    self.ending |= slot;
                }
            }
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
            // What it let through ends as hearing stops.
            self.end(u16::MAX, 0, out);
            return;
        }
        self.end(self.ending, 0, out);
        while let Ok(Handed { slot, event }) = self.from.pop() {
            if event.bytes[0] == RESET.bytes[0] {
                self.end(slot.map_or(u16::MAX, |slot| 1 << slot), event.offset, out);
            } else if out.push(event)
                && let Some(held) = slot.and_then(|slot| self.held.get_mut(usize::from(slot)))
            {
                held.heard(&event);
            }
        }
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
        };
        assert!(!Route { slot: None, channel: None }.takes(3, &clock), "the transport link's");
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
