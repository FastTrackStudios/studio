//! An effect on a chain wider than a pair, as REAPER runs one: the chain
//! carries all its track's channels, and the effect reads and writes them
//! by its pin map.
//!
//! - **Lanes.** The graph's buffers are pairs, so a chain of `width`
//!   channels carries channels 1 and 2 on `in` / `out` and each further
//!   pair on a lane of its own, named as the graph names them (its caller
//!   gives the names: `lane2` is channels 3 and 4).
//! - **Pins.** The effect's input pins run port after port: its main
//!   input's (`in`, then `main2`, `main3`, … when it runs wider than a
//!   pair: pins 0 and 1, 2 and 3, …), then its sidechain's (`key`); its
//!   output pins are its main output's (`out`, then `main2`, …). Each pin
//!   reads, or writes, the channels its mask names (bit `c`: channel
//!   `c + 1`; several: their sum), REAPER's default being pin `k` on
//!   channel `k + 1`.
//! - **The key it was given** (`sidechain:5-6`) is where its sidechain's
//!   pins read, unless the pin map has one within it already.
//! - **Bypass and wet**: an effect's slot says its share ([`crate::SHARE`]);
//!   each channel its pins write is that much of it, the rest what the
//!   channel carried. Bypassed, every channel passes through.
//! - **What it doesn't write passes through**, delayed by the effect's
//!   latency as REAPER's delay compensation delays the whole track, so a
//!   later effect hears the other channels in time with it.
//! - Every other port of the effect (its MIDI, its timeline, a MIDI out)
//!   passes through as it is.

use audio::Audio;
use processor::{Direction, Format, Inputs, Outputs, Port, PortBuffer, Processor};
use time::Block;

/// A pin map as the wide slot reads it: for each input pin and each output
/// pin of the effect, the channels it reads or writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinMap {
    /// (pin, channel mask) named; any other pin is on its own channel.
    pub inputs: Vec<(u32, u64)>,
    pub outputs: Vec<(u32, u64)>,
    /// The channels its sidechain hears, when it was given some: from this
    /// one (0 is the first), this many.
    pub key: Option<(u32, u32)>,
}

impl PinMap {
    fn of(named: &[(u32, u64)], pin: usize) -> u64 {
        named
            .iter()
            .find(|(at, _)| *at as usize == pin)
            .map_or_else(|| if pin < 64 { 1 << pin } else { 0 }, |(_, mask)| *mask)
    }

    /// The channels input pin `pin` reads, the sidechain's pins from `key_pin`.
    fn read(&self, pin: usize, key_pin: usize) -> u64 {
        let own = PinMap::of(&self.inputs, pin);
        let Some((first, count)) = self.key.filter(|(first, count)| *count > 0 && first + count <= 64) else {
            return own;
        };
        let within = (first..first + count).fold(0, |mask, channel| mask | 1u64 << channel);
        let there = |(at, mask): &(u32, u64)| *at as usize >= key_pin && mask & within != 0;
        if pin < key_pin || self.inputs.iter().any(there) {
            own
        } else {
            1 << (first + (pin - key_pin) as u32 % count)
        }
    }
}

/// The pair `k` of a main wider than a pair (`main2`: 1, channels 3 and 4).
pub(super) fn main_pair(name: &str) -> Option<usize> {
    name.strip_prefix("main")?.parse::<usize>().ok()?.checked_sub(1).filter(|k| *k >= 1)
}

/// Where one of the effect's inputs comes from.
#[derive(Debug, Clone, Copy)]
enum Source {
    /// Built from the chain's channels by its pins, from this pin on.
    Pins(usize),
    /// The wide slot's own input of the same name, as it is.
    Outer(usize),
}

/// An effect running over a wide chain's channels ([module docs](self)).
pub struct WideSlot {
    effect: Box<dyn Processor>,
    ports: Vec<Port>,
    width: usize,
    /// Each input pin's channels.
    reads: Vec<u64>,
    /// Each output pin's channels.
    writes: Vec<u64>,
    sources: Vec<Source>,
    /// The slot's own: its first pair in and out, and each lane's.
    outer_main: usize,
    outer_lanes_in: Vec<usize>,
    outer_out: usize,
    outer_lanes_out: Vec<usize>,
    /// The effect's audio outputs written back: (its output, first pin).
    written: Vec<(usize, usize)>,
    /// Its output that says its share, if it says one.
    share: Option<usize>,
    /// Its other outputs, with the slot's of the same name.
    passed_out: Vec<(usize, usize)>,
    effect_in: Vec<PortBuffer>,
    effect_outputs: Vec<PortBuffer>,
    /// The chain's channels this block.
    channels: Vec<Vec<f32>>,
    /// Each channel's delay line, as long as the most latency it can have.
    lines: Vec<Vec<f32>>,
    at: usize,
    delay: usize,
}

