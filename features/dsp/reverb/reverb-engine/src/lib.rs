//! The reverb on the engine: `reverb-dsp`'s [`ReverbChain`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound), latency
//! none (its pre-delay is part of its sound, not a delay to compensate).
//!
//! A controller/processor pair. Its parameters are the `reverb` contract's
//! (`reverb::parameters()`: their ids, ranges and defaults; a parameter's
//! place there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as one value ([`Values`]) and publishes
//! it; the **processor** takes the newest at the start of a block and
//! writes it into the chain ([`sync`], the plug-in's `sync_chain` at
//! `6985ad98f`), whose smoothers ramp what would zip.
//!
//! The **profile** picks the chain's algorithm and variant. Switching one
//! builds a new algorithm, which allocates, so the controller builds the
//! new chain on its side and hands it over whole; the processor swaps it in
//! at the next block and sends the old one back to be freed there. The
//! convolution's size and decay go the same way ([`rebuilds`]); every
//! other parameter is written into the chain on the audio thread and
//! changes it in place: a hall's or room's size, a Reflections setting
//! included, within buffers the chain made for the largest.
//!
//! **Tempo.** A synced decay or pre-delay follows the transport, as the
//! plug-in's followed the host's tempo (`sync_chain`): the processor takes
//! the transport's `Timeline` on its `timeline` input and plays each run
//! of a block at the run's tempo, the times re-resolved where it changes.
//! The first tempo heard starts the reverb afresh at the synced times
//! (nothing has played yet in a graph). With nothing on that input (run by
//! hand) there's no tempo, and a synced time plays its free time. (A
//! convolution's decay is its impulse, made again where it changes: a
//! tempo change under a synced convolution decay remakes it on the audio
//! thread, allocation-free but slow, 4 to 15 ms.)

mod live;
mod tails;

use std::sync::Arc;

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::playable;
use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use reverb::{DECAY_BANDS, PARAMETER_COUNT, POST_EQ_BANDS, id};
use reverb_dsp::algorithm::{DECAY_RATE_MIN, DecayBand};
use reverb_dsp::chain::{Placement, PostEqBand};
use reverb_dsp::{ReverbChain, Spectra, Tail};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

pub use live::LONGEST_TAIL_S;
use tails::{Asked, Tails};

/// How many chains may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(reverb::parameters()) {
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
        self.0[reverb::position(id).expect("a reverb parameter")]
    }

    /// The profile these select.
    #[must_use]
    pub fn profile(&self) -> &'static reverb::profiles::Profile {
        let profiles = reverb::profiles::PROFILES;
        &profiles[(self.0[PROFILE].round().max(0.0) as usize).min(profiles.len() - 1)]
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `reverb`'s tests fix.
const PROFILE: usize = 0;
const DECAY: usize = 1;
const SIZE: usize = 2;
const PREDELAY_SYNC: usize = 3;
const PREDELAY_NOTE: usize = 4;
const PREDELAY: usize = 5;
const DAMPING: usize = 6;
const TONE: usize = 7;
const WIDTH: usize = 8;
const MIX: usize = 9;
const DIFFUSION: usize = 10;
const MODULATION: usize = 11;
const BASS: usize = 12;
const CHARACTER_A: usize = 13;
const CHARACTER_B: usize = 14;
const SHIMMER_INTERVAL: usize = 15;
const SPRINGS: usize = 16;
const HARMONICS: usize = 17;
const SINGERS: usize = 18;
const REGEN: usize = 19;
const CHOP: usize = 20;
const POST_EQ: usize = 21;
const DECAY_EQ: usize = POST_EQ + 4 * POST_EQ_BANDS;
const DECAY_MODE: usize = DECAY_EQ + 4 * DECAY_BANDS;
const DECAY_TIME: usize = DECAY_MODE + 1;
const DECAY_NOTE: usize = DECAY_MODE + 2;
const DECAY_RATE_ALL: usize = DECAY_NOTE + 1;
/// Two a decay band: on, notch.
const DECAY_EQ_MORE: usize = DECAY_RATE_ALL + 1;
/// Three a post band: on, slope, place.
const POST_EQ_MORE: usize = DECAY_EQ_MORE + 2 * DECAY_BANDS;
const FREEZE: usize = POST_EQ_MORE + 3 * POST_EQ_BANDS;
const DUCK: usize = FREEZE + 1;
const GATE: usize = FREEZE + 2;
const GATE_HOLD: usize = FREEZE + 3;
const GATE_SYNC: usize = FREEZE + 4;
const GATE_NOTE: usize = FREEZE + 5;
const WET_GAIN: usize = FREEZE + 6;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (PROFILE, id::PROFILE),
        (DECAY, id::DECAY),
        (SIZE, id::SIZE),
        (PREDELAY_SYNC, id::PREDELAY_SYNC),
        (PREDELAY_NOTE, id::PREDELAY_NOTE),
        (PREDELAY, id::PREDELAY),
        (DAMPING, id::DAMPING),
        (TONE, id::TONE),
        (WIDTH, id::WIDTH),
        (MIX, id::MIX),
        (DIFFUSION, id::DIFFUSION),
        (MODULATION, id::MODULATION),
        (BASS, id::BASS),
        (CHARACTER_A, id::CHARACTER_A),
        (CHARACTER_B, id::CHARACTER_B),
        (SHIMMER_INTERVAL, id::SHIMMER_INTERVAL),
        (SPRINGS, id::SPRINGS),
        (HARMONICS, id::HARMONICS),
        (SINGERS, id::SINGERS),
        (REGEN, id::REGEN),
        (CHOP, id::CHOP),
        (DECAY_MODE, id::DECAY_MODE),
        (DECAY_TIME, id::DECAY_TIME),
        (DECAY_NOTE, id::DECAY_NOTE),
        (DECAY_RATE_ALL, id::DECAY_RATE_ALL),
        (DECAY_EQ_MORE, "don_1"),
        (DECAY_EQ_MORE + 1, "dnotch_1"),
        (POST_EQ_MORE, "pon_1"),
        (POST_EQ_MORE + 1, "pslope_1"),
        (POST_EQ_MORE + 2, "pplace_1"),
        (FREEZE, id::FREEZE),
        (DUCK, id::DUCK),
        (GATE, id::GATE),
        (GATE_HOLD, id::GATE_HOLD),
        (GATE_SYNC, id::GATE_SYNC),
        (GATE_NOTE, id::GATE_NOTE),
        (WET_GAIN, id::WET_GAIN),
    ]
}

