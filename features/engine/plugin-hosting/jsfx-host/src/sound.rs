//! A JSFX instance's sound in the graph: a `processor::Processor` playing
//! its effect, a block at a time.
//!
//! - **Its sound** is the track's pair in (and its key, a sidechain, on the
//!   inputs past them), the pair out; a channel its code has no pin for
//!   passes through, as REAPER plays it.
//! - **Notes** go in on their frames. What it sends back isn't heard by
//!   anything yet (a hosted plug-in has no MIDI out in the graph).
//! - **Automation** reaches its sliders at the start of the block it falls
//!   in, as REAPER moves a JSFX's sliders once a block.
//! - **Where the song is**: the block's first run of the timeline, as
//!   REAPER tells a JSFX once a block.
//! - The effect is shared with the host (its parameters and state are set
//!   there): each block holds it for the block.

use std::sync::{Arc, Mutex};

use audio::Audio;
use midi::Midi;
use parameters::Normalized;
use plugin_host::Ports;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};

use crate::{Jsfx, MidiEvent, Transport, host::Sliders};

/// The most automation points a block takes; any more wait for the next.
const WAITING: usize = 256;

/// The most notes a block takes in.
const NOTES: usize = 1024;

pub(crate) struct JsfxSound {
    fx: Arc<Mutex<Jsfx>>,
    ports: &'static [Port],
    /// Its sound, key, notes and timeline inputs, by their place among its inputs.
    wiring: (Option<usize>, Option<usize>, Option<usize>, Option<usize>),
    parameters: Sliders,
    rate: f64,
    max_frames: usize,
    latency: u32,
    /// The track's pair, then the key's channels.
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    midi: Vec<MidiEvent>,
    /// Slider moves for the next block: (slider, plain value).
    waiting: Vec<(u32, f64)>,
    follow: Follow,
}

impl JsfxSound {
    pub(crate) fn new(fx: Arc<Mutex<Jsfx>>, ports: &Ports, parameters: Sliders, rate: f64, max_frames: u32) -> JsfxSound {
        let ports = plugin_audio::ports_for(ports);
        let input = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .position(|port| port.name == name)
        };
        let (channels, latency) = {
            let fx = crate::host::lock(&fx);
            (fx.inputs().max(fx.outputs()).max(2) as usize, fx.latency())
        };
        let frames = max_frames as usize;
        JsfxSound {
            fx,
            ports,
            wiring: (
                input(plugin_audio::SOUND_IN),
                input(plugin_audio::KEY),
                input(plugin_audio::NOTES),
                input(plugin_audio::TIMELINE),
            ),
            parameters,
            rate,
            max_frames: frames,
            latency,
            ins: vec![vec![0.0; frames]; channels],
            outs: vec![vec![0.0; frames]; 2],
            midi: Vec::with_capacity(NOTES),
            waiting: Vec::with_capacity(WAITING),
            follow: Follow::default(),
        }
    }

    /// Where the song is on the block's first frame, from its first run.
    fn transport(&self, run: &Run) -> Transport {
        let song = plugin_audio::song_position(run, self.rate);
        let signature = song.meter.map_or((4, 4), |meter| {
            (u32::from(meter.signature.numerator), u32::from(meter.signature.denominator))
        });
        Transport {
            playing: song.playing,
            tempo: song.tempo,
            position: song.seconds(),
            beats: song.beats(),
            signature,
        }
    }
}

impl Processor for JsfxSound {
    fn name(&self) -> &'static str {
        "jsfx"
    }

    fn ports(&self) -> &[Port] {
        self.ports
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::Steps(processor::HOSTED_STEP)
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        let Some((slider, described)) = self.parameters.get(index as usize) else {
            return;
        };
        if self.waiting.len() < self.waiting.capacity() {
            self.waiting.push((*slider, described.plain(Normalized::new(value))));
        }
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.max_frames);
        // The track's pair, then its key on the channels after.
        let sound = self.wiring.0.and_then(|port| inputs.get::<Audio>(port));
        let key = self.wiring.1.and_then(|port| inputs.get::<Audio>(port));
        for (channel, into) in self.ins.iter_mut().enumerate() {
            let from = match channel {
                0 | 1 => sound.filter(|sound| channel < sound.channels()).map(|sound| sound.channel(channel)),
                _ => key.filter(|key| channel - 2 < key.channels()).map(|key| key.channel(channel - 2)),
            };
            let into = &mut into[..frames];
            let heard = from.map_or(0, |from| frames.min(from.len()));
            if let Some(from) = from {
                into[..heard].copy_from_slice(&from[..heard]);
            }
            into[heard..].fill(0.0);
        }
        self.midi.clear();
        if let Some(notes) = self.wiring.2.and_then(|port| inputs.get::<Midi>(port)) {
            for event in notes.iter().filter(|event| (event.offset as usize) < frames).take(NOTES) {
                self.midi.push(MidiEvent {
                    offset: event.offset,
                    bytes: event.bytes.to_vec(),
                });
            }
        }
        let mut first = None;
        if let Some(timeline) = self.wiring.3.and_then(|port| inputs.get::<Timeline>(port)) {
            self.follow.block(timeline, frames as u32, |run| {
                first.get_or_insert(run);
            });
        }
        let transport = first.as_ref().map(|run| self.transport(run));
        {
            let mut fx = crate::host::lock(&self.fx);
            for (slider, value) in self.waiting.drain(..) {
                fx.set_slider(slider, value);
            }
            let ins: Vec<&[f32]> = self.ins.iter().map(|channel| &channel[..frames]).collect();
            let mut outs: Vec<&mut [f32]> = self.outs.iter_mut().map(|channel| &mut channel[..frames]).collect();
            fx.process(&ins, &mut outs, frames, &self.midi, transport);
        }
        if let Some(out) = outputs.get_mut::<Audio>(0) {
            for (channel, from) in self.outs.iter().enumerate().take(out.channels()) {
                let into = out.channel_mut(channel);
                let count = frames.min(into.len());
                into[..count].copy_from_slice(&from[..count]);
            }
        }
    }
}