impl WideSlot {
    /// `effect` (its slot) over a chain of `width` channels, on `pins`,
    /// its buffers made for `format`; delaying what it doesn't write by its
    /// latency, at most `most` frames. `lanes` names the pairs past the
    /// first, in order (channels 3 and 4 first); the chain's width is as
    /// many pairs as it names, past the first.
    #[must_use]
    pub fn new(effect: Box<dyn Processor>, width: u16, lanes: &[&'static str], pins: &PinMap, format: &Format, most: u32) -> WideSlot {
        let width = usize::from(width).max(2).min(2 * (lanes.len() + 1));
        let names = &lanes[..width.div_ceil(2) - 1];
        let effect_ports = effect.ports().to_vec();
        let inputs: Vec<&Port> = effect_ports.iter().filter(|port| port.direction == Direction::Input).collect();
        let main_pairs = inputs
            .iter()
            .filter(|port| port.kind.is::<Audio>() && main_pair(port.name).is_some())
            .count();
        // Its main's pins (2 for each of its pairs), then its sidechain's.
        let key_pin = 2 * (1 + main_pairs);
        let count = |ports: &[Port], direction: Direction| ports.iter().filter(|p| p.direction == direction).count();
        let mut ports: Vec<Port> = Vec::new();
        let mut sources = Vec::new();
        let mut effect_in = Vec::new();
        for port in &inputs {
            effect_in.push(PortBuffer::new(port.kind, format));
            let pin = match port.name {
                _ if !port.kind.is::<Audio>() => None,
                "in" => Some(0),
                "key" => Some(key_pin),
                name => main_pair(name).map(|k| 2 * k),
            };
            sources.push(match pin {
                Some(pin) => Source::Pins(pin),
                None => {
                    let at = count(&ports, Direction::Input);
                    ports.push(**port);
                    Source::Outer(at)
                }
            });
        }
        let outer_main = count(&ports, Direction::Input);
        ports.push(Port::input::<Audio>("in"));
        let mut outer_lanes_in = Vec::new();
        for name in names {
            outer_lanes_in.push(count(&ports, Direction::Input));
            ports.push(Port::input::<Audio>(name));
        }
        let mut written = Vec::new();
        let mut passed_out = Vec::new();
        let mut share = None;
        let mut effect_outputs = Vec::new();
        for (index, port) in effect_ports.iter().filter(|port| port.direction == Direction::Output).enumerate() {
            effect_outputs.push(PortBuffer::new(port.kind, format));
            let pin = match port.name {
                _ if !port.kind.is::<Audio>() => None,
                "out" => Some(0),
                name if name == crate::SHARE.name => {
                    share = Some(index);
                    continue;
                }
                name => main_pair(name).map(|k| 2 * k),
            };
            match pin {
                Some(pin) => written.push((index, pin)),
                None => {
                    passed_out.push((index, count(&ports, Direction::Output)));
                    ports.push(*port);
                }
            }
        }
        let outer_out = count(&ports, Direction::Output);
        ports.push(Port::output::<Audio>("out"));
        let mut outer_lanes_out = Vec::new();
        for name in names {
            outer_lanes_out.push(count(&ports, Direction::Output));
            ports.push(Port::output::<Audio>(name));
        }
        let out_pins = written.iter().map(|(_, pin)| pin + 2).max().unwrap_or(0);
        let frames = format.max_frames as usize;
        let length = (most as usize).max(effect.latency() as usize);
        let delay = effect.latency() as usize;
        WideSlot {
            reads: (0..key_pin + 2).map(|pin| pins.read(pin, key_pin)).collect(),
            writes: (0..out_pins).map(|pin| PinMap::of(&pins.outputs, pin)).collect(),
            effect,
            ports,
            width,
            sources,
            outer_main,
            outer_lanes_in,
            outer_out,
            outer_lanes_out,
            written,
            share,
            passed_out,
            effect_in,
            effect_outputs,
            channels: vec![vec![0.0; frames]; width],
            lines: vec![vec![0.0; length]; width],
            at: 0,
            delay: delay.min(length),
        }
    }

    // Pins add in ascending order, including the initial addition to
    // positive zero. Resolve each source only once per block.
    fn add(into: &mut [f32], from: &[f32]) {
        for (sum, sample) in into.iter_mut().zip(from) {
            *sum += sample;
        }
    }

    /// The slot's port and side carrying channel `c`, in or out.
    fn place(c: usize, first: usize, lanes: &[usize]) -> (Option<usize>, usize) {
        if c < 2 {
            (Some(first), c)
        } else {
            (lanes.get(c / 2 - 1).copied(), c % 2)
        }
    }
}

impl Processor for WideSlot {
    fn name(&self) -> &'static str {
        self.effect.name()
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn latency(&self) -> u32 {
        self.effect.latency()
    }