/// Write `values` into `chain`, all but the profile (which picks the
/// chain). Allocation-free: `update_params` re-tunes, it doesn't rebuild.
/// The plug-in's `sync_chain`, with no tempo.
pub fn sync(chain: &mut ReverbChain, values: &Values) {
    sync_at(chain, values, None);
}

/// [`sync`], a synced decay or pre-delay at `tempo` (bpm).
pub fn sync_at(chain: &mut ReverbChain, values: &Values, tempo: Option<f64>) {
    let v = &values.0;
    chain.params.decay = v[DECAY];
    chain.params.size = v[SIZE];
    chain.params.damping = v[DAMPING];
    chain.params.tone = v[TONE];
    chain.params.diffusion = v[DIFFUSION];
    chain.params.modulation = v[MODULATION];
    // The low band rings longer or shorter than the rest, the high band the
    // other way: one control for the tilt.
    chain.params.low_decay_mult = v[BASS];
    chain.params.high_decay_mult = (2.0 - v[BASS]).clamp(0.0, 2.0);
    // A time-set tail: the engine's own setting for that time.
    let decay_seconds = match v[DECAY_MODE].round() as i32 {
        1 => Some(v[DECAY_TIME]),
        2 => Some(synced(true, v[DECAY_TIME] * 1000.0, v[DECAY_NOTE], tempo) / 1000.0),
        _ => None,
    };
    if let Some(seconds) = decay_seconds
        && let Some(decay) = chain.decay_for_seconds(seconds)
    {
        chain.params.decay = decay;
    }
    chain.params.extra_a = v[CHARACTER_A];
    chain.params.extra_b = v[CHARACTER_B];
    chain.shimmer.shift1_semitones = Some(v[SHIMMER_INTERVAL]);
    chain.spring.springs = v[SPRINGS].round().clamp(1.0, 3.0) as u8;
    chain.bloom.harmonics = v[HARMONICS];
    chain.chorale.mod_amount = v[SINGERS];
    chain.magneto.feedback = v[REGEN];
    chain.nonlinear.chop_depth = v[CHOP];
    chain.predelay_ms = synced(v[PREDELAY_SYNC] >= 0.5, v[PREDELAY], v[PREDELAY_NOTE], tempo).clamp(0.0, reverb::MAX_PREDELAY_S * 1000.0);
    chain.width = v[WIDTH];
    chain.mix = v[MIX];
    chain.wet_gain_db = v[WET_GAIN];
    chain.decay_rate = v[DECAY_RATE_ALL];
    chain.freeze = v[FREEZE] >= 0.5;
    chain.duck_amount = v[DUCK];
    chain.gate = v[GATE] >= 0.5;
    chain.gate_hold_ms = synced(v[GATE_SYNC] >= 0.5, v[GATE_HOLD], v[GATE_NOTE], tempo);
    for ((band, at), more) in chain
        .post_eq
        .iter_mut()
        .zip((POST_EQ..).step_by(4))
        .zip((POST_EQ_MORE..).step_by(3))
    {
        *band = PostEqBand {
            shape: v[at].round().max(0.0) as u32,
            freq_hz: v[at + 1],
            gain_db: v[at + 2],
            q: v[at + 3],
            on: v[more] >= 0.5,
            slope_db: reverb::POST_SLOPES_DB[(v[more + 1].round().max(0.0) as usize).min(reverb::POST_SLOPES_DB.len() - 1)],
            placement: Placement::from_index(v[more + 2].round().max(0.0) as usize),
        };
    }
    for ((band, at), more) in chain
        .params
        .decay_bands
        .iter_mut()
        .zip((DECAY_EQ..).step_by(4))
        .zip((DECAY_EQ_MORE..).step_by(2))
    {
        if v[more] < 0.5 {
            *band = DecayBand::default();
            continue;
        }
        // A notch is a bell at the shortest decay there is.
        let notch = v[more + 1] >= 0.5;
        *band = DecayBand {
            shape: if notch { 0 } else { v[at].round().max(0.0) as u32 },
            freq_hz: v[at + 1],
            rate: if notch { DECAY_RATE_MIN } else { 10.0_f64.powf(v[at + 2] / 20.0) },
            q: v[at + 3],
        };
    }
    chain.update_params();
}

