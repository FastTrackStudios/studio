//! The queues between the MIDI threads and the audio thread. Each is a
//! preallocated single-producer, single-consumer ring (`rtrb`): pushing
//! and popping never allocate, lock or wait. What can't fit is dropped
//! and counted, never waited for.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use midi::MidiEvent;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::{Clock, settings, stamp};

/// The inputs the audio thread reads; ports past this many aren't opened.
pub const INPUT_SLOTS: usize = 16;
/// The outputs the audio thread sends to.
pub const OUTPUT_SLOTS: usize = 16;
/// Messages a port holds between two blocks.
pub const QUEUE_LEN: usize = 1024;
/// Connections handed over (and handed back) between two blocks.
const HANDOFFS: usize = 64;

/// A message stamped as it arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamped {
    pub at_us: u64,
    pub bytes: [u8; 3],
}

/// What a MIDI callback holds: its input's queue, its settings, the clock.
pub struct Arrivals {
    pub(crate) queue: Producer<Stamped>,
    pub(crate) settings: Arc<AtomicU64>,
    pub(crate) clock: Clock,
    pub(crate) dropped: Arc<AtomicU64>,
    pub(crate) arrived: Arc<AtomicU64>,
}

impl Arrivals {
    /// A message came in: run through the input's settings
    /// (`InputSettings::pass`), stamped, queued. Sysex and anything longer
    /// than three bytes isn't carried. Never allocates, locks or waits.
    pub fn arrive(&mut self, bytes: &[u8]) {
        let Some(&status) = bytes.first() else { return };
        let len = stamp::message_len(status);
        if len == 0 || bytes.len() < len {
            return;
        }
        let mut message = [0; 3];
        message[..len].copy_from_slice(&bytes[..len]);
        let event = MidiEvent { offset: 0, bytes: message };
        let Some(passed) = settings::unpack(self.settings.load(Ordering::Acquire)).pass(event) else {
            return;
        };
        let stamped = Stamped {
            at_us: self.clock.now_us(),
            bytes: passed.bytes,
        };
        if self.queue.push(stamped).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        } else {
            self.arrived.fetch_add(1, Ordering::Release);
        }
    }
}

/// A new queue for an input, and the end the audio thread reads.
pub(crate) fn input_queue(
    settings: Arc<AtomicU64>,
    clock: Clock,
    dropped: Arc<AtomicU64>,
    arrived: Arc<AtomicU64>,
) -> (Arrivals, Consumer<Stamped>) {
    let (queue, read) = RingBuffer::new(QUEUE_LEN);
    (
        Arrivals {
            queue,
            settings,
            clock,
            dropped,
            arrived,
        },
        read,
    )
}

/// An input's queue handed to the audio thread: which slot it reads.
pub(crate) struct Handoff {
    pub slot: usize,
    pub queue: Consumer<Stamped>,
}

/// The control side's ends of the hand-over: new queues in, old ones back
/// (dropped there, never on the audio thread).
pub(crate) struct Handing {
    pub to_audio: Producer<Handoff>,
    pub back: Consumer<Consumer<Stamped>>,
}

/// What the audio thread reads MIDI coming in through, block by block.
pub struct InputReader {
    queues: [Option<Consumer<Stamped>>; INPUT_SLOTS],
    handed: Consumer<Handoff>,
    back: Producer<Consumer<Stamped>>,
    window_us: Option<u64>,
}

pub(crate) fn reader() -> (InputReader, Handing) {
    let (to_audio, handed) = RingBuffer::new(HANDOFFS);
    let (back, from_audio) = RingBuffer::new(HANDOFFS);
    (
        InputReader {
            queues: std::array::from_fn(|_| None),
            handed,
            back,
            window_us: None,
        },
        Handing {
            to_audio,
            back: from_audio,
        },
    )
}

/// A note that waited this long for a block (the sound card was gone)
/// isn't started: keys hit at a silent instrument don't all sound when
/// it's back, µs. What ends one, a pedal and a wheel are still said.
const TOO_LATE_US: u64 = 1_000_000;

/// Handed on when what a slot held is over: its port went, or another took
/// its place. A device's system reset, which says the same.
pub(crate) const RESET: MidiEvent = MidiEvent {
    offset: 0,
    bytes: [0xff, 0, 0],
};

impl InputReader {
    /// Every message that arrived before `now_us` (when this block of
    /// `frames` at `rate` starts), each with the input slot it came in on,
    /// at the frame the stamping rule ([`crate::stamp`]) gives. Call it at
    /// every block's start. A slot whose notes nothing will end says
    /// [`RESET`]. Never allocates, locks or waits.
    pub fn read_block(&mut self, now_us: u64, frames: u32, rate: u32, mut each: impl FnMut(usize, MidiEvent)) {
        while let Ok(Handoff { slot, queue }) = self.handed.pop() {
            if let Some(old) = self.queues.get_mut(slot).and_then(|held| held.replace(queue)) {
                // Back to the control side to be dropped; if that queue is
                // full (it's drained before every hand-over), kept rather
                // than freed here.
                let _ = self.back.push(old);
                each(slot, RESET);
            }
        }
        let window = self
            .window_us
            .unwrap_or_else(|| now_us.saturating_sub(stamp::frames_us(frames, rate)));
        for (slot, held) in self.queues.iter_mut().enumerate() {
            let Some(queue) = held else { continue };
            // Its port closed: seen before it's emptied, so nothing after.
            let closed = queue.is_abandoned();
            while let Ok(message) = queue.peek() {
                if message.at_us > now_us && !closed {
                    break;
                }
                let message = *message;
                let _ = queue.pop();
                let starts = message.bytes[0] & 0xf0 == 0x90 && message.bytes[2] > 0;
                if starts && message.at_us.saturating_add(TOO_LATE_US) < now_us {
                    continue;
                }
                each(
                    slot,
                    MidiEvent {
                        offset: stamp::offset_in_block(message.at_us, window, frames, rate),
                        bytes: message.bytes,
                    },
                );
            }
            if closed && let Some(queue) = held.take() {
                let _ = self.back.push(queue);
                // After what it said in this block.
                each(
                    slot,
                    MidiEvent {
                        offset: frames.saturating_sub(1),
                        ..RESET
                    },
                );
            }
        }
        self.window_us = Some(now_us);
    }
}