    fn never_ahead(&self) -> bool {
        self.effect.never_ahead()
    }

    fn compensate(&mut self, frames: u32) {
        self.effect.compensate(frames);
        self.delay = (frames as usize).min(self.lines.first().map_or(0, Vec::len));
    }

    fn automation(&self, index: u32) -> processor::Automation {
        self.effect.automation(index)
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        self.effect.automate(at, index, value);
    }

    fn release_automation(&mut self) {
        self.effect.release_automation();
    }

    fn status(&self) -> processor::sleep::Status {
        self.effect.status()
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.channels.first().map_or(0, Vec::len));
        // The chain's channels: the first pair on `in`, the others on their lanes.
        for c in 0..self.width {
            let (port, side) = Self::place(c, self.outer_main, &self.outer_lanes_in);
            let from = port
                .and_then(|port| inputs.get::<Audio>(port))
                .filter(|buffer| side < buffer.channels());
            let into = &mut self.channels[c][..frames];
            match from {
                Some(buffer) => into.copy_from_slice(&buffer.channel(side)[..frames]),
                None => into.fill(0.0),
            }
        }
        // Its inputs, by its pins.
        for (index, source) in self.sources.iter().enumerate() {
            let buffer = &mut self.effect_in[index];
            buffer.clear(block.frames);
            let first = match source {
                Source::Outer(outer) => {
                    if let Some(from) = inputs.buffer(*outer) {
                        buffer.merge_from(from, block.frames);
                    }
                    continue;
                }
                Source::Pins(first) => *first,
            };
            let Some(audio) = buffer.get_mut::<Audio>() else { continue };
            for side in 0..audio.channels() {
                let mut mask = self.reads.get(first + side).copied().unwrap_or(0);
                let into = &mut audio.channel_mut(side)[..frames];
                while mask != 0 {
                    let c = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    if let Some(channel) = self.channels.get(c) {
                        Self::add(into, channel);
                    }
                }
            }
        }
        for buffer in &mut self.effect_outputs {
            buffer.clear(block.frames);
        }
        self.effect
            .process(block, &Inputs::new(&self.effect_in), &mut Outputs::new(&mut self.effect_outputs));
        // Every channel: what its pins write, else itself, as late as the effect.
        let length = self.lines.first().map_or(0, Vec::len);
        let (delay, start) = (self.delay, self.at);
        let share = self
            .share
            .and_then(|output| self.effect_outputs[output].get::<Audio>())
            .map(|share| share.channel(0));
        let dry = share.is_some_and(|s| s[..frames].iter().all(|x| *x == 0.0));
        let wet = share.is_none_or(|s| s[..frames].iter().all(|x| *x == 1.0));
        for (c, (channel, line)) in self.channels.iter_mut().zip(self.lines.iter_mut()).enumerate() {
            let bit = 1u64 << c;
            let writes = !dry && self.writes.iter().any(|mask| mask & bit != 0);
            let (port, side) = Self::place(c, self.outer_out, &self.outer_lanes_out);
            let mut out = port
                .and_then(|p| outputs.get_mut::<Audio>(p))
                .filter(|b| side < b.channels())
                .map(|b| &mut b.channel_mut(side)[..frames]);
            let channel = &mut channel[..frames];
            // Read the previous dry samples before overwriting the ring.
            // Even a fully wet block can be followed by a bypass.
            if (!writes || !wet)
                && let Some(dst) = out.as_deref_mut()
            {
                crate::aligned_dry(line, start, delay, channel, dst);
            }
            if delay != 0 {
                crate::remember_dry(line, start, channel);
            }
            if !writes {
                continue;
            }
            let Some(out) = out else { continue };
            // The inputs have all been consumed. Reuse their storage for
            // the wet sum only when a blend also needs the delayed dry.
            let sum = if wet { &mut *out } else { &mut *channel };
            sum.fill(0.0);
            for &(output, first) in &self.written {
                let Some(source) = self.effect_outputs[output].get::<Audio>() else {
                    continue;
                };
                for pin in 0..source.channels() {
                    if self.writes.get(first + pin).is_some_and(|mask| mask & bit != 0) {
                        Self::add(sum, source.channel(pin));
                    }
                }
            }
            if !wet && let Some(share) = share {
                for ((dst, sample), &gain) in out.iter_mut().zip(channel).zip(share) {
                    *dst = match gain {
                        1.0 => *sample,
                        0.0 => *dst,
                        _ => *sample * gain + *dst * (1.0 - gain),
                    };
                }
            }
        }
        if length > 0 {
            self.at = (self.at + frames) % length;
        }
        for &(from, to) in &self.passed_out {
            if let Some(into) = outputs.buffer_mut(to) {
                into.merge_from(&self.effect_outputs[from], block.frames);
            }
        }
    }
}
