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
//!   mixed by [`Mix`];
//! - a note just written or pressed, struck on the same piano for a moment
//!   ([`Strikes`]), while nothing plays;
//! - and the count-in's click (`metronome`, kept to the count-in's beats),
//!   on the piano's side of the mix: the recording alone is the recording.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use audio::Audio;
use audio_item_player::Clip;
use item::Item;
use media::Decoded;
use midi::{Midi, MidiEvent};
use processor::{Format, Inputs, Outputs, PortBuffer, Processor};
use tempo_map::TempoMap;
use time::{Block, SampleRate, Seconds};
use transport::{Follow, Timeline, TransportAction};
use transport_engine::TransportController;

/// The longest block a device may hand (some ignore the size asked for).
pub const MAX_FRAMES: u32 = 4_096;
/// What the piano is called in the sampler's bank.
pub const PIANO: &str = "piano";

/// `pack`, the piano's `.signalpack`, with its middle C in tune. The packs
/// made until 2026-12-24 say the samples of C4 (on B3, C4 and C#4) are of B3,
/// so those three keys sounded a semitone sharp; the samples are right, and
/// the table that names their keys is mended here, in place.
pub fn in_tune(pack: &mut [u8]) {
    const SAID: &[u8] = b"root_key 59";
    let number = |at: usize| {
        pack.get(at..at + 8)
            .and_then(|bytes| usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok())
    };
    // The pack's header: where its table starts, and how long it is.
    let (Some(from), Some(length)) = (number(24), number(32)) else {
        return;
    };
    let Some(table) = pack.get_mut(from..from.saturating_add(length)) else {
        return;
    };
    for zone in table.split_mut(|byte| *byte == b'\n') {
        if zone.windows(4).any(|name| name == b"/C4v")
            && let Some(at) = zone.windows(SAID.len()).position(|said| said == SAID)
        {
            zone[at..at + SAID.len()].copy_from_slice(b"root_key 60");
        }
    }
}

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

/// The most notes struck together: a bass and a voicing of seven.
const STRUCK: usize = 8;
/// How long they are held, seconds.
const HELD_FOR: f64 = 0.5;
/// How hard they are struck: a chord's loudness with no dynamic written.
pub const STRUCK_VELOCITY: u8 = 80;

/// Notes asked to be heard for a moment, beside the chart: the latest only,
/// so no two asked at once pile up. A value, not a command queue: a byte a
/// note (its pitch, the top bit set), 0 for none.
#[derive(Default)]
pub struct Strikes(AtomicU64);

impl Strikes {
    /// `pitches` (the first eight) struck at the next block, in place of what
    /// was struck last. Nothing comes of it while the chart plays.
    pub fn strike(&self, pitches: &[u8]) {
        let mut notes = [0; STRUCK];
        for (note, pitch) in notes.iter_mut().zip(pitches.iter().filter(|pitch| **pitch < 128)) {
            *note = pitch | 0x80;
        }
        if notes != [0; STRUCK] {
            self.0.store(u64::from_le_bytes(notes), Ordering::Release);
        }
    }

    /// What was asked since last taken, and nothing asked now.
    fn take(&self) -> [u8; STRUCK] {
        self.0.swap(0, Ordering::Acquire).to_le_bytes()
    }
}

/// The notes of `struck` as pitches.
fn pitches(struck: [u8; STRUCK]) -> impl Iterator<Item = u8> {
    struck.into_iter().filter(|note| *note != 0).map(|note| note & 0x7f)
}

/// The loudest sample each was heard at since last asked, after
/// its gain: what a meter reads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Peaks {
    pub piano: f32,
    pub reference: f32,
    pub click: f32,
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
    /// The sampler's input: what is struck, then the chart's MIDI.
    pub(crate) piano_in: Vec<PortBuffer>,
    strikes: Arc<Strikes>,
    /// The notes struck and still held, and for how many frames more.
    struck: [u8; STRUCK],
    held: u32,
    /// Whether the chart plays, as the timeline says it.
    follow: Follow,
    /// The sampler's output (the piano, stereo).
    audio: Vec<PortBuffer>,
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
            piano_in: buffers(&sampler, true),
            strikes: Arc::default(),
            struck: [0; STRUCK],
            held: 0,
            follow: Follow::default(),
            audio: buffers(&sampler, false),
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

    /// What notes are struck through, beside the chart.
    pub fn strikes(&self) -> Arc<Strikes> {
        self.strikes.clone()
    }

    /// What is struck in `block`, for the piano: the last let go as another
    /// is struck, as its moment is over, or as the chart plays.
    fn strike(&mut self, block: &Block) {
        let mut playing = false;
        if let Some(timeline) = self.timeline.first().and_then(PortBuffer::get::<Timeline>) {
            self.follow.block(timeline, block.frames, |run| playing |= run.playing);
        }
        let Some(piano) = self.piano_in.first_mut().and_then(PortBuffer::get_mut::<Midi>) else {
            return;
        };
        let asked = self.strikes.take();
        let again = asked != [0; STRUCK] && !playing;
        if playing || again {
            for pitch in pitches(std::mem::take(&mut self.struck)) {
                piano.push(MidiEvent::note_off(0, 0, pitch));
            }
        }
        if again {
            self.struck = asked;
            self.held = (HELD_FOR * f64::from(block.rate.hz())) as u32;
            for pitch in pitches(asked) {
                piano.push(MidiEvent::note_on(0, 0, pitch, STRUCK_VELOCITY));
            }
        }
        if self.held >= block.frames {
            self.held -= block.frames;
            return;
        }
        for pitch in pitches(std::mem::take(&mut self.struck)) {
            piano.push(MidiEvent::note_off(self.held, 0, pitch));
        }
        self.held = 0;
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
            .chain(&mut self.piano_in)
            .chain(&mut self.audio);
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
        self.strike(block);
        if let (Some(into), Some(chart)) = (self.piano_in.first_mut(), self.midi.first()) {
            into.merge_from(chart, frames);
        }
        self.sampler
            .process(block, &Inputs::new(&self.piano_in), &mut Outputs::new(&mut self.audio));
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
        } = self.peaks;
        for (side, out) in [&mut *left, &mut *right].into_iter().enumerate() {
            out[..frames].fill(0.0);
            for (buffer, gain, peak) in [
                (&self.audio, to_piano, &mut piano),
                (&self.recorded, to_reference, &mut reference),
                (&self.clicked, to_piano, &mut click),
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
        self.peaks = Peaks { piano, reference, click };
    }

    /// The loudest each was heard since last asked, and the meter started again.
    #[allow(dead_code, reason = "the browser's worklet reports them; the desktop has no meter")]
    pub fn take_peaks(&mut self) -> Peaks {
        std::mem::take(&mut self.peaks)
    }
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
