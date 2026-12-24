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
//! - the bass and drums playing along, when they're asked for: their own
//!   MIDI item, played the same way, to `rhythm-section-engine`;
//! - beside it, the reference recordings (`audio-item-player`), the two
//!   mixed by [`Mix`];
//! - and the count-in's click (`metronome`, kept to the count-in's beats),
//!   on the piano's side of the mix: the recording alone is the recording.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use audio::Audio;
use audio_item_player::Clip;
use item::{Item, Song};
use media::Decoded;
use midi_item_player::MidiItemPlayerController;
use processor::{Format, Inputs, Outputs, PortBuffer, Processor};
use tempo_map::TempoMap;
use time::{Block, SampleRate, Seconds};
use timebase::Timebases;
use transport::TransportAction;
use transport_engine::TransportController;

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

/// The loudest sample each was heard at since last asked, after
/// its gain: what a meter reads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Peaks {
    pub piano: f32,
    pub reference: f32,
    pub click: f32,
    /// The bass and drums.
    pub band: f32,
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
    /// The bass and drums: what plays their item on the same timeline, and
    /// what sounds them.
    band_items: midi_item_player::MidiItemPlayerProcessor,
    band: rhythm_section_engine::RhythmSection,
    band_midi: Vec<PortBuffer>,
    banded: Vec<PortBuffer>,
    /// The reference recordings, following the same timeline.
    references: audio_item_player::AudioItemPlayerProcessor,
    references_in: Vec<PortBuffer>,
    recorded: Vec<PortBuffer>,
    /// The count-in's click, on the same timeline.
    metronome: metronome::MetronomeProcessor,
    metronome_in: Vec<PortBuffer>,
    clicked: Vec<PortBuffer>,
    mix: Arc<Mix>,
    peaks: Peaks,
}

