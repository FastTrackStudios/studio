//! A block handed to an effect in parts, so a value it only reads at the
//! start of a block ([`processor::Automation::BlockStart`]) is heard from
//! the frame it's for: each part begins where one changes.

use audio::Audio;
use processor::{Direction, Format, Inputs, Outputs, Port, PortBuffer, Processor};
use time::Block;

/// The longest part, in frames, and what the parts' buffers hold.
const LONGEST: u32 = 1024;
/// The most events a part's buffer holds.
const EVENTS: u32 = 1024;

/// The most values kept for one block.
const DUE: usize = 2048;

/// A value on its way to the effect.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Due {
    /// The clock's position it's for…
    pub at: u64,
    pub index: u32,
    pub value: f64,
    /// …which a part must begin on.
    pub starts: bool,
}

/// The buffers one part of a block is played in.
pub(crate) struct Parts {
    /// What the envelopes give in the block to come.
    due: Vec<Due>,
    inputs: Vec<PortBuffer>,
    outputs: Vec<PortBuffer>,
}

impl Parts {
    /// For an effect of `ports`; none where one of them carries what can't
    /// be handed over in parts. Allocates.
    pub fn new(ports: &[Port], channels: u16) -> Option<Parts> {
        let format = Format {
            max_frames: LONGEST,
            channels,
            events: EVENTS,
        };
        let facing = |direction| {
            let ports = ports.iter().filter(move |port| port.direction == direction);
            ports.map(|port| PortBuffer::new(port.kind, &format)).collect()
        };
        ports.iter().all(|port| port.kind.has_parts()).then(|| Parts {
            due: Vec::with_capacity(DUE),
            inputs: facing(Direction::Input),
            outputs: facing(Direction::Output),
        })
    }

    /// Whether they hold what the graph's own buffers do.
    fn fit(&self, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) -> bool {
        let channels = |port: &PortBuffer| port.get::<Audio>().map(audio::AudioBuffer::channels);
        self.inputs
            .iter()
            .enumerate()
            .all(|(n, part)| inputs.buffer(n).is_none_or(|whole| channels(whole) <= channels(part)))
            && self
                .outputs
                .iter()
                .enumerate()
                .all(|(n, part)| outputs.buffer_mut(n).is_none_or(|whole| channels(whole) <= channels(part)))
    }

    /// `value` is heard in the block to come: false when there's no room.
    pub fn is_due(&mut self, value: Due) -> bool {
        let room = self.due.len() < self.due.capacity();
        if room {
            self.due.push(value);
        }
        room
    }

    /// The values due put in time order, the lanes' own on one frame.
    pub fn in_order(&mut self) {
        self.due.sort_unstable_by_key(|value| (value.at, value.index));
    }

    /// `effect` told all that's due. Real-time safe.
    pub fn tell(&mut self, effect: &mut dyn Processor) {
        for value in self.due.drain(..) {
            effect.automate(value.at, value.index, value.value);
        }
    }

    /// `effect` run on `block` with what's due in it: in parts when it would
    /// hear one of the values too soon. Real-time safe.
    pub fn process(&mut self, effect: &mut dyn Processor, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let inside = self.due.iter().any(|value| value.starts && value.at > block.start);
        if inside && self.fit(inputs, outputs) {
            self.run(effect, block, inputs, outputs);
            self.due.clear();
        } else {
            self.tell(effect);
            effect.process(block, inputs, outputs);
        }
    }

    /// `effect` run on `block` in parts, told what's due before the part
    /// it's in.
    fn run(&mut self, effect: &mut dyn Processor, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut due = self.due.iter().peekable();
        let mut at = 0;
        while at < block.frames {
            let start = block.start + u64::from(at);
            while let Some(value) = due.next_if(|value| value.at <= start) {
                effect.automate(value.at, value.index, value.value);
            }
            let longest = block.end().min(start + u64::from(LONGEST));
            // The rest of this part's values, up to one a part begins on.
            let mut end = longest;
            while let Some(value) = due.peek().filter(|value| value.at < longest) {
                if value.starts {
                    end = value.at;
                    break;
                }
                effect.automate(value.at, value.index, value.value);
                due.next();
            }
            let frames = (end - start) as u32;
            for (n, part) in self.inputs.iter_mut().enumerate() {
                match inputs.buffer(n) {
                    Some(whole) => part.take_part(whole, at, frames),
                    None => part.clear(frames),
                }
            }
            self.outputs.iter_mut().for_each(|part| part.clear(frames));
            effect.process(
                &Block::new(start, frames, block.rate),
                &Inputs::new(&self.inputs),
                &mut Outputs::new(&mut self.outputs),
            );
            for (n, part) in self.outputs.iter().enumerate() {
                if let Some(whole) = outputs.buffer_mut(n) {
                    whole.put_part(part, at, frames);
                }
            }
            at += frames;
        }
    }
}
