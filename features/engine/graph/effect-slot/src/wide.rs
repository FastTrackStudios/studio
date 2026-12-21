//! An effect on a chain wider than a pair, as REAPER runs one: the chain
//! carries all its track's channels, and the effect reads and writes them
//! by its pin map.
//!
//! - **Lanes.** The graph's buffers are pairs, so a chain of `width`
//!   channels carries channels 1 and 2 on `in` / `out` and each further
//!   pair on a lane of its own, named as the graph names them (its caller
//!   gives the names: `lane2` is channels 3 and 4).
//! - **Pins.** The effect's input pins run port after port: its main
//!   input's (`in`, pins 0 and 1), then its sidechain's (`key`, 2 and 3);
//!   its output pins are its `out`'s (0 and 1). Each pin reads, or writes,
//!   the channels its mask names (bit `c`: channel `c + 1`; several: their
//!   sum), REAPER's default being pin `k` on channel `k + 1`.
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
}

impl PinMap {
    fn of(named: &[(u32, u64)], pin: u32) -> u64 {
        named.iter().find(|(at, _)| *at == pin).map_or_else(|| if pin < 64 { 1 << pin } else { 0 }, |(_, mask)| *mask)
    }
}

/// Where one of the effect's inputs comes from.
#[derive(Debug, Clone, Copy)]
enum Source {
    /// Its main input: the channels its pins 0 and 1 read.
    Main,
    /// Its sidechain: pins 2 and 3.
    Key,
    /// The wide slot's own input of the same name, as it is.
    Outer(usize),
}

