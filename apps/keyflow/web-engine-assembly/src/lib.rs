//! Keyflow's sound in a browser: the chart on a piano, and the song's
//! recording along with it, run in an AudioWorklet.
//!
//! It is the desktop's sound ([`chain`]: the transport, the chart's MIDI
//! to the frame, the sampler's piano, the bass and drums, the recordings, the count-in's click,
//! mixed by [`Mix`]),
//! the same source file, so what plays in a browser is what plays on a
//! desktop. What differs is where things come from:
//!
//! - **One thread.** The worklet calls [`KeyflowEngine::render`] for each
//!   128-frame quantum; the control side (following a chart, a transport
//!   action) runs between blocks on the same thread. `architect`'s state
//!   pump needs a thread `wasm32` hasn't; `web/engine/build.sh` builds
//!   against the copy of `architect` that does without.
//! - **The piano is bytes the page fetched** ([`KeyflowEngine::install_piano`]):
//!   the Salamander Grand `.signalpack`, a static file beside the app, put in
//!   the sampler's in-memory registry (`sampler_dsp::pack_registry`, the
//!   browser seam it was made with) and decoded at once.
//! - **A recording is samples the page decoded** (the browser's own
//!   `decodeAudioData`, so an mp3, an m4a or a FLAC plays as a WAV does, at
//!   the context's rate), landed a piece at a time
//!   ([`KeyflowEngine::media_begin`], [`media_write`](KeyflowEngine::media_write),
//!   [`media_end`](KeyflowEngine::media_end)) and then played from memory as
//!   the desktop plays a decoded file: nothing in `process` waits for the
//!   page, so the page's main thread can be busy (engraving 150 bars) and
//!   the sound goes on.
//!
//! The worklet drives it through [`abi`] (plain exported functions over the
//! module's memory: no bindings, so the worklet's scope needs nothing but
//! `WebAssembly`). Natively it is the same code, which is how its tests run.

#[cfg(target_arch = "wasm32")]
mod abi;
#[path = "../../desktop-assembly/src/chain.rs"]
mod chain;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use audio_item_player::{AudioItemPlayer, AudioItemPlayerController};
use chain::{Chain, MAX_FRAMES, PIANO, Peaks};
use item::Song;
use keyflow_playback::{Follow, Recording};
use media::Decoded;
use midi_item_player::{MidiItemPlayer, MidiItemPlayerController};
use sampler_bank::SamplerBank;
use sampler_engine::{Sampler, SamplerController};
use time::{Block, SampleRate, Seconds};
use timebase::Timebases;
use transport::{TransportAction, TransportState};
use transport_engine::TransportController;

pub use chain::Mix;

/// Where the piano's bytes are put in the sampler's registry.
const PACK_KEY: &str = "keyflow-piano";

/// The piano's keys, and the velocities to try on each: a pack's layers sit
/// between them, so a step of 8 reaches every layer.
const KEYS: std::ops::RangeInclusive<u8> = 21..=108;
const VELOCITY_STEP: usize = 8;

/// Decode every sample a key of the piano can sound, so none is left to a
/// decoder that isn't here. Bytes of sound held.
fn warm(bank: &mut SamplerBank) -> usize {
    let mut bytes = 0;
    for note in KEYS {
        for velocity in (1..=127u8).step_by(VELOCITY_STEP) {
            bytes += bank.warm_note_samples(PIANO, note, velocity).bytes;
        }
        bytes += bank.warm_note_samples(PIANO, note, 127).bytes;
    }
    bytes
}

/// Why the engine refused something the page asked.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refused {
    #[error("not a rate: {0}")]
    Rate(#[from] time::TimeError),
    #[error("the piano didn't load: {why}")]
    Piano { why: String },
    #[error("not a chart to follow: {why}")]
    Unreadable { why: String },
    #[error("a recording's samples came out of order: {why}")]
    Media { why: &'static str },
}

/// Whether the piano is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PianoIs {
    /// Not handed over yet.
    Waiting,
    Loaded,
    Failed,
}

/// Where the engine is, for the page to show. Plain numbers, so the worklet
/// writes them without allocating and the page reads them from memory.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Report {
    /// Where the playhead is, seconds on the song's timeline.
    pub seconds: f64,
    pub playing: bool,
    /// Frames rendered.
    pub frames: u64,
    /// The loudest sample each was heard at since the last report.
    pub peaks: Peaks,
    pub piano: u8,
    /// Recordings held, decoded.
    pub recordings: usize,
}

impl Report {
    /// The numbers a worklet writes: `[seconds, playing, frames, piano
    /// peak, recording peak, piano state, recordings, click peak, bass and
    /// drums peak]`.
    #[must_use]
    pub fn numbers(&self) -> [f64; 9] {
        [
            self.seconds,
            f64::from(u8::from(self.playing)),
            self.frames as f64,
            f64::from(self.peaks.piano),
            f64::from(self.peaks.reference),
            f64::from(self.piano),
            self.recordings as f64,
            f64::from(self.peaks.click),
            f64::from(self.peaks.band),
        ]
    }
}

/// A recording being landed.
struct Landing {
    id: String,
    channels: Vec<Vec<f32>>,
}

