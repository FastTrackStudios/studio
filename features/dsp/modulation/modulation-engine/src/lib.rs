//! The modulation effects on the engine: `modulation-dsp`'s four chains
//! (delay modulation for the chorus, flanger and vibrato; the tremolo; the
//! wah; the phaser) as one [`processor::Processor`], ports `in` and `out` (stereo
//! sound), latency none.
//!
//! A controller/processor pair. Its parameters are the `modulation`
//! contract's (`modulation::parameters()`: their ids, ranges and defaults;
//! a parameter's place there is its number on an effect slot). They're set
//! through the **controller**, which keeps them as one value ([`Values`])
//! and publishes it; the **processor** takes the newest at the start of a
//! block and points the chains at the profile it selects with
//! `modulation_dsp::profiles::apply` (the plug-in's `sync_params` at
//! `6985ad98f`), the one place that knows how a knob reaches the DSP.
//!
//! The chorus chain builds an engine the first time a profile picks it,
//! which allocates. So the controller builds it on its side and hands it
//! over by command before the values that pick it; the processor puts it in
//! the chain, and never applies a profile whose engine hasn't arrived.
//!
//! **Live.** While a window reads it ([`Reader`]), the processor notes where
//! its movement stands at the end of each block; one relaxed load a block
//! while nobody does.
//!
//! **Tempo.** A synced tremolo or wah follows the transport (a synced chorus,
//! flanger, phaser or vibrato turns at its note's rate, and leans towards the beat:
//! `ChorusChain::set_transport`): the processor
//! takes the transport's [`Timeline`] on its `timeline` input and plays
//! each run of a block at the run's tempo and place, counted in quarter
//! notes. The count goes on from where the last run ended at the tempo it
//! was at (so a tempo change bends the pattern on the frame it happens,
//! without a jump), and is taken afresh from the playhead where the playhead
//! jumps (a loop, a seek). With nothing on that input (run by hand) the
//! transport reads as stopped, as the plug-in reads a host with none: a
//! synced tremolo or wah stands still.

mod live;

pub use self::live::{Reader, Readings};

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use dsp_core::Glide;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::modulation::tempo::TransportInfo;
use dsp_core::playable;
use modulation::profiles::{self, Chain, Circuit, Profile};
use modulation::{EngineType, PARAMETER_COUNT, id};
use modulation_dsp::chorus::chain::{ChorusChain, build_engine};
use modulation_dsp::chorus::engine::StereoEngine;
use modulation_dsp::phaser::PhaserChain;
use modulation_dsp::profiles::{Clock, Controls};
use modulation_dsp::trem::chain::TremChain;
use modulation_dsp::wah::chain::WahChain;
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use std::sync::Arc;
use time::{Block, SampleRate, Samples};
use transport::{Follow, Run, Timeline};

/// How many engines may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(modulation::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

