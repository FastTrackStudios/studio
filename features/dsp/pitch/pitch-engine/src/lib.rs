//! The pitch shifter on the engine: `pitch-dsp`'s [`PitchChain`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound). The dry
//! path is delayed by the shifter's latency, so a partial mix stays
//! aligned: the plug-in's (`crates/studio-engine/plugins/fx/pitch` at
//! `6985ad98f`).
//!
//! Its latency is its engine's ([`latencies`]), as the plug-in told its
//! host. In a graph, another engine whose latency isn't the one compensated
//! waits (the last engine plays on) until the graph compensates it
//! (`Processor::compensate`), so the track and everything around it move
//! on the same block. Run by hand, a new engine plays at once.
//!
//! A controller/processor pair. Its parameters are the `pitch` contract's
//! (`pitch::parameters()`: their ids, ranges and defaults; a parameter's
//! place there is its number on an effect slot), set through the
//! **controller**, which keeps them as one value ([`Values`]) and
//! publishes it; the **processor** takes the newest at a block's start.
//!
//! A chain holds only its engine's buffers (`PitchChain::only`); picking
//! another engine builds one, which allocates. So the controller builds the
//! new chain on its side and hands it over whole; the processor swaps it in
//! at the next block and sends the old one back to be freed there.
//!
//! The chain shifts the left channel and copies it to the right, as the
//! plug-in did: a mono shifter, stereo out.

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use dsp_core::Glide;
pub use dsp_core::audio::sides::Reader;
use dsp_core::audio::sides::{self, Tap};
use dsp_core::audio::{AudioConfig, Processor as _};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use pitch::{MAX_SEMITONES, PARAMETER_COUNT, id};
use pitch_dsp::chain::PitchChain;
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How many chains may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;
/// The delay lines' length, frames (a power of two): longer than the
/// longest engine's latency, a 2048-frame phase vocoder at 192 kHz.
const RING: usize = 16_384;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(pitch::parameters()) {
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
        self.0[pitch::position(id).expect("a pitch parameter")]
    }

    /// The engine these select.
    #[must_use]
    pub fn engine(&self) -> pitch::Algorithm {
        pitch::engine(self.0[ENGINE])
    }

    /// The whole shift, semitones: coarse and fine, within the chain's range.
    #[must_use]
    pub fn shift(&self) -> f64 {
        (self.0[SEMITONES].round() + self.0[CENTS] / 100.0).clamp(-MAX_SEMITONES, MAX_SEMITONES)
    }

    /// The output trim, as a gain.
    #[must_use]
    pub fn output_gain(&self) -> f64 {
        10.0_f64.powf(self.0[OUTPUT] / 20.0)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// [`places`] and a test hold.
const SEMITONES: usize = 0;
const CENTS: usize = 1;
const ENGINE: usize = 2;
const MIX: usize = 3;
const OUTPUT: usize = 4;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (SEMITONES, id::SEMITONES),
        (CENTS, id::CENTS),
        (ENGINE, id::ENGINE),
        (MIX, id::MIX),
        (OUTPUT, id::OUTPUT),
    ]
}

/// Write `values` into `chain`, all but the engine (which picks the chain).
/// The chain is all wet; the mix is the processor's, against the delayed dry.
pub fn sync(chain: &mut PitchChain, values: &Values) {
    chain.semitones = values.shift();
    chain.mix = 1.0;
}

/// The chain `values` select, at `rate` for blocks of `max_frames`: how the
/// controller makes one, and how a test makes the same one to call directly.
#[must_use]
pub fn chain(values: &Values, rate: SampleRate, max_frames: u32) -> PitchChain {
    let mut chain = PitchChain::only(values.engine());
    sync(&mut chain, values);
    chain.update(AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    });
    chain
}

/// Each engine's latency at `rate`, frames, in the contract's order.
/// Builds each engine to ask it (an allocation: the control side's).
#[must_use]
pub fn latencies(rate: SampleRate) -> Vec<u32> {
    (0..pitch::ENGINES.len())
        .map(|at| {
            let mut values = Values::default();
            values.0[ENGINE] = at as f64;
            chain(&values, rate, 1).latency().min(RING - 1) as u32
        })
        .collect()
}

/// The longest of them: the most latency it can have.
#[must_use]
pub fn latency(rate: SampleRate) -> u32 {
    latencies(rate).into_iter().max().unwrap_or(0)
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PitchError {
    #[error("the pitch shifter has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("too many new chains are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for PitchError {
    fn from(_: Busy) -> PitchError {
        PitchError::Busy
    }
}

/// The pitch shifter.
#[architect::processor(name = "pitch")]
pub struct Pitch {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Chains to play from the next block on (another engine).
    #[command(capacity = 4)]
    chains: Box<PitchChain>,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate and longest block new chains are made for, and each
    /// engine's latency.
    #[control]
    format: (SampleRate, u32),
    #[control]
    engine_latencies: Vec<u32>,
    /// Replaced chains, back to the control side to be freed.
    returns: GiveBack<Box<PitchChain>>,
    #[control]
    collector: Collector<Box<PitchChain>>,
    chain: Box<PitchChain>,
    /// The values the processor plays.
    playing: Values,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    /// Its latency: the engine playing's.
    declared: usize,
    /// In a graph: the latency compensated, and a chain waiting for it.
    granted: Option<u32>,
    waiting: Option<Box<PitchChain>>,
    /// The shifted sound and the dry, left and right, per frame: each read
    /// back to land `declared` frames after it went in.
    ring: Vec<[f64; 4]>,
    ring_at: usize,
    /// What its envelopes hold.
    automated: Automated,
    /// The mix and the output on their way to where they're set.
    glides: [Glide; 2],
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Pitch {
    /// A pitch shifter at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the contract's: no shift, Spectral).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (PitchController, PitchProcessor) {
        Pitch::with_values(Values::default(), rate, max_frames)
    }

    /// A pitch shifter with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (PitchController, PitchProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let frames = max_frames as usize;
        let chain = chain(&values, rate, max_frames);
        let declared = chain.latency().min(RING - 1);
        let (tap, shown) = sides::sides(f64::from(rate.hz()));
        Pitch::pair(
            (values, pitch::parameters()),
            (rate, max_frames),
            latencies(rate),
            returns,
            collector,
            Box::new(chain),
            values,
            vec![0.0; frames],
            vec![0.0; frames],
            declared,
            None,
            None,
            vec![[0.0; 4]; RING],
            0,
            Automated::new(pitch::parameters()),
            [Glide::new(f64::from(rate.hz())); 2],
            shown,
            tap,
        )
    }
}