/// An effect running over a wide chain's channels ([module docs](self)).
pub struct WideSlot {
    effect: Box<dyn Processor>,
    ports: Vec<Port>,
    width: usize,
    /// Each input pin's channels, main then sidechain.
    reads: [u64; 4],
    /// Each output pin's channels.
    writes: [u64; 2],
    sources: Vec<Source>,
    /// The slot's inputs: its main pair, and each lane's.
    outer_main: Option<usize>,
    outer_lanes_in: Vec<usize>,
    outer_out: Option<usize>,
    outer_lanes_out: Vec<usize>,
    /// The effect's `out`, and its other outputs with the slot's of the same name.
    effect_out: Option<usize>,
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
        let mut ports: Vec<Port> = Vec::new();
        let mut sources = Vec::new();
        let mut effect_in = Vec::new();
        let mut effect_outputs = Vec::new();
        // Its own inputs, but its sidechain, which the chain's channels feed.
        for port in effect_ports.iter().filter(|port| port.direction == Direction::Input) {
            effect_in.push(PortBuffer::new(port.kind, format));
            let source = match port.name {
                "in" if port.kind.is::<Audio>() => Source::Main,
                "key" if port.kind.is::<Audio>() => Source::Key,
                _ => Source::Outer(ports.iter().filter(|p: &&Port| p.direction == Direction::Input).count()),
            };
            if matches!(source, Source::Outer(_)) {
                ports.push(*port);
            }
            sources.push(source);
        }
        let outer_main = Some(ports.iter().filter(|p| p.direction == Direction::Input).count());
        ports.push(Port::input::<Audio>("in"));
        let mut outer_lanes_in = Vec::new();
        for name in names {
            outer_lanes_in.push(ports.iter().filter(|p| p.direction == Direction::Input).count());
            ports.push(Port::input::<Audio>(name));
        }
        // Its own outputs, its `out` written back to the channels.
        let mut passed_out = Vec::new();
        let mut effect_out = None;
        for (index, port) in effect_ports.iter().filter(|port| port.direction == Direction::Output).enumerate() {
            effect_outputs.push(PortBuffer::new(port.kind, format));
            if port.name == "out" && port.kind.is::<Audio>() {
                effect_out = Some(index);
            } else {
                passed_out.push((index, ports.iter().filter(|p| p.direction == Direction::Output).count()));
                ports.push(*port);
            }
        }
        let outer_out = Some(ports.iter().filter(|p| p.direction == Direction::Output).count());
        ports.push(Port::output::<Audio>("out"));
        let mut outer_lanes_out = Vec::new();
        for name in names {
            outer_lanes_out.push(ports.iter().filter(|p| p.direction == Direction::Output).count());
            ports.push(Port::output::<Audio>(name));
        }
        let frames = format.max_frames as usize;
        let length = (most as usize).max(effect.latency() as usize);
        let delay = effect.latency() as usize;
        WideSlot {
            reads: [0, 1, 2, 3].map(|pin| PinMap::of(&pins.inputs, pin)),
            writes: [0, 1].map(|pin| PinMap::of(&pins.outputs, pin)),
            effect,
            ports,
            width,
            sources,
            outer_main,
            outer_lanes_in,
            outer_out,
            outer_lanes_out,
            effect_out,
            passed_out,
            effect_in,
            effect_outputs,
            channels: vec![vec![0.0; frames]; width],
            lines: vec![vec![0.0; length]; width],
            at: 0,
            delay: delay.min(length),
        }
    }

    /// Channel `c` this block, as the pins sum it.
    fn summed(channels: &[Vec<f32>], mask: u64, k: usize) -> f32 {
        let mut sum = 0.0;
        let mut rest = mask;
        while rest != 0 {
            let c = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            if let Some(channel) = channels.get(c) {
                sum += channel[k];
            }
        }
        sum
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

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        self.effect.automate(at, index, value);
    }

    fn status(&self) -> processor::sleep::Status {
        self.effect.status()
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.channels.first().map_or(0, Vec::len));
        // The chain's channels: the first pair on `in`, the others on their lanes.
        for c in 0..self.width {
            let (port, side) = if c < 2 { (self.outer_main, c) } else { (self.outer_lanes_in.get(c / 2 - 1).copied(), c % 2) };
            let from = port.and_then(|port| inputs.get::<Audio>(port)).filter(|buffer| side < buffer.channels());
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
            let pins = match source {
                Source::Outer(outer) => {
                    if let Some(from) = inputs.buffer(*outer) {
                        buffer.merge_from(from, block.frames);
                    }
                    continue;
                }
                Source::Main => [self.reads[0], self.reads[1]],
                Source::Key => [self.reads[2], self.reads[3]],
            };
            let Some(audio) = buffer.get_mut::<Audio>() else { continue };
            for (side, mask) in pins.into_iter().enumerate().take(audio.channels()) {
                let channel = audio.channel_mut(side);
                for (k, sample) in channel[..frames].iter_mut().enumerate() {
                    *sample = Self::summed(&self.channels, mask, k);
                }
            }
        }
        for buffer in &mut self.effect_outputs {
            buffer.clear(block.frames);
        }
        self.effect.process(block, &Inputs::new(&self.effect_in), &mut Outputs::new(&mut self.effect_outputs));
        // Every channel: what its pins write, else itself, as late as the effect.
        let length = self.lines.first().map_or(0, Vec::len);
        let (writes, delay, start) = (self.writes, self.delay, self.at);
        let effect_out = self.effect_out.and_then(|at| self.effect_outputs[at].get::<Audio>());
        for (c, (channel, line)) in self.channels.iter_mut().zip(self.lines.iter_mut()).enumerate() {
            let written = writes.iter().any(|mask| mask & (1 << c) != 0);
            let mut at = start;
            for (k, sample) in channel[..frames].iter_mut().enumerate() {
                let input = *sample;
                let delayed = if delay == 0 || length == 0 {
                    input
                } else {
                    let read = line[(at + length - delay) % length];
                    line[at] = input;
                    read
                };
                if length > 0 {
                    at = (at + 1) % length;
                }
                *sample = if written {
                    writes
                        .iter()
                        .enumerate()
                        .filter(|(_, mask)| *mask & (1 << c) != 0)
                        .filter_map(|(pin, _)| effect_out.filter(|out| pin < out.channels()).map(|out| out.channel(pin)[k]))
                        .sum()
                } else {
                    delayed
                };
            }
            let (port, side) = if c < 2 { (self.outer_out, c) } else { (self.outer_lanes_out.get(c / 2 - 1).copied(), c % 2) };
            if let Some(out) = port.and_then(|port| outputs.get_mut::<Audio>(port)).filter(|buffer| side < buffer.channels()) {
                out.channel_mut(side)[..frames].copy_from_slice(&channel[..frames]);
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
