//! Keyflow's sound on this computer: the chart played on a piano through
//! the sound card. Signal's lightest way to play: no engine and no session,
//! three processors run a block at a time on the device's thread, each
//! feeding the next:
//!
//! - the transport (`transport-engine`): where playback is, and play, stop
//!   and seek; its timeline goes to
//! - the chart's MIDI (`midi-item-player`): the chart's item, voiced for the
//!   piano, every note on its frame; its MIDI goes to
//! - the piano (`sampler-engine`): the Salamander Grand, a `.signalpack`
//!   (`KEYFLOW_PIANO`, else `<data>/FastTrackStudio/content/Salamander
//!   Grand.signalpack`), loaded and decoded on a thread of its own;
//! - beside it, the reference recordings (`audio-item-player`), decoded on
//!   a thread of their own, the two mixed by [`Mix`].
//!
//! [`piano`] makes it; it's Keyflow's [`Playback`].
//!
//! And each chart's shared document ([`live`]): its copy and session host
//! on the user's own carrier, hosted or joined.

pub mod live;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use audio_item_player::{AudioItemPlayer, AudioItemPlayerController};
use keyflow_pages::playback::Reference;
use media::Decoded;

use audio::{Audio, AudioBuffer};
use audio_device::{AudioDevice as _, Config};
use item::Song;
use keyflow_pages::playback::{Heard, Playback};
use midi_item_player::{MidiItemPlayer, MidiItemPlayerController};
use processor::{Format, Inputs, Outputs, PortBuffer, Processor};
use sampler_bank::SamplerBank;
use sampler_engine::{Sampler, SamplerController};
use sound_card::SoundCard;
use time::{Block, SampleRate, Seconds};
use timebase::Timebases;
use transport::{TransportAction, TransportState};
use transport_engine::TransportController;

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
/// The longest block a device may hand (some ignore the size asked for).
const MAX_FRAMES: u32 = 4_096;
const PIANO: &str = "piano";

/// Where the piano is: `KEYFLOW_PIANO`, else the content folder's.
#[must_use]
pub fn piano_pack() -> PathBuf {
    std::env::var_os("KEYFLOW_PIANO").map_or_else(
        || {
            dirs::data_dir()
                .unwrap_or_default()
                .join("FastTrackStudio/content/Salamander Grand.signalpack")
        },
        PathBuf::from,
    )
}

/// The piano on the sound card, playing the chart.
pub struct Piano {
    transport: TransportController,
    items: MidiItemPlayerController,
    references: AudioItemPlayerController,
    mix: Arc<Mix>,
    /// The recordings decoded, by file: each read once.
    decoded: Arc<Mutex<HashMap<PathBuf, Arc<Decoded>>>>,
    /// The references last followed: a recording is decoded again only
    /// when they change, not at every edit.
    followed: Mutex<Vec<Reference>>,
    rate: SampleRate,
    /// Why it's silent: still loading, no pack, no sound card.
    silent: Arc<Mutex<Option<String>>>,
    /// The open device: playing while it's held.
    _card: Option<SoundCard>,
}

/// The piano of `pack` on the default sound card: the device opened now
/// (silent until the piano is in), the pack loaded on a thread of its own.
#[must_use]
pub fn piano(pack: &Path) -> Piano {
    let rate = SampleRate::new(RATE).expect("48 kHz is a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = MidiItemPlayer::pair();
    let (sampler, sampler_processor) = Sampler::new(MAX_FRAMES);
    let (references, references_processor) = AudioItemPlayer::pair();
    let mix = Arc::new(Mix::default());
    let silent = Arc::new(Mutex::new(Some("The piano is loading".to_owned())));
    let chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        mix.clone(),
    );
    let (card, chain) = match open(chain, rate) {
        Ok(card) => (Some(card), None),
        Err((why, chain)) => {
            *silent.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("No sound card: {why}"));
            (None, Some(chain))
        }
    };
    // No device: the chain kept running at the device's pace, its sound
    // dropped, so the chart still plays and the page follows.
    if let Some(chain) = chain {
        unheard(*chain, rate);
    }
    load(pack.to_owned(), sampler, silent.clone());
    Piano {
        transport,
        items,
        references,
        mix,
        decoded: Arc::default(),
        followed: Mutex::default(),
        rate,
        silent,
        _card: card,
    }
}

