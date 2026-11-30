//! The drum trigger on the engine: `drum-trigger-dsp`'s detection chain
//! ([`TriggerChain::detect_tick`]) as a [`processor::Processor`], what FTS
//! Trigger was (old Studio's `plugins/fx/trigger` at `6985ad98f`). It
//! detects hits and plays nothing of its own: every hit is a note.
//!
//! Ports: `in` (sound: the drum, or its trigger), `out` (that sound,
//! untouched; with Listen on, silence and a 2 ms click at each hit, for
//! setting the threshold) and `midi` out (a note-on at each hit's onset,
//! its velocity from the hit's level, and a note-off 4 ms later, carried
//! into the next block when it has to be). Latency: none, the sound passes
//! through as it came. A hit is found once the level has held above the
//! threshold for the confirmation window (Sensitivity), and its note is
//! placed back at the onset, clamped to the block's start, as the plug-in
//! placed it. An FFT algorithm finds its hits later still (its FFT's
//! latency); the plug-in reported that to its host as latency, which
//! delayed the sound that passes through for nothing: here it isn't, and
//! its notes are that much late (a gap, noted in the report).
//!
//! The chain's sample player is not wired, as it wasn't in the plug-in.
//!
//! A controller/processor pair. Its parameters are the `drum-trigger`
//! contract's (`drum_trigger::parameters()`; a parameter's place there is
//! its number on an effect slot), set through the **controller**, which
//! keeps them as one value ([`Values`]) and publishes it; the
//! **processor** takes the newest at a block's start and writes it into
//! the chain ([`sync`], the plug-in's `sync_params`). A new **algorithm**
//! builds a spectral detector, which allocates, so the controller builds
//! the new chain on its side and hands it over whole ([`rebuilds`]); the
//! processor swaps it in and sends the old one back to be freed there.

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use drum_trigger::{DetectAlgorithm, PARAMETER_COUNT, VelocityCurve, id};
use drum_trigger_dsp::{TriggerChain, VelocityMapper};
use dsp_core::audio::{AudioConfig, Processor as _};
use midi::{Midi, MidiEvent};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How many chains may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// A note's length. Shorter than the shortest retrigger (5 ms), so at most
/// one note-off is owed when the next note starts.
pub const NOTE_LENGTH_MS: f64 = 4.0;
/// Listen's click: its length and pitch.
pub const CLICK_LENGTH_MS: f64 = 2.0;
const CLICK_HZ: f64 = 1_000.0;
/// The MIDI channel the notes are on (the first).
pub const CHANNEL: u8 = 0;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(drum_trigger::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `tests/play.rs` holds against its ids.
const THRESHOLD: usize = 0;
const SENSITIVITY: usize = 1;
const RETRIGGER: usize = 2;
const NOTE: usize = 3;
const VELOCITY_MIN: usize = 4;
const VELOCITY_MAX: usize = 5;
const LISTEN: usize = 6;
const SIDECHAIN_HIGH_PASS: usize = 7;
const SIDECHAIN_LOW_PASS: usize = 8;
const ALGORITHM: usize = 9;
const VELOCITY_CURVE: usize = 10;
const DYNAMICS: usize = 11;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (THRESHOLD, id::THRESHOLD),
        (SENSITIVITY, id::SENSITIVITY),
        (RETRIGGER, id::RETRIGGER),
        (NOTE, id::NOTE),
        (VELOCITY_MIN, id::VELOCITY_MIN),
        (VELOCITY_MAX, id::VELOCITY_MAX),
        (LISTEN, id::LISTEN),
        (SIDECHAIN_HIGH_PASS, id::SIDECHAIN_HIGH_PASS),
        (SIDECHAIN_LOW_PASS, id::SIDECHAIN_LOW_PASS),
        (ALGORITHM, id::ALGORITHM),
        (VELOCITY_CURVE, id::VELOCITY_CURVE),
        (DYNAMICS, id::DYNAMICS),
    ]
}

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

impl Values {
    /// Parameter `id`'s value.
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[drum_trigger::position(id).expect("a drum-trigger parameter")]
    }

    /// The algorithm these select.
    #[must_use]
    pub fn algorithm(&self) -> DetectAlgorithm {
        DetectAlgorithm::from_index(index(self.0[ALGORITHM]))
    }

    /// The note each hit plays.
    #[must_use]
    pub fn note(&self) -> u8 {
        self.0[NOTE].round().clamp(0.0, 127.0) as u8
    }

    /// Whether Listen is on.
    #[must_use]
    pub fn listen(&self) -> bool {
        self.0[LISTEN] >= 0.5
    }

    /// The confirmation window at `rate`, frames: how long after its onset
    /// a hit is found.
    #[must_use]
    pub fn confirmation(&self, rate: SampleRate) -> u32 {
        (self.0[SENSITIVITY] * 0.001 * f64::from(rate.hz())) as u32
    }
}

