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
    /// The output slot MIDI Time Code goes to, if any.
    pub mtc: Option<u16>,
    pub frame_rate: FrameRate,
    /// The song's time minus the outside clock's, seconds.
    pub offset: f64,
}

impl Leading {
    pub const NOWHERE: Leading = Leading {
        clock: None,
        mtc: None,
        frame_rate: FrameRate::Smpte30,
        offset: 0.0,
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
    clock: ClockLeader,
    mtc: MtcLeader,
}

/// A node sending into `to`, and where to tell it where to lead.
pub fn clock_out(to: Producer<ToPort>, leading: Leading) -> (ClockOut, Producer<Leading>) {
    let (tell, changes) = RingBuffer::new(8);
    (
        ClockOut {
            to,
            changes,
            leading,
            clock: ClockLeader::new(),
            mtc: MtcLeader::new(),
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

    /// One block. Real-time safe. Positions in beats are the seconds at
    /// the block's tempo (a tempo map's changes aren't integrated here).
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        while let Ok(leading) = self.changes.pop() {
            self.leading = leading;
        }
        let Some(now) = inputs.get::<Timeline>(0).and_then(|timeline| timeline.iter().next().copied()) else {
            return;
        };
        let rate = block.rate.hz();
        let seconds = now.position.0 as f64 / f64::from(rate);
        let run = Run {
            playing: now.playing,
            beats: seconds * now.bpm / 60.0,
            seconds,
            bpm: now.bpm,
            frames: block.frames,
            rate,
        };
        let (to, leading) = (&mut self.to, self.leading);
        if let Some(slot) = leading.clock {
            self.clock.block(&run, |offset, bytes| {
                let _ = to.push(ToPort {
                    slot,
                    event: MidiEvent { offset, bytes },
                });
            });
        }
        if let Some(slot) = leading.mtc {
            self.mtc.block(&run, leading.frame_rate, leading.offset, |offset, bytes| {
                let _ = to.push(ToPort {
                    slot,
                    event: MidiEvent { offset, bytes },
                });
            });
        }
    }
}