impl Values {
    /// Parameter `id`'s value.
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[modulation::position(id).expect("a modulation parameter")]
    }

    /// The profile these select.
    #[must_use]
    pub fn profile(&self) -> &'static Profile {
        profiles::circuit(profiles::picked(self.0[PROFILE], self.0[ADDED]))
    }

    /// The panel's controls these are, as `modulation_dsp::profiles::apply`
    /// takes them (the plug-in's `ModParams::controls`).
    #[must_use]
    pub fn controls(&self) -> Controls {
        let v = &self.0;
        Controls {
            rate: v[RATE] as f32,
            depth: v[DEPTH] as f32,
            mix: v[MIX] as f32,
            knobs: [v[KNOB_A] as f32, v[KNOB_B] as f32, v[KNOB_C] as f32, v[KNOB_D] as f32],
            clock: if v[RATE_SYNC] >= 0.5 {
                Clock::to_note(v[RATE_NOTE])
            } else {
                Clock::Free
            },
        }
    }

    /// The output trim, as a gain (the plug-in's, in `f32`).
    #[must_use]
    pub fn output_gain(&self) -> f32 {
        10.0_f32.powf(self.0[OUTPUT] as f32 / 20.0)
    }

    /// The chorus engine the profile plays, if it's a delay circuit.
    #[must_use]
    pub fn engine(&self) -> Option<EngineType> {
        match self.profile().voicing.circuit {
            Circuit::Delay { engine, .. } => Some(engine),
            Circuit::Tremolo { .. } | Circuit::Wah { .. } | Circuit::Phaser => None,
        }
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// [`places`] and a test hold.
const PROFILE: usize = 0;
const RATE: usize = 1;
const DEPTH: usize = 2;
const MIX: usize = 3;
const OUTPUT: usize = 4;
const KNOB_A: usize = 5;
const KNOB_B: usize = 6;
const KNOB_C: usize = 7;
const KNOB_D: usize = 8;
const RATE_SYNC: usize = 9;
const RATE_NOTE: usize = 10;
const ADDED: usize = 11;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (PROFILE, id::PROFILE),
        (RATE, id::RATE),
        (DEPTH, id::DEPTH),
        (MIX, id::MIX),
        (OUTPUT, id::OUTPUT),
        (KNOB_A, id::KNOB_A),
        (KNOB_B, id::KNOB_B),
        (KNOB_C, id::KNOB_C),
        (KNOB_D, id::KNOB_D),
        (RATE_SYNC, id::RATE_SYNC),
        (RATE_NOTE, id::RATE_NOTE),
        (ADDED, id::ADDED),
    ]
}

/// The four chains, every one kept for the effect's life: switching
/// circuits is a dispatch, not a rebuild (the plug-in's).
pub struct Chains {
    pub chorus: ChorusChain,
    pub trem: TremChain,
    pub wah: WahChain,
    pub phaser: PhaserChain,
    /// The chain the last block ran, so a switch resets the incoming one
    /// rather than resuming a half-finished sweep.
    pub current: Chain,
}

impl Chains {
    /// The chains `values` select, at `rate` for blocks of `max_frames`:
    /// how the processor's are made, and how a test makes the same to call
    /// directly. The profile lands before the chains are prepared, so each
    /// retunes onto it (the plug-in's `activate`).
    #[must_use]
    pub fn new(values: &Values, rate: SampleRate, max_frames: u32) -> Chains {
        let mut chains = Chains {
            chorus: ChorusChain::new(),
            trem: TremChain::new(),
            wah: WahChain::new(),
            phaser: PhaserChain::new(),
            current: Chain::Delay,
        };
        chains.point(values);
        let config = AudioConfig {
            sample_rate: f64::from(rate.hz()),
            max_buffer_size: max_frames as usize,
        };
        chains.chorus.update(config);
        chains.trem.update(config);
        chains.wah.update(config);
        chains.phaser.update(config);
        chains
    }

    /// Point the chains at `values`' profile; returns the chain to run.
    /// Allocation-free when the profile's chorus engine is in the chain
    /// (the processor makes sure of that before calling it).
    pub fn point(&mut self, values: &Values) -> Chain {
        let profile = values.profile();
        let chain = profile.voicing.circuit.chain();
        if chain != self.current {
            self.current = chain;
            match chain {
                Chain::Delay => self.chorus.reset(),
                Chain::Tremolo => self.trem.reset(),
                Chain::Wah => self.wah.reset(),
                Chain::Phaser => self.phaser.reset(),
            }
        }
        modulation_dsp::profiles::apply(
            profile,
            &values.controls(),
            &mut self.chorus,
            &mut self.trem,
            &mut self.wah,
            &mut self.phaser,
        );
        chain
    }

    /// Run the current chain over `left` and `right`, the transport stopped.
    pub fn play(&mut self, left: &mut [f64], right: &mut [f64]) {
        self.play_at(TransportInfo::default(), left, right);
    }