/// A time in ms: `free_ms`, or (synced) note value `note` at `tempo`
/// (without one, the free time).
fn synced(sync: bool, free_ms: f64, note: f64, tempo: Option<f64>) -> f64 {
    SyncedTime {
        mode: if sync { TimeMode::Synced } else { TimeMode::Free },
        free_ms,
        division: MusicalTime::from_param(note.round() as i32),
    }
    .resolve_ms(tempo)
}

/// The chain `values` select, at `rate` for blocks of `max_frames`: how the
/// controller makes one, and how a test makes the same one to call directly.
#[must_use]
pub fn chain(values: &Values, rate: SampleRate, max_frames: u32) -> ReverbChain {
    let mut chain = ReverbChain::new();
    let profile = values.profile();
    chain.set_algorithm_variant(profile.algorithm, profile.variant);
    sync(&mut chain, values);
    chain.update(AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    });
    chain.reset();
    chain
}

/// Whether going from `before` to `after` needs a new chain, built on the
/// control side: another profile (another algorithm), or the
/// convolution's size, decay or decay rate. reverb-dsp makes that one in place too,
/// allocation-free, but it synthesizes and transforms the IR again (up to
/// 5.2 s, four of them): 4 to 15 ms in a release build, longer than a
/// block, and again at each step of the decay's ramp. So the controller
/// does that work, and the tail starts again with the new chain.
///
/// Every other change is made in place on the audio thread, the tail
/// ringing on through it (a size re-spaces the delay network's lines;
/// Reflections lays its taps out again); `tests/play.rs` holds that none
/// allocates there.
#[must_use]
pub fn rebuilds(before: &Values, after: &Values) -> bool {
    let profile = after.profile();
    let changed = |at: usize| before.0[at] != after.0[at];
    profile != before.profile()
        || (profile.algorithm == reverb::AlgorithmType::Convolution && (changed(SIZE) || changed(DECAY) || changed(DECAY_RATE_ALL)))
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReverbError {
    #[error("the reverb has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("too many new chains are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for ReverbError {
    fn from(_: Busy) -> ReverbError {
        ReverbError::Busy
    }
}

/// The reverb.
#[architect::processor(name = "reverb")]
pub struct Reverb {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Chains to play from the next block on (a new profile, a rebuild),
    /// with the values each was made with.
    #[command(capacity = 4)]
    chains: (Box<ReverbChain>, Values),
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate and longest block new chains are made for.
    #[control]
    format: (SampleRate, u32),
    /// Replaced chains, back to the control side to be freed.
    returns: GiveBack<Box<ReverbChain>>,
    #[control]
    collector: Collector<Box<ReverbChain>>,
    /// Its spectra, for a panel; the playing chain holds the other end.
    #[control]
    spectra: Arc<Spectra>,
    /// The tempo the synced times play at, bpm (0 before any).
    #[measure]
    playing_at: f64,
    /// The tail last worked out ([`ReverbController::tail`]).
    #[control]
    tails: Tails,
    /// The same without the decay bands, for a panel to stand them on.
    #[control]
    tails_without_bands: Tails,
    chain: Box<ReverbChain>,
    /// The values `chain` was made with, or last had written in.
    playing: Values,
    /// The block in `f64`, left and right.
    /// The tempo the playing values are resolved at (`None` before any).
    tempo: Option<f64>,
    /// It has played a block: something may ring in it.
    has_played: bool,
    /// The block's runs of the timeline (room for [`RUNS`]).
    follow: Follow,
    runs: Vec<Run>,
    left: Vec<f64>,
    right: Vec<f64>,
    /// What its envelopes hold.
    automated: Automated,
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

/// How many runs of a block are played apart; any after play at the last one's.
const RUNS: usize = 64;

impl Reverb {
    /// A reverb at `rate`, for blocks of up to `max_frames`, its parameters
    /// at their defaults (the contract's: a concert hall).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        Reverb::with_values(Values::default(), rate, max_frames)
    }

    /// A reverb with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        let chain = chain(&values, rate, max_frames);
        Reverb::assemble(values, Box::new(chain), rate, max_frames)
    }

    /// A reverb playing `chain` as it's set up: how reverb-dsp's reference
    /// renders run through the engine. Its controller holds the defaults;
    /// the first value set through it writes them all into the chain.
    #[must_use]
    pub fn with_chain(chain: ReverbChain, rate: SampleRate, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        Reverb::assemble(Values::default(), Box::new(chain), rate, max_frames)
    }

    fn assemble(values: Values, mut chain: Box<ReverbChain>, rate: SampleRate, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let frames = max_frames as usize;
        let (spectra, tap) = reverb_dsp::spectra::spectra(f64::from(rate.hz()));
        chain.set_spectra(Some(tap));
        // The chain is made already: nothing is published until a value is set.
        Reverb::pair(
            (values, reverb::parameters()),
            (rate, max_frames),
            returns,
            collector,
            spectra,
            Tails::default(),
            Tails::default(),
            chain,
            values,
            None,
            false,
            Follow::default(),
            Vec::with_capacity(RUNS),
            vec![0.0; frames],
            vec![0.0; frames],
            Automated::new(reverb::parameters()),
        )
    }
}