/// Write `values` into `chain`, made for `rate` and blocks of `max_frames`
/// (the plug-in's `sync_params`). Allocation-free unless the algorithm
/// changed ([`rebuilds`]): then the spectral detector is made new.
pub fn sync(chain: &mut TriggerChain, values: &Values, rate: SampleRate, max_frames: u32) {
    let v = &values.0;
    chain.threshold_db = v[THRESHOLD];
    chain.detect_time_ms = v[SENSITIVITY];
    chain.retrigger_ms = v[RETRIGGER];
    chain.dynamics = v[DYNAMICS];
    chain.velocity_curve = VelocityCurve::from_index(index(v[VELOCITY_CURVE]));
    chain.velocity.min_velocity = v[VELOCITY_MIN];
    chain.velocity.max_velocity = v[VELOCITY_MAX].max(v[VELOCITY_MIN]);
    chain.detector.algorithm = values.algorithm();
    // A refused frequency keeps the filter it had, as the plug-in did.
    let _ = chain.set_sc_hpf(v[SIDECHAIN_HIGH_PASS]);
    let _ = chain.set_sc_lpf(v[SIDECHAIN_LOW_PASS]);
    chain.update(AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    });
}

/// The chain `values` select: how the controller makes one, and how a test
/// makes the same to call directly.
#[must_use]
pub fn chain(values: &Values, rate: SampleRate, max_frames: u32) -> TriggerChain {
    let mut chain = TriggerChain::new();
    chain.update(AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    });
    sync(&mut chain, values, rate, max_frames);
    chain
}

/// Whether going from `before` to `after` needs a new chain, built on the
/// control side: another algorithm (a spectral detector is allocated).
#[must_use]
pub fn rebuilds(before: &Values, after: &Values) -> bool {
    before.algorithm() != after.algorithm()
}

/// A hit's velocity as a note plays it (FTS Trigger's MIDI value, 1–127).
#[must_use]
pub fn velocity(hit: f64) -> u8 {
    VelocityMapper::to_midi(hit)
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TriggerError {
    #[error("the drum trigger has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("too many new chains are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for TriggerError {
    fn from(_: Busy) -> TriggerError {
        TriggerError::Busy
    }
}

/// Listen's click: a short sine at each hit, louder for a harder one.
#[derive(Debug, Clone, Copy, Default)]
struct Click {
    left: u32,
    phase: f32,
    gain: f32,
}

impl Click {
    /// Its next sample, `step` radians on: silence once it's over.
    fn next(&mut self, step: f32) -> f32 {
        if self.left == 0 {
            return 0.0;
        }
        self.left -= 1;
        let sample = self.phase.sin() * self.gain;
        self.phase += step;
        sample
    }
}

/// The drum trigger.
#[architect::processor(name = "drum-trigger")]
pub struct Trigger {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Chains to play from the next block on (another algorithm), with the
    /// values each was made with.
    #[command(capacity = 4)]
    chains: (Box<TriggerChain>, Values),
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate and longest block new chains are made for.
    #[control]
    format: (SampleRate, u32),
    /// Replaced chains, back to the control side to be freed.
    returns: GiveBack<Box<TriggerChain>>,
    #[control]
    collector: Collector<Box<TriggerChain>>,
    chain: Box<TriggerChain>,
    /// The values playing, the rate and the longest block.
    playing: (Values, SampleRate, u32),
    /// Note-offs owed into later blocks: (frames from the next block's
    /// start, note). A note is shorter than the shortest retrigger, so one
    /// is owed at most; four is room to spare.
    #[init([None; 4])]
    owed: [Option<(u32, u8)>; 4],
    #[init(Click::default())]
    click: Click,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out"), Port::output::<Midi>("midi")];

impl Trigger {
    /// A drum trigger at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the peak envelope at −30 dB, playing a
    /// kick).
    #[must_use]
    pub fn new(rate: SampleRate, max_frames: u32) -> (TriggerController, TriggerProcessor) {
        Trigger::with_values(Values::default(), rate, max_frames)
    }

    /// One with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (TriggerController, TriggerProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        Trigger::pair(
            (values, drum_trigger::parameters()),
            (rate, max_frames),
            returns,
            collector,
            Box::new(chain(&values, rate, max_frames)),
            (values, rate, max_frames),
        )
    }
}