    /// Run the current chain over `left` and `right`, the transport at
    /// `transport` on their first frame.
    pub fn play_at(&mut self, transport: TransportInfo, left: &mut [f64], right: &mut [f64]) {
        self.chorus.set_transport(transport);
        self.trem.set_transport(transport);
        self.wah.set_transport(transport);
        self.phaser.set_transport(transport);
        match self.current {
            Chain::Delay => self.chorus.process(left, right),
            Chain::Tremolo => self.trem.process(left, right),
            Chain::Wah => self.wah.process(left, right),
            Chain::Phaser => self.phaser.process(left, right),
        }
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModulationError {
    #[error("the modulation has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("too many new engines are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for ModulationError {
    fn from(_: Busy) -> ModulationError {
        ModulationError::Busy
    }
}

/// The modulation effects.
#[architect::processor(name = "modulation")]
pub struct Modulation {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Chorus engines to put in the chain, built on the control side.
    #[command(capacity = 4)]
    engines: (EngineType, Box<dyn StereoEngine>),
    /// What the control side has set, the contract's parameters, and which
    /// chorus engines the chain has (or are on their way), by index.
    #[control]
    held: (Values, Vec<Parameter>, [bool; EngineType::ALL.len()]),
    /// The rate new engines are prepared at.
    #[control]
    rate: f64,
    /// Where the movement stands, for a window that looks.
    #[control]
    control_live: Arc<live::Live>,
    live: Arc<live::Live>,
    /// Engines the chain already had, back to the control side to be freed.
    returns: GiveBack<Box<dyn StereoEngine>>,
    #[control]
    collector: Collector<Box<dyn StereoEngine>>,
    chains: Box<Chains>,
    /// The values the chains were last pointed at.
    pointed: Values,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    /// The block's runs of the timeline (room for [`RUNS`]).
    follow: Follow,
    runs: Vec<Run>,
    /// Where the transport is: in quarter notes, and the playhead that
    /// count was at.
    beats: Beats,
    /// What its envelopes hold.
    automated: Automated,
    /// The output trim on its way to where it's set, on each side.
    trims: [Glide; 2],
}

/// How many runs of a block are played apart; any after play at the last one's.
const RUNS: usize = 64;

/// The transport's place in quarter notes, carried from run to run.
#[derive(Debug, Clone, Copy, Default)]
struct Beats {
    /// The quarter notes on the frame after the last run…
    count: f64,
    /// …and the playhead there, while the transport plays (`None` before
    /// any run, or stopped).
    next: Option<Samples>,
}

impl Beats {
    /// The transport on `run`'s first frame, at `rate` (Hz): the count gone
    /// on from the last run, or taken from the playhead where it jumped.
    fn start(&mut self, run: &Run, rate: f64) -> TransportInfo {
        if self.next != Some(run.position) {
            self.count = run.quarters(rate);
        }
        TransportInfo {
            position_qn: self.count,
            tempo_bpm: run.bpm,
            playing: run.playing,
        }
    }

    /// `run` has played `frames` from its first frame.
    fn played(&mut self, run: &Run, frames: usize, rate: f64) {
        if run.playing {
            self.count += frames as f64 * run.bpm / (60.0 * rate);
            self.next = Some(Samples(run.position.0 + frames as i64));
        } else {
            self.next = Some(run.position);
        }
    }
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

impl Modulation {
    /// The modulation at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the contract's: a Juno chorus).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (ModulationController, ModulationProcessor) {
        Modulation::with_values(Values::default(), rate, max_frames)
    }

    /// The modulation with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (ModulationController, ModulationProcessor) {
        let chains = Chains::new(&values, rate, max_frames);
        let installed = EngineType::ALL.map(|engine| chains.chorus.has_engine(engine));
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let frames = max_frames as usize;
        let live = Arc::new(live::Live::default());
        Modulation::pair(
            (values, modulation::parameters(), installed),
            f64::from(rate.hz()),
            Arc::clone(&live),
            live,
            returns,
            collector,
            Box::new(chains),
            values,
            vec![0.0; frames],
            vec![0.0; frames],
            Follow::default(),
            Vec::with_capacity(RUNS),
            Beats::default(),
            Automated::new(modulation::parameters()),
            [Glide::new(f64::from(rate.hz())); 2],
        )
    }
}

impl ModulationController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`ModulationError::NoSuchParameter`] for an id the contract doesn't
    /// have; [`ModulationError::Busy`] when a new engine can't be sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), ModulationError> {
        let (mut values, at) = {
            let held = self.held.lock();
            let at = held
                .1
                .iter()
                .position(|p| p.id == *id)
                .ok_or_else(|| ModulationError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), ModulationError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(ModulationError::NoSuchParameter {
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
    /// [`ModulationError::Busy`] when a new engine can't be sent yet.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), ModulationError> {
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

    /// Free the engines that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }

    /// Take `values`: the engine they pick first, if the chain hasn't it.
    fn apply(&self, values: Values) -> Result<(), ModulationError> {
        let mut held = self.held.lock();
        if values == held.0 {
            return Ok(());
        }
        if let Some(engine) = values.engine()
            && !held.2[engine.index()]
        {
            let mut collector = self.collector.lock();
            collector.reserve()?;
            // `reserve` keeps the engines in flight within the queue's capacity.
            let _ = self.send_engines((engine, build_engine(engine, Some(*self.rate.lock()))));
            held.2[engine.index()] = true;
        }
        held.0 = values;
        drop(held);
        self.set_values(values);
        Ok(())
    }
}

impl Processor for ModulationProcessor {
    fn name(&self) -> &'static str {
        "modulation"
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
        // The values first: an engine they pick was sent before them, so
        // it's in the queue by the time they're seen.
        if self.values.updated() | self.automated.moved() {
            self.pointed = *self.values.read();
            // An engine that isn't there is the control side's to send.
            let (engine, chorus) = (self.pointed.engine(), &self.chains.chorus);
            self.automated.over(&mut self.pointed.0, |next| {
                let next = Values(*next).engine();
                next == engine || next.is_none_or(|next| chorus.has_engine(next))
            });
        }
        while let Some((engine, built)) = self.engines.pop() {
            if let Some(spare) = self.chains.chorus.install_engine(engine, built) {
                self.returns.give(spare);
            }
        }
        // Pointed every block, as the plug-in does (the chains ramp what
        // would zip); never at an engine that hasn't arrived.
        if self.pointed.engine().is_none_or(|engine| self.chains.chorus.has_engine(engine)) {
            self.chains.point(&self.pointed);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(playable(*from));
            }
        }
        // The block in runs of the timeline, each at its tempo and place.
        self.runs.clear();
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        let rate = f64::from(block.rate.hz());
        let mut at = 0;
        for k in 0..self.runs.len() {
            let run = self.runs[k];
            let from = (run.offset as usize).max(at).min(frames);
            let end = if k + 1 == self.runs.len() {
                frames
            } else {
                (run.offset + run.frames) as usize
            };
            let end = end.max(from).min(frames);
            if from > at {
                self.chains.play(&mut self.left[at..from], &mut self.right[at..from]);
            }
            let transport = self.beats.start(&run, rate);
            self.chains
                .play_at(transport, &mut self.left[from..end], &mut self.right[from..end]);
            self.beats.played(&run, end - from, rate);
            at = end;
        }
        if at < frames {
            self.chains.play(&mut self.left[at..frames], &mut self.right[at..frames]);
        }
        if self.live.is_watched() {
            self.live
                .note(&self.chains, self.runs.last().map(|run| (self.beats.count, run)), frames as u32);
        } else {
            self.live.rest();
        }
        let gain = f64::from(self.pointed.output_gain());
        for ((channel, buffer), trim) in [(0, &self.left), (1, &self.right)].into_iter().zip(&mut self.trims) {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32 * trim.next(gain) as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