impl ReverbController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`ReverbError::NoSuchParameter`] for an id the contract doesn't have;
    /// [`ReverbError::Busy`] when a new profile's chain can't be sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), ReverbError> {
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), ReverbError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(ReverbError::NoSuchParameter {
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
    /// [`ReverbError::Busy`] when a new profile's chain can't be sent yet.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), ReverbError> {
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

    /// Its spectra: what goes in, the wet alone and what comes out
    /// ([`Spectra::read`], on the thread that draws). Nothing is analysed,
    /// or copied on the audio thread, while nobody reads them.
    #[must_use]
    pub fn spectra(&self) -> Arc<Spectra> {
        Arc::clone(&self.spectra.lock())
    }

    /// How long its tail rings at each frequency, and altogether, with the
    /// parameters as they are set and synced times at the tempo playing: in
    /// seconds, infinite where it holds ([`Tail`]).
    ///
    /// Worked out on this thread from a chain that never plays, and kept
    /// until a parameter that shapes it changes. That is slow: some 10 ms
    /// for a looped engine, up to 100 for the convolution, whose impulse
    /// response is made and measured (`examples/tail_cost.rs`). A panel asks
    /// for [`feeds`](Self::feeds), which never waits for it.
    #[must_use]
    pub fn tail(&self) -> Tail {
        self.tails.lock().clone().now(self.asked())
    }

    /// The tail to work out: the parameters as set, the tempo playing.
    fn asked(&self) -> Asked {
        let tempo = Some(self.playing_at()).filter(|bpm| *bpm > 0.0);
        Asked::new(&self.values(), tempo, *self.format.lock())
    }

    /// Free the chains that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }

    fn place(&self, id: &ParameterId) -> Result<usize, ReverbError> {
        self.held
            .lock()
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| ReverbError::NoSuchParameter { id: id.clone() })
    }

    /// Take `values`: a new chain first where they need one ([`rebuilds`]).
    fn apply(&self, values: Values) -> Result<(), ReverbError> {
        let before = self.held.lock().0;
        if values == before {
            // Nothing moved: nothing to write.
            return Ok(());
        }
        if rebuilds(&before, &values) {
            let (rate, max_frames) = *self.format.lock();
            let mut collector = self.collector.lock();
            collector.reserve()?;
            // `reserve` keeps the chains in flight within the queue's capacity.
            let _ = self.send_chains((Box::new(chain(&values, rate, max_frames)), values));
        }
        self.held.lock().0 = values;
        self.set_values(values);
        Ok(())
    }
}