impl TriggerController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`TriggerError::NoSuchParameter`] for an id the contract doesn't
    /// have; [`TriggerError::Busy`] when a new algorithm's chain can't be
    /// sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), TriggerError> {
        let (mut values, at) = {
            let held = self.held.lock();
            let at = held.1.iter().position(|p| p.id == *id).ok_or_else(|| TriggerError::NoSuchParameter { id: id.clone() })?;
            (held.0, at)
        };
        values.0[at] = self.held.lock().1[at].plain(value);
        self.apply(values)
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), TriggerError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(&id.ok_or(TriggerError::NoSuchParameter { id: ParameterId::Number(index) })?, value)
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored.
    ///
    /// # Errors
    ///
    /// [`TriggerError::Busy`] when a new algorithm's chain can't be sent yet.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), TriggerError> {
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

    /// Take `values`: a new chain first where they need one ([`rebuilds`]).
    fn apply(&self, values: Values) -> Result<(), TriggerError> {
        let before = self.held.lock().0;
        if values == before {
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

impl TriggerProcessor {
    /// Take new chains and values, as the block starts.
    fn follow(&mut self) {
        while let Some((chain, values)) = self.chains.pop() {
            let replaced = core::mem::replace(&mut self.chain, chain);
            self.returns.give(replaced);
            self.playing.0 = values;
        }
        if !self.values.updated() {
            return;
        }
        let (playing, rate, max_frames) = self.playing;
        let values = *self.values.read();
        // Values for another algorithm wait for their chain, which the
        // controller sends before it publishes them (a chain can arrive a
        // block before its values: writing older values into it would
        // make it change algorithm here, which allocates).
        if values != playing && !rebuilds(&playing, &values) {
            sync(&mut self.chain, &values, rate, max_frames);
            self.playing.0 = values;
        }
    }
}

impl Processor for TriggerProcessor {
    fn name(&self) -> &'static str {
        "drum-trigger"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.follow();
        let (values, rate, _) = self.playing;
        let frames = block.frames;
        let hz = f64::from(rate.hz());
        let note_length = ((NOTE_LENGTH_MS * 0.001 * hz) as u32).max(1);
        let click_length = ((CLICK_LENGTH_MS * 0.001 * hz) as u32).max(1);
        let click_step = (core::f64::consts::TAU * CLICK_HZ / hz) as f32;
        let (note, listen, confirmation) = (values.note(), values.listen(), values.confirmation(rate));

        if let Some(midi) = outputs.get_mut::<Midi>(1) {
            for owed in &mut self.owed {
                match *owed {
                    Some((at, owed_note)) if at < frames => {
                        // A full buffer drops it: no worse than late.
                        let _ = midi.push(MidiEvent::note_off(at, CHANNEL, owed_note));
                        *owed = None;
                    }
                    Some((at, owed_note)) => *owed = Some((at - frames, owed_note)),
                    None => {}
                }
            }
        }
        let Some(input) = inputs.get::<Audio>(0) else { return };
        if input.channels() == 0 {
            return;
        }
        let frames = (frames as usize).min(input.frames());
        let right_channel = 1.min(input.channels() - 1);
        for k in 0..frames {
            let left = f64::from(input.channel(0)[k]);
            let right = f64::from(input.channel(right_channel)[k]);
            if let Some(hit) = self.chain.detect_tick(left, right) {
                let onset = (k as u32).saturating_sub(confirmation);
                let velocity = velocity(hit);
                if let Some(midi) = outputs.get_mut::<Midi>(1) {
                    // A full buffer drops a note: no worse than a late one.
                    let _ = midi.push(MidiEvent::note_on(onset, CHANNEL, note, velocity));
                    let off = onset + note_length;
                    if off < block.frames {
                        let _ = midi.push(MidiEvent::note_off(off, CHANNEL, note));
                    } else if let Some(slot) = self.owed.iter_mut().find(|slot| slot.is_none()) {
                        *slot = Some((off - block.frames, note));
                    }
                }
                if listen {
                    self.click = Click {
                        left: click_length,
                        phase: 0.0,
                        gain: 0.25 + 0.5 * f32::from(velocity) / 127.0,
                    };
                }
            }
            if listen && let Some(out) = outputs.get_mut::<Audio>(0) {
                // The sound muted, the click in its place, from the frame
                // the hit was found.
                let sample = self.click.next(click_step);
                for channel in 0..out.channels() {
                    if let Some(at) = out.channel_mut(channel).get_mut(k) {
                        *at = sample;
                    }
                }
            }
        }
        if !listen && let Some(out) = outputs.get_mut::<Audio>(0) {
            let frames = frames.min(out.frames());
            for channel in 0..out.channels() {
                let from = input.channel(channel.min(input.channels() - 1));
                out.channel_mut(channel)[..frames].copy_from_slice(&from[..frames]);
            }
        }
    }
}
