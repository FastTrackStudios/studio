//! Leading over MIDI from the graph: a node that reads the transport's
//! timeline each block and sends MIDI beat clock and MIDI Time Code to
//! output slots (`midi-sync`'s leaders), each message on its frame of the
//! block, through [`crate::live::MidiIn::after`].

use midi::MidiEvent;
use midi_sync::{ClockLeader, MtcLeader, Run};
use processor::{Inputs, Outputs, Port, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;
use transport::Timeline;
use transport_link::FrameRate;

use crate::live::ToPort;

/// Where the clock goes, and how timecode is spelled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leading {
    /// The output slot MIDI beat clock goes to, if any.
    pub clock: Option<u16>,
    /// Another number once the clock's port was plugged in again: what's
    /// there now has heard nothing.
    pub plugging: u32,
    /// The output slot MIDI Time Code goes to, if any.
    pub mtc: Option<u16>,
    pub frame_rate: FrameRate,
    /// The song's time minus the outside clock's, seconds.
    pub offset: f64,
    /// Another number for another song: `offset` is its, from where it lands
    /// on. What plays till then keeps the one it had.
    pub song: u32,
}

impl Leading {
    pub const NOWHERE: Leading = Leading {
        clock: None,
        plugging: 0,
        mtc: None,
        frame_rate: FrameRate::Smpte30,
        offset: 0.0,
        song: 0,
    };
}

impl Default for Leading {
    fn default() -> Leading {
        Leading::NOWHERE
    }
}

/// The node.
pub struct ClockOut {
    to: Producer<ToPort>,
    changes: Consumer<Leading>,
    leading: Leading,
    /// The offset of the song before, till the one coming lands.
    before: Option<f64>,
    /// Where the last stretch that played ended, seconds.
    until: Option<f64>,
    clock: ClockLeader,
    mtc: MtcLeader,
    /// A stretch's quarter frames, to leave between the clock's ticks: as
    /// many as it was made to hold.
    quarters: Vec<(u32, [u8; 3])>,
}

/// Quarter frames in a stretch: over half a second of them.
const QUARTERS: usize = 64;

/// A node sending into `to`, and where to tell it where to lead.
pub fn clock_out(to: Producer<ToPort>, leading: Leading) -> (ClockOut, Producer<Leading>) {
    let (tell, changes) = RingBuffer::new(8);
    (
        ClockOut {
            to,
            changes,
            leading,
            before: None,
            until: None,
            clock: ClockLeader::new(),
            mtc: MtcLeader::new(),
            quarters: Vec::with_capacity(QUARTERS),
        },
        tell,
    )
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline")];

impl Processor for ClockOut {
    fn name(&self) -> &'static str {
        "clock out"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe. Positions in beats go through
    /// the song's tempo changes, as the click does.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        let to = &mut self.to;
        let mut send = |slot, offset, bytes| {
            let _ = to.push(ToPort {
                slot,
                event: MidiEvent { offset, bytes, turn: None },
            });
        };
        while let Ok(leading) = self.changes.pop() {
            let was = std::mem::replace(&mut self.leading, leading);
            if was.song != leading.song && self.until.is_some() {
                self.before.get_or_insert(was.offset);
            }
            if (was.clock, was.plugging) != (leading.clock, leading.plugging) {
                // The gear left behind would wait for its next tick.
                if let (Some(slot), true) = (was.clock, self.clock.playing()) {
                    send(slot, 0, [0xfc, 0, 0]);
                }
                self.clock = ClockLeader::new();
            }
        }
        let Some(timeline) = inputs.get::<Timeline>(0) else { return };
        let rate = block.rate.hz();
        let leading = self.leading;
        // Each stretch of the block: a loop goes round inside one.
        let mut stretches = timeline.iter().peekable();
        while let Some(now) = stretches.next() {
            let from = now.offset;
            let until = stretches.peek().map_or(block.frames, |next| next.offset);
            if until <= from {
                continue;
            }
            let seconds = now.exact() / f64::from(rate);
            let run = Run {
                playing: now.playing,
                beats: seconds * now.bpm / 60.0 + now.quarters_past,
                seconds,
                bpm: now.bpm,
                pace: now.rate,
                frames: until - from,
                rate,
            };
            // Another song starts elsewhere than this one had come to.
            let near = 2.0 * run.pace / f64::from(rate);
            if !run.playing || self.until.is_none_or(|until| (until - seconds).abs() > near) {
                self.before = None;
            }
            self.until = run.playing.then(|| seconds + f64::from(run.frames) / f64::from(rate) * run.pace);
            let offset = self.before.unwrap_or(leading.offset);
            let quarters = &mut self.quarters;
            quarters.clear();
            if leading.mtc.is_some() {
                self.mtc.block(&run, leading.frame_rate, offset, |offset, bytes| {
                    if quarters.len() < QUARTERS {
                        quarters.push((offset, bytes));
                    }
                });
            }
            // Together in the order they leave: they're sent in turn.
            let mut quarters = quarters.iter().copied().peekable();
            if let Some(slot) = leading.clock {
                self.clock.block(&run, |offset, bytes| {
                    while let (Some(mtc), Some((at, quarter))) = (leading.mtc, quarters.next_if(|(at, _)| *at < offset)) {
                        send(mtc, from + at, quarter);
                    }
                    send(slot, from + offset, bytes);
                });
            }
            if let Some(mtc) = leading.mtc {
                quarters.for_each(|(at, quarter)| send(mtc, from + at, quarter));
            }
        }
    }
}
