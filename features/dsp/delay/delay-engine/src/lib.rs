//! The delay on the engine: `delay-dsp`'s [`DelayChain`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound), latency
//! none (the repeats are the effect; the dry sound is not delayed).
//!
//! A controller/processor pair. Its parameters are the `delay` contract's
//! (`delay::parameters()`: their ids, ranges and defaults; a parameter's
//! place there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as one value ([`Values`]) and publishes
//! it; the **processor** takes the newest at the start of a block and
//! writes it into the chain ([`sync`], the plug-in's `DelayStage::sync` at
//! `6985ad98f`), whose smoothers ramp what would zip.
//!
//! The **profile** picks both engines' style. Switching one builds new
//! engines, which allocates (`DelayEngine::set_style`), so the controller
//! builds the new chain on its side and hands it over whole; the processor
//! swaps it in at the next block and sends the old one back to be freed
//! there. Nothing else allocates (`tests/play.rs` measures every parameter
//! of every profile).
//!
//! The two character controls are held but reach nothing, as in the
//! plug-in: its `sync` never read them. The tone is the one place the
//! mapping differs from the plug-in's ([`tone_hz`]).
//!
//! **Tempo.** A synced time follows the transport: the processor takes the
//! transport's [`Timeline`] on its `timeline` input and plays each run of a
//! block at the tempo the run is at, the times re-resolved where the tempo
//! changes (on the frame it changes). With nothing on that input (run by
//! hand) there's no tempo, and a synced time plays its free time. The first
//! tempo heard starts the delay afresh at the synced time (nothing has
//! played yet in a graph: the timeline is there from the first block).

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use delay::{MAX_TIME_MS, MIN_TIME_MS, PARAMETER_COUNT, id};
use delay_dsp::DelayChain;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// How many chains may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(delay::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

impl Values {
    /// Parameter `id`'s value (stage 1's id).
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[delay::position(id).expect("a delay parameter")]
    }

    /// The profile these select.
    #[must_use]
    pub fn profile(&self) -> &'static delay::profiles::Profile {
        let profiles = delay::profiles::PROFILES;
        &profiles[(self.0[PROFILE].round().max(0.0) as usize).min(profiles.len() - 1)]
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `delay`'s tests fix.
const PROFILE: usize = 0;
const TIME_LEFT: usize = 1;
const TIME_RIGHT: usize = 2;
const TIME_SYNC: usize = 3;
const NOTE_LEFT: usize = 4;
const NOTE_RIGHT: usize = 5;
const LINK: usize = 6;
const FEEDBACK: usize = 7;
const TONE: usize = 8;
const DRIVE: usize = 9;
const WOW: usize = 10;
const FLUTTER: usize = 11;
const DUCK: usize = 12;
const MIX: usize = 13;
const CHARACTER_A: usize = 14;
const CHARACTER_B: usize = 15;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (PROFILE, id::PROFILE),
        (TIME_LEFT, id::TIME_LEFT),
        (TIME_RIGHT, id::TIME_RIGHT),
        (TIME_SYNC, id::TIME_SYNC),
        (NOTE_LEFT, id::NOTE_LEFT),
        (NOTE_RIGHT, id::NOTE_RIGHT),
        (LINK, id::LINK),
        (FEEDBACK, id::FEEDBACK),
        (TONE, id::TONE),
        (DRIVE, id::DRIVE),
        (WOW, id::WOW),
        (FLUTTER, id::FLUTTER),
        (DUCK, id::DUCK),
        (MIX, id::MIX),
        (CHARACTER_A, id::CHARACTER_A),
        (CHARACTER_B, id::CHARACTER_B),
    ]
}

/// A time in ms: `free_ms`, or (synced) note value `note` at `tempo` (bpm;
/// without one, the free time). Within the contract's range.
fn time_ms(sync: bool, free_ms: f64, note: f64, tempo: Option<f64>) -> f64 {
    SyncedTime {
        mode: if sync { TimeMode::Synced } else { TimeMode::Free },
        free_ms,
        division: MusicalTime::from_param(note.round() as i32),
    }
    .resolve_ms_clamped(tempo, MIN_TIME_MS, MAX_TIME_MS)
}

/// The feedback loop's high cut, Hz, for tone `tone` (0 to 1): 500 Hz to
/// 20 kHz, even in pitch (the chain's own high-cut range), so the middle is
/// about 3.2 kHz. The plug-in wrote the tone's 0 to 1 into the cut as hertz,
/// a cut under 1 Hz that left the first repeat and silenced every one after
/// (feedback did nothing); this is where it differs from the plug-in.
#[must_use]
pub fn tone_hz(tone: f64) -> f64 {
    const LOW_HZ: f64 = 500.0;
    const HIGH_HZ: f64 = 20_000.0;
    LOW_HZ * (HIGH_HZ / LOW_HZ).powf(tone.clamp(0.0, 1.0))
}