/// The engine. See the crate's notes.
pub struct KeyflowEngine {
    rate: SampleRate,
    chain: Chain,
    transport: TransportController,
    items: MidiItemPlayerController,
    band: MidiItemPlayerController,
    sampler: SamplerController,
    references: AudioItemPlayerController,
    metronome: metronome::MetronomeController,
    mix: Arc<Mix>,
    /// The recordings landed, by the page's id for them.
    media: HashMap<String, Arc<Decoded>>,
    landing: Option<Landing>,
    /// What was last followed: a recording is put on the timeline again only
    /// when these (or what they play) change, not at every edit.
    followed: Option<Follow>,
    played: Vec<Recording>,
    piano: PianoIs,
    piano_bytes: usize,
    clock: u64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl KeyflowEngine {
    /// An engine at `rate` Hz, stopped at 0, the piano not in yet.
    ///
    /// # Errors
    ///
    /// A rate of 0.
    pub fn new(rate: u32) -> Result<KeyflowEngine, Refused> {
        let rate = SampleRate::new(rate)?;
        let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
        let (items, items_processor) = MidiItemPlayer::pair();
        let (sampler, sampler_processor) = Sampler::new(MAX_FRAMES);
        let (references, references_processor) = AudioItemPlayer::pair();
        let (metronome, metronome_processor) = chain::click(rate);
        let (band, band_processors) = chain::band(rate);
        let mix = Arc::new(Mix::default());
        let chain = Chain::new(
            transport_processor,
            items_processor,
            sampler_processor,
            band_processors,
            references_processor,
            metronome_processor,
            mix.clone(),
        );
        Ok(KeyflowEngine {
            rate,
            chain,
            transport,
            items,
            band,
            sampler,
            references,
            metronome,
            mix,
            media: HashMap::new(),
            landing: None,
            followed: None,
            played: Vec::new(),
            piano: PianoIs::Waiting,
            piano_bytes: 0,
            clock: 0,
            left: vec![0.0; MAX_FRAMES as usize],
            right: vec![0.0; MAX_FRAMES as usize],
        })
    }

    /// The piano: a `.signalpack`'s bytes, decoded now and handed to the
    /// sampler at its next block.
    ///
    /// # Errors
    ///
    /// The bytes aren't a pack, or its samples don't decode.
    pub fn install_piano(&mut self, pack: Vec<u8>) -> Result<(), Refused> {
        let failed = |why: String| Refused::Piano { why };
        let installed = sampler_dsp::pack_registry::install(PACK_KEY, pack).map_err(|why| failed(why.to_string()));
        let loaded = installed.and_then(|()| {
            let mut bank = SamplerBank::new(self.rate.hz());
            bank.load_pack(PIANO, Path::new(PACK_KEY)).map_err(|why| failed(why.to_string()))?;
            let preloaded = bank.preload_instrument(PIANO).map_err(|why| failed(why.to_string()))?;
            // In a browser `preload_instrument` takes a few zones only (the page's
            // decoder workers do the rest, in Studio); here no worker is, so every
            // key's samples are decoded now, whole, where the worklet reads them.
            self.piano_bytes = preloaded.bytes + warm(&mut bank);
            // Every MIDI channel plays it (a pack loaded isn't the default by itself).
            bank.set_default_instrument(PIANO);
            self.sampler.play(bank).map_err(|_busy| failed("the sampler was busy".to_owned()))
        });
        self.piano = if loaded.is_ok() { PianoIs::Loaded } else { PianoIs::Failed };
        loaded
    }

    /// How much decoded sound the piano holds, bytes (what the page's memory pays for it).
    #[must_use]
    pub fn piano_bytes(&self) -> usize {
        self.piano_bytes
    }

    /// Play `follow` from now on (the chart changed): the notes under the
    /// playhead carry on. The media it names that hasn't landed yet, which
    /// the page is to decode and hand over; what has is played already. A
    /// recording it doesn't name is let go: decoded, one is a hundred
    /// megabytes, and a page is left open over many songs.
    pub fn follow(&mut self, follow: Follow) -> Vec<String> {
        let timebases = Timebases::default();
        self.items.play(midi_item_player::schedule(
            &[&follow.item],
            &Song::new(&follow.tempo, &timebases),
            self.rate,
        ));
        chain::play_along(&self.band, follow.band.as_ref(), &follow.tempo, self.rate);
        chain::count_in(&self.metronome, &follow.tempo, follow.count_in);
        if follow.click {
            self.metronome.only_between(None);
        }
        chain::go_round(&self.transport, follow.looped);
        let named: HashSet<&str> = follow.media().into_iter().collect();
        self.media.retain(|id, _| named.contains(id.as_str()));
        self.followed = Some(follow);
        self.put_recordings_on_the_timeline();
        self.missing()
    }

    /// [`follow`](Self::follow), from its JSON.
    ///
    /// # Errors
    ///
    /// Not a [`Follow`].
    pub fn follow_json(&mut self, json: &str) -> Result<Vec<String>, Refused> {
        let follow = serde_json::from_str(json).map_err(|why| Refused::Unreadable { why: why.to_string() })?;
        Ok(self.follow(follow))
    }

    /// The recordings the followed chart plays that haven't landed.
    fn missing(&self) -> Vec<String> {
        let Some(followed) = &self.followed else { return Vec::new() };
        followed
            .media()
            .into_iter()
            .filter(|id| !self.media.contains_key(*id))
            .map(str::to_owned)
            .collect()
    }

    /// Every recording of the followed chart that has landed, on the
    /// timeline (and none that went).
    fn put_recordings_on_the_timeline(&mut self) {
        let Some(followed) = &self.followed else { return };
        let held: Vec<Recording> = followed
            .references
            .iter()
            .filter(|recording| self.media.contains_key(&recording.media))
            .cloned()
            .collect();
        if held == self.played {
            return;
        }
        let clips = held
            .iter()
            .filter_map(|recording| chain::clip_of(&recording.item, self.media.get(&recording.media)?, self.rate));
        self.references.play(clips);
        self.played = held;
    }

    /// A recording `id` of `channels` channels and `frames` frames is
    /// about to land, at the engine's rate.
    pub fn media_begin(&mut self, id: String, channels: usize, frames: usize) {
        self.landing = Some(Landing {
            id,
            channels: vec![vec![0.0; frames]; channels.max(1)],
        });
    }

    /// `samples` of `channel`, from frame `at`.
    ///
    /// # Errors
    ///
    /// No recording begun, or the piece doesn't fit it.
    pub fn media_write(&mut self, channel: usize, at: usize, samples: &[f32]) -> Result<(), Refused> {
        let landing = self.landing.as_mut().ok_or(Refused::Media { why: "none begun" })?;
        let into = landing
            .channels
            .get_mut(channel)
            .and_then(|channel| channel.get_mut(at..at + samples.len()))
            .ok_or(Refused::Media { why: "it doesn't fit" })?;
        into.copy_from_slice(samples);
        Ok(())
    }

    /// The recording is all here: played where the chart says, or let go
    /// where another chart was followed while it landed.
    ///
    /// # Errors
    ///
    /// No recording begun.
    pub fn media_end(&mut self) -> Result<(), Refused> {
        let Landing { id, channels } = self.landing.take().ok_or(Refused::Media { why: "none begun" })?;
        if self
            .followed
            .as_ref()
            .is_some_and(|followed| !followed.media().contains(&id.as_str()))
        {
            return Ok(());
        }
        self.media
            .insert(id, Arc::new(Decoded::new(self.rate.hz(), self.rate.hz(), channels)));
        self.put_recordings_on_the_timeline();
        Ok(())
    }

    /// Play from `seconds` on the song's timeline.
    pub fn play(&self, seconds: f64) {
        // Refused only for a seek past the timeline's range, which a bar's time isn't.
        let _ = self.transport.execute(TransportAction::Seek { seconds: seconds.max(0.0) });
        let _ = self.transport.execute(TransportAction::Play);
    }

    pub fn stop(&self) {
        // Stopping a stopped transport is refused: nothing to do either way.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    /// The mix between the piano and the recording: 0 the recording alone,
    /// 1 the piano alone, both full in the middle.
    pub fn mix(&self, piano: f32) {
        self.mix.set(piano);
    }

    /// Render the next `frames` frames (at most [`MAX_FRAMES`]), left in
    /// [`left`](Self::left) and [`right`](Self::right).
    pub fn render(&mut self, frames: u32) {
        let frames = frames.min(MAX_FRAMES);
        let block = Block::new(self.clock, frames, self.rate);
        let at = frames as usize;
        self.chain.process(&block, &mut self.left[..at], &mut self.right[..at]);
        self.clock += u64::from(frames);
        // What the real-time side handed back (finished voices, old
        // schedules), freed here between blocks.
        self.sampler.collect();
    }

    pub fn left(&self) -> &[f32] {
        &self.left
    }

    pub fn right(&self) -> &[f32] {
        &self.right
    }

    /// Render `frames` frames from the engine's clock on, interleaved, in
    /// blocks of `block` (as the worklet would, 128).
    pub fn render_interleaved(&mut self, frames: u64, block: u32) -> Vec<f32> {
        let mut samples = Vec::with_capacity(frames as usize * 2);
        let mut left = frames;
        while left > 0 {
            let n = block.min(u32::try_from(left).unwrap_or(u32::MAX));
            self.render(n);
            for k in 0..n as usize {
                samples.push(self.left[k]);
                samples.push(self.right[k]);
            }
            left -= u64::from(n);
        }
        samples
    }

    /// Where the engine is now; the peaks start again.
    pub fn report(&mut self) -> Report {
        let state = self.transport.state();
        let Seconds(seconds) = self.rate.seconds(state.position_at(self.transport.now()));
        Report {
            seconds,
            playing: state.playing,
            frames: self.clock,
            peaks: self.chain.take_peaks(),
            piano: match self.piano {
                PianoIs::Waiting => 0,
                PianoIs::Loaded => 1,
                PianoIs::Failed => 2,
            },
            recordings: self.media.len(),
        }
    }
}

#[cfg(test)]
mod tests;
