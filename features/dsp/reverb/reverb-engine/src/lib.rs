//! The reverb on the engine: `reverb-dsp`'s [`ReverbChain`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound), latency
//! none (its pre-delay is part of its sound, not a delay to compensate).
//!
//! A controller/processor pair. Its parameters ([`ids`], by
//! `foundation/parameters` id) are set through the **controller**, which
//! keeps them as one value ([`Settings`]) and publishes it; the
//! **processor** takes the newest at the start of a block, writes it into
//! the chain and calls `update_params`, which ramps what would zip (mix,
//! width, decay, damping) inside the chain. The chain runs in `f64`: the
//! block is copied in and out of two buffers made with the processor.
//!
//! Its algorithm is chosen when it's made ([`Reverb::new`]): switching one
//! builds a new algorithm, which allocates, so it isn't a live parameter.

pub mod ids;

use audio::Audio;
use dsp_core::audio::{AudioConfig, Processor as _};
use parameters::{Normalized, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use reverb::AlgorithmType;
use reverb_dsp::ReverbChain;
use time::{Block, SampleRate};

/// The reverb's parameters as plain values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub mix: f64,
    pub decay: f64,
    pub size: f64,
    pub predelay_ms: f64,
    pub damping: f64,
    pub width: f64,
    pub level_db: f64,
}

impl Default for Settings {
    /// Every parameter at its default.
    fn default() -> Settings {
        let mut settings = Settings {
            mix: 0.0,
            decay: 0.0,
            size: 0.0,
            predelay_ms: 0.0,
            damping: 0.0,
            width: 0.0,
            level_db: 0.0,
        };
        for parameter in ids::parameters() {
            settings.set(&parameter.id, parameter.default);
        }
        settings
    }
}

impl Settings {
    /// Set parameter `id` to the plain value `plain`; whether it's one.
    fn set(&mut self, id: &ParameterId, plain: f64) -> bool {
        let ParameterId::Name(name) = id else { return false };
        let field = match name.as_str() {
            ids::MIX => &mut self.mix,
            ids::DECAY => &mut self.decay,
            ids::SIZE => &mut self.size,
            ids::PREDELAY => &mut self.predelay_ms,
            ids::DAMPING => &mut self.damping,
            ids::WIDTH => &mut self.width,
            ids::LEVEL => &mut self.level_db,
            _ => return false,
        };
        *field = plain;
        true
    }

    /// Write these into `chain`. Allocation-free: `update_params` re-tunes,
    /// it doesn't rebuild.
    pub fn apply(&self, chain: &mut ReverbChain) {
        chain.mix = self.mix;
        chain.params.decay = self.decay;
        chain.params.size = self.size;
        chain.predelay_ms = self.predelay_ms;
        chain.params.damping = self.damping;
        chain.width = self.width;
        chain.wet_gain_db = self.level_db;
        chain.update_params();
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("the reverb has no parameter {id:?}")]
pub struct NoSuchParameter {
    pub id: ParameterId,
}

/// `algorithm`'s chain at `rate` for blocks of `max_frames`, with `settings`:
/// how the processor makes it, and how a test makes the same one to call
/// directly.
pub fn chain(algorithm: AlgorithmType, rate: SampleRate, max_frames: u32, settings: &Settings) -> ReverbChain {
    let mut chain = ReverbChain::new();
    chain.set_algorithm(algorithm);
    settings.apply(&mut chain);
    chain.update(AudioConfig {
        sample_rate: f64::from(rate.hz()),
        max_buffer_size: max_frames as usize,
    });
    chain.reset();
    chain
}

/// The reverb.
#[architect::processor(name = "reverb")]
pub struct Reverb {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Settings::default())]
    settings: Settings,
    /// The parameters as last set, kept on the control side.
    #[control]
    held: Settings,
    chain: ReverbChain,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Reverb {
    /// A reverb running `algorithm` at `rate`, for blocks of up to
    /// `max_frames`, its parameters at their defaults.
    pub fn new(algorithm: AlgorithmType, rate: SampleRate, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        let settings = Settings::default();
        let frames = max_frames as usize;
        Reverb::pair(settings, chain(algorithm, rate, max_frames, &settings), vec![0.0; frames], vec![0.0; frames])
    }

    /// A reverb playing `chain` as it's set up, for blocks of up to
    /// `max_frames`: how reverb-dsp's reference renders run through the
    /// engine. Its controller holds the defaults; the first parameter set
    /// through it writes all seven into the chain.
    pub fn with_chain(chain: ReverbChain, max_frames: u32) -> (ReverbController, ReverbProcessor) {
        let frames = max_frames as usize;
        Reverb::pair(Settings::default(), chain, vec![0.0; frames], vec![0.0; frames])
    }
}

impl ReverbController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), NoSuchParameter> {
        let parameter = ids::parameters()
            .into_iter()
            .find(|parameter| parameter.id == *id)
            .ok_or_else(|| NoSuchParameter { id: id.clone() })?;
        let mut held = self.held.lock();
        held.set(id, parameter.plain(value));
        self.set_settings(*held);
        Ok(())
    }

    /// Set parameter number `index` (an effect slot's numbering, [`ids::at`]).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), NoSuchParameter> {
        let id = ids::at(index).ok_or(NoSuchParameter {
            id: ParameterId::Number(index),
        })?;
        self.set(&id, value)
    }

    /// The parameters as last set.
    pub fn settings(&self) -> Settings {
        *self.held.lock()
    }
}

impl Processor for ReverbProcessor {
    fn name(&self) -> &'static str {
        "reverb"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() {
            let settings = *self.settings.read();
            settings.apply(&mut self.chain);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else { return };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(*from);
            }
        }
        self.chain.process(&mut self.left[..frames], &mut self.right[..frames]);
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32;
                }
            }
        }
    }
}