/// Write `values` into `chain`, all but the profile (which picks the
/// chain's engines), and re-tune it for `config`. Allocation-free once the
/// chain has been updated at `config`'s rate. The plug-in's
/// `DelayStage::sync`, with no tempo.
pub fn sync(chain: &mut DelayChain, values: &Values, config: AudioConfig) {
    sync_at(chain, values, config, None);
}

/// [`sync`], a synced time at `tempo` (bpm).
pub fn sync_at(chain: &mut DelayChain, values: &Values, config: AudioConfig, tempo: Option<f64>) {
    let v = &values.0;
    let sync = v[TIME_SYNC] >= 0.5;
    let left = time_ms(sync, v[TIME_LEFT], v[NOTE_LEFT], tempo);
    // Link mirrors the left time onto the right, note value included.
    let right = if v[LINK] >= 0.5 {
        left
    } else {
        time_ms(sync, v[TIME_RIGHT], v[NOTE_RIGHT], tempo)
    };
    for (engine, time) in [(&mut chain.delay_l, left), (&mut chain.delay_r, right)] {
        engine.time_ms = time;
        engine.feedback = v[FEEDBACK];
        // Tone is the feedback loop's high cut.
        engine.hicut_freq = tone_hz(v[TONE]);
        engine.drive = v[DRIVE];
        // Wobble: the rates stay at the engine's own.
        engine.wow_depth = v[WOW];
        engine.flutter_depth = v[FLUTTER];
    }
    // The amount doubles as the switch (0 is off).
    chain.ducking_enabled = v[DUCK] > 0.001;
    chain.ducker.amount = v[DUCK];
    chain.ducker.threshold = 0.1;
    chain.mix = v[MIX];
    chain.update(config);
}

/// The chain `values` select, for `config`: how the controller makes one,
/// and how a test makes the same one to call directly.
#[must_use]
pub fn chain(values: &Values, config: AudioConfig) -> DelayChain {
    let mut chain = DelayChain::new();
    chain.set_style(values.profile().style);
    sync(&mut chain, values, config);
    // Reset before the last update: a reset parks the tape's motor, which
    // only an update starts again (`delay-dsp`'s `reset_must_precede_update`).
    chain.reset();
    chain.update(config);
    chain
}

/// The configuration a delay at `rate` for blocks of `max_frames` runs at.
#[must_use]
pub fn config(rate: SampleRate, max_frames: u32) -> AudioConfig {
    AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    }
}

/// Whether going from `before` to `after` needs a new chain, built on the
/// control side: another profile (its engines are built anew, which
/// allocates). A new chain starts with no repeats, as the plug-in's
/// engines did on a profile change.
#[must_use]
pub fn rebuilds(before: &Values, after: &Values) -> bool {
    before.profile() != after.profile()
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DelayError {
    #[error("the delay has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("too many new chains are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for DelayError {
    fn from(_: Busy) -> DelayError {
        DelayError::Busy
    }
}

/// The delay.
#[architect::processor(name = "delay")]
pub struct Delay {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Chains to play from the next block on (a new profile), with the
    /// values each was made with.
    #[command(capacity = 4)]
    chains: (Box<DelayChain>, Values),
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// What new chains are made for.
    #[control]
    format: AudioConfig,
    /// Replaced chains, back to the control side to be freed.
    returns: GiveBack<Box<DelayChain>>,
    #[control]
    collector: Collector<Box<DelayChain>>,
    chain: Box<DelayChain>,
    config: AudioConfig,
    /// The values playing, and the tempo they're resolved at (`None`
    /// until the transport is heard).
    playing: Values,
    tempo: Option<f64>,
    /// Where the transport is, carried from block to block, and one
    /// block's runs of it.
    follow: Follow,
    runs: Vec<Run>,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
}

/// The most runs of the timeline one block is played in; more (a loop
/// going round over and over in one block) play at the last one's tempo.
const RUNS: usize = 64;

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

impl Delay {
    /// A delay at `rate`, for blocks of up to `max_frames`, its parameters
    /// at their defaults (the contract's: digital).
    #[must_use]
    pub fn new(rate: SampleRate, max_frames: u32) -> (DelayController, DelayProcessor) {
        Delay::with_values(Values::default(), rate, max_frames)
    }

    /// A delay with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (DelayController, DelayProcessor) {
        let config = config(rate, max_frames);
        Delay::assemble(values, Box::new(chain(&values, config)), config)
    }

    /// A delay playing `chain` as it's set up: how delay-dsp's reference
    /// renders run through the engine. Its controller holds the defaults;
    /// the first value set through it writes them all into the chain.
    #[must_use]
    pub fn with_chain(chain: DelayChain, rate: SampleRate, max_frames: u32) -> (DelayController, DelayProcessor) {
        Delay::assemble(Values::default(), Box::new(chain), config(rate, max_frames))
    }

    fn assemble(values: Values, chain: Box<DelayChain>, config: AudioConfig) -> (DelayController, DelayProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let frames = config.max_buffer_size;
        // The chain is made already: nothing is published until a value is set.
        Delay::pair(
            (values, delay::parameters()),
            config,
            returns,
            collector,
            chain,
            config,
            values,
            None,
            Follow::default(),
            Vec::with_capacity(RUNS),
            vec![0.0; frames],
            vec![0.0; frames],
        )
    }
}