impl PitchController {
    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`PitchError::NoSuchParameter`] for an id the contract doesn't have;
    /// [`PitchError::Busy`] when another engine's chain can't be sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), PitchError> {
        let (mut values, at) = {
            let held = self.held.lock();
            let at = held
                .1
                .iter()
                .position(|p| p.id == *id)
                .ok_or_else(|| PitchError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), PitchError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(PitchError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    ///
    /// # Errors
    ///
    /// [`PitchError::Busy`] when another engine's chain can't be sent yet.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), PitchError> {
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

    /// The latency the values as last set ask for: their engine's.
    #[must_use]
    pub fn latency(&self) -> u32 {
        let at = self.held.lock().0.0[ENGINE].round().max(0.0) as usize;
        let latencies = self.engine_latencies.lock();
        latencies.get(at).or(latencies.last()).copied().unwrap_or(0)
    }

    /// The most latency it can have: the longest engine's.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        self.engine_latencies.lock().iter().copied().max().unwrap_or(0)
    }

    /// Take `values`: a new chain first if they pick another engine.
    fn apply(&self, values: Values) -> Result<(), PitchError> {
        let before = self.held.lock().0;
        if values == before {
            return Ok(());
        }
        if values.engine() != before.engine() {
            let (rate, max_frames) = *self.format.lock();
            let mut collector = self.collector.lock();
            collector.reserve()?;
            // `reserve` keeps the chains in flight within the queue's capacity.
            let _ = self.send_chains(Box::new(chain(&values, rate, max_frames)));
        }
        self.held.lock().0 = values;
        self.set_values(values);
        Ok(())
    }
}

impl Processor for PitchProcessor {
    fn restart_dynamics(&mut self, rolling: bool) {
        if rolling {
            return;
        }
        self.chain.reset();
        self.ring.fill([0.; 4]);
        self.ring_at = 0;
    }

    fn name(&self) -> &'static str {
        "pitch"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// The engine playing's.
    fn latency(&self) -> u32 {
        self.declared as u32
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.take_waiting();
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
        // The values first: a chain they pick was sent before them.
        if self.values.updated() | self.automated.moved() {
            self.playing = *self.values.read();
            // The engine is another chain, the control side's to send.
            let engine = self.playing.0[ENGINE];
            self.automated.over(&mut self.playing.0, |next| next[ENGINE] == engine);
        }
        while let Some(chain) = self.chains.pop() {
            match self.granted {
                // In a graph: it waits for its latency to be compensated.
                Some(_) => {
                    if let Some(older) = self.waiting.replace(chain) {
                        self.returns.give(older);
                    }
                }
                None => self.play(chain),
            }
        }
        self.take_waiting();
        sync(&mut self.chain, &self.playing);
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
        self.chain.process(&mut self.left[..frames], &mut self.right[..frames]);
        // The shifted sound waits what its engine is short of the declared
        // latency; the dry (read from the input again: the chain shifted the
        // copy) the whole of it.
        let wet_back = self.declared.saturating_sub(self.chain.latency());
        let (mix, gain) = (self.playing.0[MIX], self.playing.output_gain());
        for k in 0..frames {
            let dry = [f64::from(input.channel(0)[k]), f64::from(input.channel(1.min(last))[k])];
            self.ring[self.ring_at] = [self.left[k], self.right[k], dry[0], dry[1]];
            let [wet_left, wet_right, ..] = self.ring[(self.ring_at + RING - wet_back) & (RING - 1)];
            let [.., dry_left, dry_right] = self.ring[(self.ring_at + RING - self.declared) & (RING - 1)];
            self.ring_at = (self.ring_at + 1) & (RING - 1);
            let [mixes, gains] = &mut self.glides;
            let (mix, gain) = (mixes.next(mix), gains.next(gain));
            self.left[k] = (wet_left - dry_left).mul_add(mix, dry_left) * gain;
            self.right[k] = (wet_right - dry_right).mul_add(mix, dry_right) * gain;
        }
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32;
                }
            }
        }
        if self.tap.is_watched() {
            self.tap.before(input.channel(0)[..frames].iter().copied());
            self.tap.after(self.left[..frames].iter().map(|sample| *sample as f32), frames);
        }
    }
}

impl PitchProcessor {
    /// Play `chain` from now on, at its latency; the last one goes back.
    fn play(&mut self, chain: Box<PitchChain>) {
        self.declared = chain.latency().min(RING - 1);
        let replaced = core::mem::replace(&mut self.chain, chain);
        self.returns.give(replaced);
    }

    /// The waiting chain, once its latency is the one compensated.
    fn take_waiting(&mut self) {
        if let (Some(frames), Some(waiting)) = (self.granted, self.waiting.as_ref())
            && waiting.latency().min(RING - 1) as u32 == frames
            && let Some(chain) = self.waiting.take()
        {
            self.play(chain);
        }
    }
}

#[cfg(test)]
mod tests;
