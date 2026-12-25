//! Keyflow's sound in a browser: the chart on a piano, and the song's
//! recording along with it, run in an AudioWorklet.
//!
//! It is the desktop's sound ([`chain`]: the transport, the chart's MIDI
//! to the frame, the sampler's piano, the recordings, the count-in's click,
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
mod chain;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use audio_item_player::{AudioItemPlayer, AudioItemPlayerController};
use chain::{Chain, MAX_FRAMES, PIANO, Peaks, STRUCK_VELOCITY, Strikes};
use item::Song;
use keyflow_playback::{Follow, Recording};
use media::Decoded;
use midi_item_player::{MidiItemPlayer, MidiItemPlayerController, Schedule};
use sampler_bank::SamplerBank;
use sampler_dsp::engine::{InSteps, NoteSamples};
use sampler_engine::{Sampler, SamplerController};
use time::{Block, SampleRate, Seconds};
use timebase::Timebases;
use transport::{TransportAction, TransportState};
use transport_engine::TransportController;

pub use chain::Mix;

/// Where the piano's bytes are put in the sampler's registry.
const PACK_KEY: &str = "keyflow-piano";

/// The keys charts and chords sound, held at the loudness of music with no
/// dynamic written once the chart's own notes are: what is struck, or added
/// while it plays, is then there already.
const OFTEN: std::ops::RangeInclusive<u8> = 36..=84;

/// The most the piano may hold decoded, over many songs: past it, what the
/// chart followed doesn't play is let go.
const MOST_HELD: usize = 60_000_000;

/// How long a struck note may ring before anything is decoded again, seconds:
/// decoding holds the worklet's thread.
const RINGS_FOR: u64 = 2;

/// How much of a sample is decoded with each block while the chart plays.
/// Whole, one takes longer than a render quantum lasts.
const PACKETS_A_BLOCK: usize = 4;