impl DelayController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`DelayError::NoSuchParameter`] for an id the contract doesn't have;
    /// [`DelayError::Busy`] when a new profile's chain can't be sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), DelayError> {
        let mut values = self.held.lock().0;
        let at = self.place(id)?;
        values.0[at] = self.held.lock().1[at].plain(value);
        self.apply(values)
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), DelayError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(DelayError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means, so a value taken
    /// off the slot goes back to the contract's default. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    ///
    /// # Errors
    ///
    /// [`DelayError::Busy`] when a new profile's chain can't be sent yet.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), DelayError> {
        let mut all = Values::default();
        {
            let held = self.held.lock();
            for (index, value) in values {
                if let Some(parameter) = held.1.get(index as usize) {
                    all.0[index as usize] = parameter.plain(value);
                }
            }
        }
        self.apply(all)
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Free the chains that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }

    fn place(&self, id: &ParameterId) -> Result<usize, DelayError> {
        self.held
            .lock()
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| DelayError::NoSuchParameter { id: id.clone() })
    }

    /// Take `values`: a new chain first where they need one ([`rebuilds`]).
    fn apply(&self, values: Values) -> Result<(), DelayError> {
        let before = self.held.lock().0;
        if values == before {
            return Ok(());
        }
        if rebuilds(&before, &values) {
            let config = *self.format.lock();
            let mut collector = self.collector.lock();
            collector.reserve()?;
            // `reserve` keeps the chains in flight within the queue's capacity.
            let _ = self.send_chains((Box::new(chain(&values, config)), values));
        }
        self.held.lock().0 = values;
        self.set_values(values);
        Ok(())
    }
}

impl Processor for DelayProcessor {
    fn name(&self) -> &'static str {
        "delay"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut arrived = false;
        while let Some((chain, values)) = self.chains.pop() {
            let replaced = core::mem::replace(&mut self.chain, chain);
            self.returns.give(replaced);
            self.playing = values;
            arrived = true;
        }
        if self.values.updated() || arrived {
            let values = *self.values.read();
            // A chain is made with its values (and no tempo): write them in
            // again only if they've moved since, or to resolve them at the
            // tempo. Values for another profile wait for their chain: the
            // controller sends it before it publishes them, but it can
            // publish them after this block took its chains, and writing
            // them into this one would rebuild it here, which allocates.
            if !rebuilds(&self.playing, &values) {
                if !(arrived && values == self.playing) || self.tempo.is_some() {
                    sync_at(&mut self.chain, &values, self.config, self.tempo);
                }
                self.playing = values;
            }
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(*from);
            }
        }
        // The block in runs of the timeline, each at its tempo.
        self.runs.clear();
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        let mut at = 0;
        for k in 0..self.runs.len() {
            let run = self.runs[k];
            let end = if k + 1 == self.runs.len() {
                frames
            } else {
                (run.offset + run.frames) as usize
            };
            if self.tempo != Some(run.bpm) {
                let first = self.tempo.is_none();
                self.tempo = Some(run.bpm);
                if first {
                    // The first tempo heard is where playing starts: begin at
                    // the synced time, not gliding to it from the free one
                    // (the plug-in knew the host's tempo before it played).
                    self.chain.reset();
                }
                sync_at(&mut self.chain, &self.playing, self.config, self.tempo);
            }
            let from = (run.offset as usize).max(at).min(frames);
            let end = end.max(from).min(frames);
            if from > at {
                self.chain.process(&mut self.left[at..from], &mut self.right[at..from]);
            }
            self.chain.process(&mut self.left[from..end], &mut self.right[from..end]);
            at = end;
        }
        if at < frames {
            self.chain.process(&mut self.left[at..frames], &mut self.right[at..frames]);
        }
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32;
                }
            }
        }
    }
}