/// The pack loaded and decoded, then handed to the sampler; what went
/// wrong said in `silent`. Its finished voices freed on a timer.
fn load(pack: PathBuf, sampler: SamplerController, silent: Arc<Mutex<Option<String>>>) {
    let spawned = std::thread::Builder::new().name("keyflow-piano".into()).spawn(move || {
        let said = |why: Option<String>| *silent.lock().unwrap_or_else(PoisonError::into_inner) = why;
        if !pack.is_file() {
            return said(Some(format!("No piano: put the Salamander Grand pack at {}", pack.display())));
        }
        let mut bank = SamplerBank::new(RATE);
        let loaded = bank.load_pack(PIANO, &pack).and_then(|()| bank.preload_instrument(PIANO));
        // Every MIDI channel plays it (a pack loaded isn't the default by itself).
        bank.set_default_instrument(PIANO);
        match loaded {
            Ok(stats) => {
                tracing::info!(keyflow.piano = %pack.display(), loaded = stats.loaded, bytes = stats.bytes, "keyflow: the piano is in")
            }
            Err(why) => return said(Some(format!("The piano didn't load: {why}"))),
        }
        // The sampler takes it at its next block; busy only while banks are
        // still on their way back, which none are yet.
        if sampler.play(bank).is_err() {
            return said(Some("The piano didn't load: the sampler was busy".to_owned()));
        }
        // A silent device (no sound card) never drops the silence it set.
        let mut slot = silent.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_deref().is_some_and(|why| why.starts_with("The piano is loading")) {
            *slot = None;
        }
        drop(slot);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            sampler.collect();
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the piano's thread didn't start");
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

    fn set(&self, piano: f32) {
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

/// The processors and the buffers between them, run a block at a time.
struct Chain {
    transport: transport_engine::TransportProcessor,
    items: midi_item_player::MidiItemPlayerProcessor,
    sampler: sampler_engine::SamplerProcessor,
    /// The transport's outputs (its timeline, its declick).
    timeline: Vec<PortBuffer>,
    /// The item player's input (the timeline) and output (its MIDI).
    items_in: Vec<PortBuffer>,
    midi: Vec<PortBuffer>,
    /// The sampler's output (the piano, stereo).
    audio: Vec<PortBuffer>,
    /// The reference recordings, following the same timeline.
    references: audio_item_player::AudioItemPlayerProcessor,
    references_in: Vec<PortBuffer>,
    recorded: Vec<PortBuffer>,
    mix: Arc<Mix>,
}

impl Chain {
    fn new(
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
        }
    }

    /// One block into `left` and `right`. Real-time safe: the buffers are
    /// the chain's own, made before.
    fn process(&mut self, block: &Block, left: &mut [f32], right: &mut [f32]) {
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
        for (side, out) in [&mut *left, &mut *right].into_iter().enumerate() {
            out[..frames].fill(0.0);
            for (buffer, gain) in [(&self.audio, to_piano), (&self.recorded, to_reference)] {
                let Some(heard) = buffer.first().and_then(PortBuffer::get::<Audio>) else {
                    continue;
                };
                // A mono recording is heard on both sides.
                let channel = heard.channel(side.min(heard.channels().saturating_sub(1)));
                for (sample, from) in out[..frames].iter_mut().zip(channel) {
                    *sample += from * gain;
                }
            }
        }
    }
}

/// `references` decoded (each file once) on a thread of their own, then
/// played.
fn decode(
    references: Vec<Reference>,
    player: AudioItemPlayerController,
    decoded: Arc<Mutex<HashMap<PathBuf, Arc<Decoded>>>>,
    rate: SampleRate,
) {
    let spawned = std::thread::Builder::new()
        .name("keyflow-reference".into())
        .spawn(move || player.play(clips(references, &decoded, rate)));
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the reference's thread didn't start");
    }
}

/// The clips `references` play: each file decoded once (kept in
/// `decoded`), each item cut to its recording's own length. One that
/// doesn't decode is left out, and said.
fn clips(references: Vec<Reference>, decoded: &Mutex<HashMap<PathBuf, Arc<Decoded>>>, rate: SampleRate) -> Vec<audio_item_player::Clip> {
    references
        .into_iter()
        .filter_map(|reference| {
            let known = decoded.lock().unwrap_or_else(PoisonError::into_inner).get(&reference.file).cloned();
            let media = match known {
                Some(media) => media,
                None => {
                    let loaded = audio_files::load_planar_f32(&reference.file, Some(RATE), audio_files::ResampleQuality::default());
                    let loaded = match loaded {
                        Ok(loaded) => loaded,
                        Err(why) => {
                            tracing::warn!(keyflow.reference = %reference.file.display(), %why, "keyflow: a reference recording didn't decode");
                            return None;
                        }
                    };
                    let media = Arc::new(Decoded::new(loaded.sample_rate, RATE, loaded.channels));
                    decoded.lock().unwrap_or_else(PoisonError::into_inner).insert(reference.file.clone(), media.clone());
                    media
                }
            };
            let seconds = media.frames() as f64 / f64::from(RATE);
            let item = item::Item { length: reference.item.length.min((seconds - reference.item.offset).max(0.0)), ..reference.item };
            audio_item_player::clip(&item, rate, |_| Some(media.clone()))
        })
        .collect()
}

/// The default sound card, running `chain`; the chain back with why, when
/// none opens.
fn open(chain: Chain, rate: SampleRate) -> Result<SoundCard, (String, Box<Chain>)> {
    let mut card = SoundCard::new();
    let config = Config {
        rate,
        block_frames: BLOCK,
        channels: 2,
        inputs: 0,
    };
    // The callback holds the chain, and gives it back when it's dropped: a
    // device that didn't open drops it at once.
    let (back, returned) = std::sync::mpsc::channel();
    let mut held = Held { chain: Some(chain), back };
    let opened = card.open(
        config,
        Box::new(move |block: &Block, _late: u64, _input: &AudioBuffer, out: &mut AudioBuffer| {
            let frames = block.frames as usize;
            let mut channels = out.channels_mut();
            let (Some(left), Some(right), Some(chain)) = (channels.next(), channels.next(), held.chain.as_mut()) else {
                return;
            };
            chain.process(block, &mut left[..frames], &mut right[..frames]);
        }),
    );
    match opened {
        Ok(()) => Ok(card),
        Err(why) => {
            drop(card);
            let chain = returned.recv().expect("the callback, dropped, gives the chain back");
            Err((why.to_string(), Box::new(chain)))
        }
    }
}

/// The chain in a device's callback, given back when the callback goes.
struct Held {
    chain: Option<Chain>,
    back: std::sync::mpsc::Sender<Chain>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(chain) = self.chain.take() {
            // Nobody waiting (the app closing): the chain goes with it.
            let _ = self.back.send(chain);
        }
    }
}

/// `chain` run on a thread of its own at the device's pace, its sound
/// dropped: playback with no sound card.
fn unheard(mut chain: Chain, rate: SampleRate) {
    let spawned = std::thread::Builder::new().name("keyflow-unheard".into()).spawn(move || {
        let started = std::time::Instant::now();
        let mut block = Block::new(0, BLOCK, rate);
        let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
        loop {
            chain.process(&block, &mut left, &mut right);
            block = block.next();
            // On the clock, not behind it: the next block's time from the start.
            let due = std::time::Duration::from_secs_f64(block.start as f64 / f64::from(RATE));
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the silent clock didn't start");
    }
}

impl Playback for Piano {
    fn follow(&self, heard: &Heard) {
        let timebases = Timebases::default();
        self.items.play(midi_item_player::schedule(
            &[&heard.item],
            &Song::new(&heard.tempo, &timebases),
            self.rate,
        ));
        let mut followed = self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        if *followed != heard.references {
            *followed = heard.references.clone();
            decode(heard.references.clone(), self.references.clone(), self.decoded.clone(), self.rate);
        }
    }

    fn mix(&self, piano: f32) {
        self.mix.set(piano);
    }

    fn play(&self, seconds: f64) {
        // Refused only for a seek past the timeline's range, which a bar's time isn't.
        let _ = self.transport.execute(TransportAction::Seek { seconds: seconds.max(0.0) });
        let _ = self.transport.execute(TransportAction::Play);
    }

    fn stop(&self) {
        // Stopping a stopped transport is refused: nothing to do either way.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    fn position(&self) -> Option<f64> {
        let state = self.transport.state();
        state.playing.then(|| {
            let Seconds(seconds) = self.rate.seconds(state.position_at(self.transport.now()));
            seconds
        })
    }

    fn silent(&self) -> Option<String> {
        self.silent.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[cfg(test)]
mod tests;