/// A message on its way out: to an output slot, when it's due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Outgoing {
    pub slot: u16,
    pub due_us: u64,
    pub bytes: [u8; 3],
}

/// What the audio thread sends MIDI out through.
pub struct OutputWriter {
    queue: Producer<Outgoing>,
    dropped: Arc<AtomicU64>,
}

pub(crate) fn writer(dropped: Arc<AtomicU64>) -> (OutputWriter, Consumer<Outgoing>) {
    let (queue, read) = RingBuffer::new(QUEUE_LEN);
    (OutputWriter { queue, dropped }, read)
}

impl OutputWriter {
    /// Send `event` (at its frame of the block that started at `block_us`)
    /// to output `slot`, to leave when the stamping rule says. Whether it
    /// was queued: a full queue drops it, counted. Never allocates, locks
    /// or waits.
    pub fn send(&mut self, slot: usize, block_us: u64, frames: u32, rate: u32, event: MidiEvent) -> bool {
        let Ok(slot) = u16::try_from(slot) else { return false };
        let outgoing = Outgoing {
            slot,
            due_us: stamp::due_us(block_us, event.offset, frames, rate),
            bytes: event.bytes,
        };
        let queued = self.queue.push(outgoing).is_ok();
        if !queued {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        queued
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use midi_device::InputSettings;

    fn arrivals(settings: InputSettings, clock: &Clock) -> (Arrivals, Consumer<Stamped>) {
        input_queue(
            Arc::new(AtomicU64::new(settings::pack(settings))),
            clock.clone(),
            Arc::default(),
            Arc::default(),
        )
    }

    const ON: InputSettings = InputSettings {
        enabled: true,
        channels: midi_device::Channels::ALL,
        map_to: None,
        clock: false,
        transport: false,
    };

    #[test]
    fn a_message_is_filtered_mapped_and_stamped_as_it_arrives() {
        let clock = Clock::manual(7_000);
        let (mut arrivals, mut read) = arrivals(InputSettings { map_to: Some(10), ..ON }, &clock);
        arrivals.arrive(&[0x90, 60, 100]);
        arrivals.arrive(&[0xf8]);
        arrivals.arrive(&[0xf0, 1, 2, 0xf7]);
        assert_eq!(
            read.pop(),
            Ok(Stamped {
                at_us: 7_000,
                bytes: [0x99, 60, 100]
            }),
            "moved to channel 10"
        );
        assert!(read.pop().is_err(), "clock not followed, sysex not carried");
    }

    #[test]
    fn the_reader_places_each_block_s_messages_and_leaves_later_ones() {
        let clock = Clock::manual(0);
        let (mut arrivals, read) = arrivals(ON, &clock);
        let (mut reader, mut handing) = reader();
        handing.to_audio.push(Handoff { slot: 3, queue: read }).unwrap();
        reader.read_block(10_000, 480, 48_000, |_, _| {});
        for at in [12_500, 18_000, 21_000] {
            clock.set(at);
            arrivals.arrive(&[0x90, 60, 100]);
        }
        let mut offsets = Vec::new();
        reader.read_block(20_000, 480, 48_000, |slot, event| offsets.push((slot, event.offset)));
        assert_eq!(offsets, [(3, 120), (3, 384)], "2.5 ms and 8 ms into the window");
        offsets.clear();
        reader.read_block(30_000, 480, 48_000, |slot, event| offsets.push((slot, event.offset)));
        assert_eq!(
            offsets,
            [(3, 48)],
            "the one that arrived after the block started is the next block's"
        );
    }

    #[test]
    fn a_queue_handed_over_replaces_the_slot_s_and_the_old_one_comes_back() {
        let clock = Clock::manual(0);
        let (reader_end, mut handing) = reader();
        let mut reader = reader_end;
        let (_, first) = arrivals(ON, &clock);
        let (_, second) = arrivals(ON, &clock);
        handing.to_audio.push(Handoff { slot: 0, queue: first }).unwrap();
        reader.read_block(1_000, 64, 48_000, |_, _| {});
        handing.to_audio.push(Handoff { slot: 0, queue: second }).unwrap();
        reader.read_block(2_000, 64, 48_000, |_, _| {});
        assert!(handing.back.pop().is_ok(), "the first queue is back for the control side to drop");
    }

    #[test]
    fn the_writer_stamps_what_leaves_and_counts_what_doesn_t_fit() {
        let dropped = Arc::new(AtomicU64::new(0));
        let (mut writer, mut read) = writer(dropped.clone());
        assert!(writer.send(2, 50_000, 480, 48_000, MidiEvent::note_on(240, 0, 60, 100)));
        assert_eq!(
            read.pop(),
            Ok(Outgoing {
                slot: 2,
                due_us: 65_000,
                bytes: [0x90, 60, 100]
            })
        );
        for _ in 0..QUEUE_LEN {
            writer.send(0, 0, 480, 48_000, MidiEvent::note_on(0, 0, 60, 100));
        }
        assert!(!writer.send(0, 0, 480, 48_000, MidiEvent::note_on(0, 0, 60, 100)));
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }
}