/// What was followed while the chart plays and needs samples that aren't in:
/// it takes over once they are, and what was followed before plays on till then.
struct Coming {
    schedule: Schedule,
    follow: Follow,
    /// The notes still to be looked at.
    left: Vec<(u8, u8)>,
    decoding: Option<InSteps>,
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
    /// peak, recording peak, piano state, recordings, click peak]`.
    #[must_use]
    pub fn numbers(&self) -> [f64; 8] {
        [
            self.seconds,
            f64::from(u8::from(self.playing)),
            self.frames as f64,
            f64::from(self.peaks.piano),
            f64::from(self.peaks.reference),
            f64::from(self.piano),
            self.recordings as f64,
            f64::from(self.peaks.click),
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
    sampler: SamplerController,
    references: AudioItemPlayerController,
    metronome: metronome::MetronomeController,
    mix: Arc<Mix>,
    strikes: Arc<Strikes>,
    /// The recordings landed, by the page's id for them.
    media: HashMap<String, Arc<Decoded>>,
    landing: Option<Landing>,
    /// What was last followed: a recording is put on the timeline again only
    /// when these (or what they play) change, not at every edit.
    followed: Option<Follow>,
    played: Vec<Recording>,
    piano: PianoIs,
    /// The piano's samples, decoded as notes are known.
    samples: Option<NoteSamples>,
    /// The notes the followed chart plays, each a key and a velocity.
    notes: BTreeSet<(u8, u8)>,
    coming: Option<Coming>,
    /// The keys of [`OFTEN`] still to be looked at.
    often: std::ops::RangeInclusive<u8>,
    decoded: usize,
    /// The frame from which what was struck last has rung out.
    quiet_from: u64,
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
        let mix = Arc::new(Mix::default());
        let chain = Chain::new(
            transport_processor,
            items_processor,
            sampler_processor,
            references_processor,
            metronome_processor,
            mix.clone(),
        );
        Ok(KeyflowEngine {
            rate,
            strikes: chain.strikes(),
            chain,
            transport,
            items,
            sampler,
            references,
            metronome,
            mix,
            media: HashMap::new(),
            landing: None,
            followed: None,
            played: Vec::new(),
            piano: PianoIs::Waiting,
            samples: None,
            notes: BTreeSet::new(),
            coming: None,
            often: OFTEN,
            decoded: 0,
            quiet_from: 0,
            clock: 0,
            left: vec![0.0; MAX_FRAMES as usize],
            right: vec![0.0; MAX_FRAMES as usize],
        })
    }

    /// The piano: a `.signalpack`'s bytes, handed to the sampler at its next
    /// block. They stay compressed, 14 MB; decoded whole they are 300, which
    /// closes the page on a phone, so only the samples the chart's notes play
    /// are, as they come ([`follow`](Self::follow), [`strike`](Self::strike),
    /// [`decode_ahead`](Self::decode_ahead)).
    ///
    /// # Errors
    ///
    /// The bytes aren't a pack.
    pub fn install_piano(&mut self, pack: Vec<u8>) -> Result<(), Refused> {
        let failed = |why: String| Refused::Piano { why };
        let installed = sampler_dsp::pack_registry::install(PACK_KEY, pack).map_err(|why| failed(why.to_string()));
        let loaded = installed.and_then(|()| {
            let mut bank = SamplerBank::new(self.rate.hz());
            bank.open_pack(PIANO, Path::new(PACK_KEY)).map_err(|why| failed(why.to_string()))?;
            // Every MIDI channel plays it (a pack loaded isn't the default by itself).
            bank.set_default_instrument(PIANO);
            self.samples = Some(
                bank.note_samples(PIANO)
                    .ok_or_else(|| failed("its keys name no samples".to_owned()))?,
            );
            self.often = OFTEN;
            self.sampler.play(bank).map_err(|_busy| failed("the sampler was busy".to_owned()))
        });
        self.piano = if loaded.is_ok() { PianoIs::Loaded } else { PianoIs::Failed };
        self.decode_the_charts_notes();
        loaded
    }

    /// The piano as a computer holds it, decoded whole: what another engine's
    /// sound is compared with, the browser's 16 bits out of it.
    ///
    /// # Errors
    ///
    /// The pack isn't one.
    pub fn install_whole_piano(&mut self, pack: &Path) -> Result<(), Refused> {
        let failed = |why: String| Refused::Piano { why };
        let mut bank = SamplerBank::new(self.rate.hz());
        bank.open_pack(PIANO, pack).map_err(|why| failed(why.to_string()))?;
        bank.set_default_instrument(PIANO);
        bank.preload_instrument(PIANO).map_err(|why| failed(why.to_string()))?;
        self.sampler.play(bank).map_err(|_busy| failed("the sampler was busy".to_owned()))
    }

    /// How much decoded sound the piano holds, bytes.
    #[must_use]
    pub fn piano_bytes(&self) -> usize {
        self.samples.as_ref().map_or(0, NoteSamples::bytes)
    }

    /// How many samples the last [`follow`](Self::follow) or
    /// [`install_piano`](Self::install_piano) decoded: the thread was held
    /// some milliseconds for each.
    #[must_use]
    pub fn decoded(&self) -> usize {
        self.decoded
    }

    /// Every sample the followed chart's notes play, decoded.
    fn decode_the_charts_notes(&mut self) {
        let Some(samples) = &self.samples else { return };
        self.decoded = self.notes.iter().map(|&(note, velocity)| samples.warm(note, velocity).loaded).sum();
        self.let_go();
    }

    /// Past [`MOST_HELD`], only what the followed chart plays is kept.
    fn let_go(&mut self) {
        let Some(samples) = &self.samples else { return };
        if samples.bytes() > MOST_HELD {
            samples.keep_only(self.notes.iter().copied());
            self.often = OFTEN;
        }
    }

    /// One more sample of the keys often played decoded, while nothing sounds
    /// that it could hold up. Whether there may be more to do.
    pub fn decode_ahead(&mut self) -> bool {
        if self.transport.state().playing {
            // Stopped, its last notes are let ring out too.
            self.quiet_from = self.clock + RINGS_FOR * u64::from(self.rate.hz());
            return true;
        }
        if self.clock < self.quiet_from || self.coming.is_some() {
            return true;
        }
        let Some(samples) = &self.samples else { return true };
        if self.followed.is_none() || samples.bytes() > MOST_HELD {
            return false;
        }
        self.often.any(|note| samples.warm(note, STRUCK_VELOCITY).loaded > 0)
    }

    /// Play `follow` from now on (the chart changed): the notes under the
    /// playhead carry on. The media it names that hasn't landed yet, which
    /// the page is to decode and hand over; what has is played already. A
    /// recording it doesn't name is let go: decoded, one is a hundred
    /// megabytes, and a page is left open over many songs.
    ///
    /// While it plays, one that needs samples not in yet is heard once they
    /// are, a second or so on: decoded here, they would hold the sound up.
    pub fn follow(&mut self, follow: Follow) -> Vec<String> {
        let timebases = Timebases::default();
        let schedule = midi_item_player::schedule(&[&follow.item], &Song::new(&follow.tempo, &timebases), self.rate);
        self.notes = schedule.notes.iter().map(|note| (note.pitch, note.velocity)).collect();
        // Before they are played: a note whose sample isn't in is silent.
        self.coming = None;
        let wanting = self.transport.state().playing && self.wants_samples();
        if wanting {
            self.decoded = 0;
            self.coming = Some(Coming {
                schedule,
                follow: follow.clone(),
                left: self.notes.iter().copied().collect(),
                decoding: None,
            });
        } else {
            self.decode_the_charts_notes();
            self.take_over(schedule, &follow);
        }
        let named: HashSet<&str> = follow.media().into_iter().collect();
        self.media.retain(|id, _| named.contains(id.as_str()));
        self.followed = Some(follow);
        self.put_recordings_on_the_timeline();
        self.missing()
    }

    /// Whether a note of the followed chart has a sample that isn't in.
    fn wants_samples(&self) -> bool {
        let samples = self.samples.as_ref();
        samples.is_some_and(|samples| {
            self.notes
                .iter()
                .any(|&(note, velocity)| !samples.in_steps(note, velocity).is_empty())
        })
    }

    /// `schedule` played from now on, with the click and the loop of `follow`,
    /// which it is of.
    fn take_over(&mut self, schedule: Schedule, follow: &Follow) {
        self.items.play(schedule);
        chain::count_in(&self.metronome, &follow.tempo, follow.count_in);
        if follow.click {
            self.metronome.only_between(None);
        }
        chain::go_round(&self.transport, follow.looped);
    }

    /// A little more of what is coming decoded; with all of it in, it takes over.
    fn bring_nearer(&mut self) {
        let (Some(coming), Some(samples)) = (&mut self.coming, &self.samples) else {
            return;
        };
        if let Some(decoding) = &mut coming.decoding {
            // One that doesn't decode is silent, as it would be stopped.
            if decoding.step(PACKETS_A_BLOCK).unwrap_or(true) {
                coming.decoding = None;
            }
            return;
        }
        while let Some((note, velocity)) = coming.left.pop() {
            // The piano has one sample a key and loudness.
            coming.decoding = samples.in_steps(note, velocity).pop();
            if coming.decoding.is_some() {
                return;
            }
        }
        if let Some(Coming { schedule, follow, .. }) = self.coming.take() {
            self.take_over(schedule, &follow);
            self.let_go();
        }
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

    /// `pitches` heard for a moment, beside the chart; nothing comes of it
    /// while the chart plays.
    pub fn strike(&mut self, pitches: &[u8]) {
        if self.transport.state().playing {
            return;
        }
        if let Some(samples) = &self.samples {
            for pitch in pitches {
                let _ = samples.warm(*pitch, STRUCK_VELOCITY);
            }
        }
        self.quiet_from = self.clock + RINGS_FOR * u64::from(self.rate.hz());
        self.strikes.strike(pitches);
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
        self.bring_nearer();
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