impl Processor for ReverbProcessor {
    fn restart_dynamics(&mut self, rolling: bool) {
        if rolling {
            return;
        }
        self.follow = Follow::default();
        self.tempo = None;
        self.has_played = false;
        sync_at(&mut self.chain, &self.playing, None);
        // process resets the chain after applying the opening controls.
    }

    fn name(&self) -> &'static str {
        "reverb"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut arrived = false;
        let mut leaving = None;
        while let Some((chain, values)) = self.chains.pop() {
            let mut replaced = core::mem::replace(&mut self.chain, chain);
            self.chain.set_spectra(replaced.take_spectra());
            // The first is the one sounding: it's let go of below.
            if leaving.is_none() {
                leaving = Some(replaced);
            } else {
                self.returns.give(replaced);
            }
            self.playing = values;
            arrived = true;
        }
        if self.values.updated() | self.automated.moved() | arrived {
            let set = *self.values.read();
            let mut values = set;
            // One that needs another chain is the control side's to send: not
            // from an envelope.
            self.automated.over(&mut values.0, |next| !rebuilds(&set, &Values(*next)));
            // A chain is made with its values: write them in again only if
            // they've moved since. Values that need another chain (another
            // profile, a convolution's size or decay) wait for it: the
            // controller sends it before it publishes them, but it can
            // publish them after this block took its chains, and writing
            // them into this one would rebuild it here, which allocates.
            if (values != self.playing || (arrived && self.tempo.is_some())) && !rebuilds(&self.playing, &values) {
                sync_at(&mut self.chain, &values, self.tempo);
                self.playing = values;
            }
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            if let Some(leaving) = leaving {
                self.returns.give(leaving);
            }
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        // What rang in the chain replaced fades over this block, under the
        // new one's: cut at once, it would click.
        if let Some(mut leaving) = leaving {
            let (left, right) = (&mut self.left[..frames], &mut self.right[..frames]);
            left.fill(0.0);
            right.fill(0.0);
            leaving.process(left, right);
            for (channel, buffer) in [(0, left), (1, right)] {
                if channel < out.channels() {
                    for (n, (into, from)) in out.channel_mut(channel)[..frames].iter_mut().zip(&*buffer).enumerate() {
                        *into = (*from * (1.0 - (n + 1) as f64 / frames as f64)) as f32;
                    }
                }
            }
            self.returns.give(leaving);
        }
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(playable(*from));
            }
        }
        // The block in runs of the timeline, each at its tempo.
        self.runs.clear();
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            // The compensated timeline may still deliver stopped stamps
            // after Play. A fresh export has no tempo until the first
            // playing stamp arrives alongside the delayed audio.
            let opening = self.tempo.is_none() && timeline.before_delay().is_some_and(|clock| clock.playing);
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if opening && !run.playing && runs.is_empty() {
                    return;
                }
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        // Without a timeline there may be no first tempo event to
        // initialize the ramps from the saved and automated controls.
        if !self.has_played && frames != 0 && self.runs.first().is_none_or(|run| run.offset != 0) {
            self.chain.reset();
        }
        let mut at = 0;
        for k in 0..self.runs.len() {
            let run = self.runs[k];
            let end = if k + 1 == self.runs.len() {
                frames
            } else {
                (run.offset + run.frames) as usize
            };
            // A compensated timeline can first arrive mid-block. Finish
            // the prefix at the previous tempo before moving any ramp.
            let from = (run.offset as usize).max(at).min(frames);
            let end = end.max(from).min(frames);
            if from > at {
                self.chain.process(&mut self.left[at..from], &mut self.right[at..from]);
            }
            if self.tempo != Some(run.bpm) {
                let first = self.tempo.is_none() && !self.has_played && run.offset == 0;
                self.tempo = Some(run.bpm);
                self.playing_at.set(run.bpm);
                if first {
                    // The first tempo heard is where playing starts: begin
                    // at the synced times (the plug-in knew the host's tempo
                    // before it played).
                    self.chain.reset();
                }
                sync_at(&mut self.chain, &self.playing, self.tempo);
            }
            self.chain.process(&mut self.left[from..end], &mut self.right[from..end]);
            at = end;
        }
        if at < frames {
            self.chain.process(&mut self.left[at..frames], &mut self.right[at..frames]);
        }
        self.has_played |= frames != 0;
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into += *from as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
