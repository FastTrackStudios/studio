//! The processors and the buffers between them, run a block at a time:
//! Keyflow's whole sound, with no device in it. The desktop runs it in a
//! sound card's callback; a browser's worklet compiles this same file
//! (`apps/keyflow/web-engine-assembly`, `#[path]`) and runs it in
//! `process`, so the two cannot drift apart.
//!
//! - the transport (`transport-engine`): where playback is; its timeline
//!   goes to
//! - the chart's MIDI (`midi-item-player`): the chart's item, voiced for the
//!   piano, every note on its frame; its MIDI goes to
//! - the piano (`sampler-engine`);
//! - beside it, the reference recordings (`audio-item-player`), the two
//!   mixed by [`Mix`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use audio::Audio;
use audio_item_player::Clip;
use item::Item;
use media::Decoded;
use processor::{Format, Inputs, Outputs, PortBuffer, Processor};
use time::{Block, SampleRate};

/// The longest block a device may hand (some ignore the size asked for).
pub const MAX_FRAMES: u32 = 4_096;
/// What the piano is called in the sampler's bank.
pub const PIANO: &str = "piano";

/// The two gains: the piano's and the reference's, as `f32` bits. Values,
/// not commands: only the latest matters.
pub struct Mix {
    piano: AtomicU32,
    reference: AtomicU32,
}

impl Default for Mix {
    fn default() -> Mix {
        Mix {
            piano: AtomicU32::new(1.0_f32.to_bits()),
            reference: AtomicU32::new(1.0_f32.to_bits()),
        }
    }
}

impl Mix {
    /// The gains for a mix `piano` (0 the reference alone, 1 the piano
    /// alone): both full in the middle, the other fading out toward an end.
    #[must_use]
    pub fn gains(piano: f32) -> (f32, f32) {
        let piano = piano.clamp(0.0, 1.0);
        ((2.0 * piano).min(1.0), (2.0 * (1.0 - piano)).min(1.0))
    }

    pub fn set(&self, piano: f32) {
        let (to_piano, to_reference) = Mix::gains(piano);
        self.piano.store(to_piano.to_bits(), Ordering::Relaxed);
        self.reference.store(to_reference.to_bits(), Ordering::Relaxed);
    }

    fn read(&self) -> (f32, f32) {
        (
            f32::from_bits(self.piano.load(Ordering::Relaxed)),
            f32::from_bits(self.reference.load(Ordering::Relaxed)),
        )
    }
}

/// The loudest sample each of the two was heard at since last asked, after
/// its gain: what a meter reads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Peaks {
    pub piano: f32,
    pub reference: f32,
}

/// The processors and the buffers between them, run a block at a time.
pub struct Chain {
    transport: transport_engine::TransportProcessor,
    items: midi_item_player::MidiItemPlayerProcessor,
    sampler: sampler_engine::SamplerProcessor,
    /// The transport's outputs (its timeline, its declick).
    timeline: Vec<PortBuffer>,
    /// The item player's input (the timeline) and output (its MIDI).
    items_in: Vec<PortBuffer>,
    pub(crate) midi: Vec<PortBuffer>,
    /// The sampler's output (the piano, stereo).
    audio: Vec<PortBuffer>,
    /// The reference recordings, following the same timeline.
    references: audio_item_player::AudioItemPlayerProcessor,
    references_in: Vec<PortBuffer>,
    recorded: Vec<PortBuffer>,
    mix: Arc<Mix>,
    peaks: Peaks,
}

impl Chain {
    pub fn new(
        transport: transport_engine::TransportProcessor,
        items: midi_item_player::MidiItemPlayerProcessor,
        sampler: sampler_engine::SamplerProcessor,
        references: audio_item_player::AudioItemPlayerProcessor,
        mix: Arc<Mix>,
    ) -> Chain {
        let format = Format {
            max_frames: MAX_FRAMES,
            channels: 2,
            events: 512,
        };
        let buffers = |processor: &dyn Processor, input: bool| -> Vec<PortBuffer> {
            processor
                .ports()
                .iter()
                .filter(|port| (port.direction == processor::Direction::Input) == input)
                .map(|port| PortBuffer::new(port.kind, &format))
                .collect()
        };
        Chain {
            timeline: buffers(&transport, false),
            items_in: buffers(&items, true),
            midi: buffers(&items, false),
            audio: buffers(&sampler, false),
            references_in: buffers(&references, true),
            recorded: buffers(&references, false),
            references,
            mix,
            transport,
            items,
            sampler,
            peaks: Peaks::default(),
        }
    }

    /// One block into `left` and `right`. Real-time safe: the buffers are
    /// the chain's own, made before.
    pub fn process(&mut self, block: &Block, left: &mut [f32], right: &mut [f32]) {
        let frames = block.frames;
        let buffers = self
            .timeline
            .iter_mut()
            .chain(&mut self.items_in)
            .chain(&mut self.midi)
            .chain(&mut self.audio);
        for buffer in buffers.chain(&mut self.references_in).chain(&mut self.recorded) {
            buffer.clear(frames);
        }
        self.transport
            .process(block, &Inputs::new(&[]), &mut Outputs::new(&mut self.timeline));
        if let Some(from) = self.timeline.first() {
            for into in self.items_in.first_mut().into_iter().chain(self.references_in.first_mut()) {
                into.merge_from(from, frames);
            }
        }
        self.items
            .process(block, &Inputs::new(&self.items_in), &mut Outputs::new(&mut self.midi));
        self.sampler
            .process(block, &Inputs::new(&self.midi), &mut Outputs::new(&mut self.audio));
        self.references
            .process(block, &Inputs::new(&self.references_in), &mut Outputs::new(&mut self.recorded));
        let frames = (frames as usize).min(left.len());
        let (to_piano, to_reference) = self.mix.read();
        let (mut piano, mut reference) = (self.peaks.piano, self.peaks.reference);
        for (side, out) in [&mut *left, &mut *right].into_iter().enumerate() {
            out[..frames].fill(0.0);
            for (buffer, gain, peak) in [
                (&self.audio, to_piano, &mut piano),
                (&self.recorded, to_reference, &mut reference),
            ] {
                let Some(heard) = buffer.first().and_then(PortBuffer::get::<Audio>) else {
                    continue;
                };
                // A mono recording is heard on both sides.
                let channel = heard.channel(side.min(heard.channels().saturating_sub(1)));
                for (sample, from) in out[..frames].iter_mut().zip(channel) {
                    let heard = from * gain;
                    *sample += heard;
                    *peak = peak.max(heard.abs());
                }
            }
        }
        self.peaks = Peaks { piano, reference };
    }

    /// The loudest each was heard since last asked, and the meter started again.
    #[allow(dead_code, reason = "the browser's worklet reports them; the desktop has no meter")]
    pub fn take_peaks(&mut self) -> Peaks {
        std::mem::take(&mut self.peaks)
    }
}

/// The clip that plays `item` of the recording `media`: cut to the
/// recording's own length (a chart's `\media` is placed as long as an
/// hour). `None`: the item isn't audio.
#[must_use]
pub fn clip_of(item: &Item, media: &Arc<Decoded>, rate: SampleRate) -> Option<Clip> {
    let seconds = media.frames() as f64 / f64::from(media.info.rate);
    let item = Item {
        length: item.length.min((seconds - item.offset).max(0.0)),
        ..item.clone()
    };
    audio_item_player::clip(&item, rate, |_| Some(media.clone()))
}