impl Chain {
    pub fn new(
        transport: transport_engine::TransportProcessor,
        items: midi_item_player::MidiItemPlayerProcessor,
        sampler: sampler_engine::SamplerProcessor,
        (band_items, band): (midi_item_player::MidiItemPlayerProcessor, rhythm_section_engine::RhythmSection),
        references: audio_item_player::AudioItemPlayerProcessor,
        metronome: metronome::MetronomeProcessor,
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
            band_midi: buffers(&band_items, false),
            banded: buffers(&band, false),
            band_items,
            band,
            references_in: buffers(&references, true),
            recorded: buffers(&references, false),
            references,
            metronome_in: buffers(&metronome, true),
            clicked: buffers(&metronome, false),
            metronome,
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
            .chain(&mut self.audio)
            .chain(&mut self.band_midi)
            .chain(&mut self.banded);
        let beside = self
            .references_in
            .iter_mut()
            .chain(&mut self.recorded)
            .chain(&mut self.metronome_in)
            .chain(&mut self.clicked);
        for buffer in buffers.chain(beside) {
            buffer.clear(frames);
        }
        self.transport
            .process(block, &Inputs::new(&[]), &mut Outputs::new(&mut self.timeline));
        if let Some(from) = self.timeline.first() {
            let following = [&mut self.items_in, &mut self.references_in, &mut self.metronome_in];
            for into in following.into_iter().filter_map(|inputs| inputs.first_mut()) {
                into.merge_from(from, frames);
            }
        }
        self.items
            .process(block, &Inputs::new(&self.items_in), &mut Outputs::new(&mut self.midi));
        self.sampler
            .process(block, &Inputs::new(&self.midi), &mut Outputs::new(&mut self.audio));
        // On the timeline the piano's item is on.
        self.band_items
            .process(block, &Inputs::new(&self.items_in), &mut Outputs::new(&mut self.band_midi));
        self.band
            .process(block, &Inputs::new(&self.band_midi), &mut Outputs::new(&mut self.banded));
        self.references
            .process(block, &Inputs::new(&self.references_in), &mut Outputs::new(&mut self.recorded));
        self.metronome
            .process(block, &Inputs::new(&self.metronome_in), &mut Outputs::new(&mut self.clicked));
        let frames = (frames as usize).min(left.len());
        let (to_piano, to_reference) = self.mix.read();
        let Peaks {
            mut piano,
            mut reference,
            mut click,
            mut band,
        } = self.peaks;
        for (side, out) in [&mut *left, &mut *right].into_iter().enumerate() {
            out[..frames].fill(0.0);
            for (buffer, gain, peak) in [
                (&self.audio, to_piano, &mut piano),
                (&self.recorded, to_reference, &mut reference),
                (&self.clicked, to_piano, &mut click),
                (&self.banded, to_piano, &mut band),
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
        self.peaks = Peaks {
            piano,
            reference,
            click,
            band,
        };
    }

    /// The loudest each was heard since last asked, and the meter started again.
    #[allow(dead_code, reason = "the browser's worklet reports them; the desktop has no meter")]
    pub fn take_peaks(&mut self) -> Peaks {
        std::mem::take(&mut self.peaks)
    }
}

/// The bass and drums at `rate`, silent until they're given an item
/// ([`play_along`]): the controller of what plays it, and both processors.
pub fn band(
    rate: SampleRate,
) -> (
    MidiItemPlayerController,
    (midi_item_player::MidiItemPlayerProcessor, rhythm_section_engine::RhythmSection),
) {
    let (controller, items) = midi_item_player::MidiItemPlayer::pair();
    (controller, (items, rhythm_section_engine::RhythmSection::new(rate)))
}

/// `items` playing `band` on `tempo` from now on, or nothing with none.
pub fn play_along(items: &MidiItemPlayerController, band: Option<&Item>, tempo: &TempoMap, rate: SampleRate) {
    let played: Vec<&Item> = band.into_iter().collect();
    items.play(midi_item_player::schedule(&played, &Song::new(tempo, &Timebases::default()), rate));
}

/// The count-in's click at `rate`: silent until a chart with one is
/// followed ([`count_in`]), where a metronome by itself clicks every beat.
pub fn click(rate: SampleRate) -> (metronome::MetronomeController, metronome::MetronomeProcessor) {
    let (controller, processor) = metronome::metronome(rate);
    count_in(&controller, &TempoMap::default(), None);
    (controller, processor)
}

/// `metronome` clicking the beats of `span` (from and to, seconds) on
/// `tempo` and no others: the count-in, or nothing where there is none.
pub fn count_in(metronome: &metronome::MetronomeController, tempo: &TempoMap, span: Option<(f64, f64)>) {
    let (from, to) = span.unwrap_or_default();
    metronome.follow(tempo);
    metronome.only_between(Some((Seconds(from), Seconds(to))));
}

/// `transport` going round `looped` (from and to, seconds), or on to the
/// end with none.
pub fn go_round(transport: &TransportController, looped: Option<(f64, f64)>) {
    // Refused only for a loop under ten milliseconds, which no bar is, and
    // for turning off what is off.
    if let Some((start, end)) = looped {
        let _ = transport.execute(TransportAction::SetLoopRange { start, end });
    }
    let _ = transport.execute(TransportAction::SetLooping { on: looped.is_some() });
}

/// The clip that plays `item` of the recording `media`: cut to the
/// recording's own length (a chart's `\media` is placed as long as an
/// hour). `None`: the item isn't audio.
#[must_use]
pub fn clip_of(item: &Item, media: &Arc<Decoded>, rate: SampleRate) -> Option<Clip> {
    let seconds = media.frames() as f64 / f64::from(media.info.rate);
    let item = Item {
        // Played slower it lasts longer.
        length: item.length.min((seconds - item.offset).max(0.0) / item.rate),
        ..item.clone()
    };
    audio_item_player::clip(&item, rate, |_| Some(media.clone()))
}
