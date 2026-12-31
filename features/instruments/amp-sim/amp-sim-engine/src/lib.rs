//! The amp simulator on the engine: an amp capture (`amp-sim-dsp`'s
//! [`NamProcessor`]) then, if the rig has one, a cabinet impulse response
//! (its [`Convolver`]), as a [`processor::Processor`]. Ports `in` and `out`
//! (stereo sound: the amp hears their mono sum, and the same plays on both
//! sides), latency none (a capture is causal, the cabinet a direct
//! convolution).
//!
//! A controller/processor pair. Its parameters are the `amp-sim` contract's
//! (the amp's input and output trims; a parameter's place there is its
//! number on an effect slot). They're set through the **controller**, which
//! keeps them as plain values ([`Values`]) and publishes them; the
//! **processor** takes the newest at the start of a block and writes them
//! into the amp ([`sync`]).
//!
//! The models are data (`amp_sim::Rig`, a slot's state): the controller
//! loads them, prepares the amp for the engine's rate and longest block and
//! hands the pair over whole; the processor swaps it in at the next block
//! and sends the pair it replaces back to be freed on the control side.
//! Until it has one, its sound passes through dry.

use amp_sim::{PARAMETER_COUNT, number};
use amp_sim_dsp::{Convolver, NamProcessor};
use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
pub use dsp_core::audio::sides::Reader;
use dsp_core::audio::sides::{self, Tap};
use dsp_core::playable;
use parameters::{Automated, Normalized, Parameter, ParameterId};
use plugin_instance::{PluginEvents, PluginInstance as _};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How many rigs may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default: unity either side of the amp.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(amp_sim::parameters()) {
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
        self.0[amp_sim::position(id).expect("an amp-sim parameter")]
    }
}

/// The models a rig names, loaded: an amp, and maybe a cabinet.
pub struct Models {
    pub amp: NamProcessor,
    pub cab: Option<Convolver>,
}

impl Models {
    /// Load `rig`'s files, the amp prepared at `rate` for blocks of `max_frames`.
    ///
    /// # Errors
    ///
    /// [`AmpSimError::NotAModel`] when the amp or the cabinet doesn't load.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(rig: &amp_sim::Rig, rate: SampleRate, max_frames: u32) -> Result<Models, AmpSimError> {
        let not_a_model = |why| AmpSimError::NotAModel { why };
        let amp = NamProcessor::load(&rig.amp, f64::from(rate.hz()), max_frames as usize).map_err(not_a_model)?;
        let cab = rig
            .cab
            .as_ref()
            .map(|path| Convolver::load(path, f64::from(rate.hz())))
            .transpose()
            .map_err(not_a_model)?;
        Ok(Models { amp, cab })
    }

    /// A rig's files from their bytes (the browser's way): the amp's `.nam`
    /// and maybe the cabinet's IR, each with the name it is known by.
    ///
    /// # Errors
    ///
    /// [`AmpSimError::NotAModel`] when the amp or the cabinet doesn't load.
    pub fn from_bytes(amp: (&[u8], &str), cab: Option<(&[u8], &str)>, rate: SampleRate, max_frames: u32) -> Result<Models, AmpSimError> {
        let not_a_model = |why| AmpSimError::NotAModel { why };
        let amp = NamProcessor::from_bytes(amp.0, amp.1, f64::from(rate.hz()), max_frames as usize).map_err(not_a_model)?;
        let cab = cab
            .map(|(bytes, name)| Convolver::from_bytes(bytes, name, f64::from(rate.hz())))
            .transpose()
            .map_err(not_a_model)?;
        Ok(Models { amp, cab })
    }

    /// One block: `left` and `right` in, the amp then the cabinet, into
    /// `out_left` and `out_right`. Allocation-free.
    pub fn process(&mut self, (left, right): (&[f32], &[f32]), (out_left, out_right): (&mut [f32], &mut [f32])) {
        // A prepared capture and a convolver handed planar stereo never fail.
        let _ = self.amp.process_block(left, right, out_left, out_right, &PluginEvents::EMPTY);
        if let Some(cab) = self.cab.as_mut() {
            // The amp played the same on both sides: the cabinet hears it
            // (their mean is the amp's sound exactly) and plays in place.
            for (frame, sample) in out_left.iter_mut().enumerate() {
                let amp = *sample;
                let _ = cab.process_block(
                    &[amp],
                    &[amp],
                    core::slice::from_mut(sample),
                    &mut out_right[frame..=frame],
                    &PluginEvents::EMPTY,
                );
            }
        }
    }
}

/// Write `values` into `models`: the amp's trims. Allocation-free.
pub fn sync(models: &mut Models, values: &Values) {
    models.amp.input_gain_db = values.0[number::INPUT as usize] as f32;
    models.amp.output_gain_db = values.0[number::OUTPUT as usize] as f32;
}

/// Why a parameter wasn't set, or a rig wasn't taken.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AmpSimError {
    #[error("the amp simulator has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("a model didn't load: {why}")]
    NotAModel { why: String },
    #[error("too many rigs are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for AmpSimError {
    fn from(_: Busy) -> AmpSimError {
        AmpSimError::Busy
    }
}

/// The amp simulator: one amp and its cabinet, between trims.
#[architect::processor(name = "amp-sim")]
pub struct AmpSim {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Rigs to play from the next block on, in order.
    #[command(capacity = 4)]
    rigs: Box<Models>,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate and longest block amps are prepared for.
    #[control]
    format: (SampleRate, u32),
    /// How late the rig last handed over plays.
    #[control]
    late: u32,
    /// The rig being played.
    #[init(None)]
    playing: Option<Box<Models>>,
    /// Replaced rigs, back to the control side to be freed.
    returns: GiveBack<Option<Box<Models>>>,
    #[control]
    collector: Collector<Option<Box<Models>>>,
    /// The right side, when the output has only one.
    spare: Vec<f32>,
    /// The block as its models hear it, left and right: nothing in it that
    /// would stay in them for good (`playable`).
    heard: [Vec<f32>; 2],
    /// What its envelopes hold.
    automated: Automated,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl AmpSim {
    /// An amp simulator at `rate`, for blocks of up to `max_frames`,
    /// passing its sound through until it's handed a rig.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (AmpSimController, AmpSimProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let (tap, shown) = sides::sides(f64::from(rate.hz()));
        AmpSim::pair(
            (Values::default(), amp_sim::parameters()),
            (rate, max_frames),
            0,
            returns,
            collector,
            vec![0.0; max_frames as usize],
            core::array::from_fn(|_| vec![0.0; max_frames as usize]),
            Automated::new(amp_sim::parameters()),
            shown,
            tap,
        )
    }
}

impl AmpSimController {
    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// Play `models` from the next block on, the amp prepared here for the
    /// engine's rate and longest block, the cabinet cleared, with the
    /// parameters as set. The rig it replaces comes back here and is freed
    /// by a later call (or [`collect`](Self::collect)).
    ///
    /// # Errors
    ///
    /// [`AmpSimError::Busy`] when [`IN_FLIGHT`] rigs haven't come back yet.
    pub fn play(&self, mut models: Models) -> Result<(), AmpSimError> {
        let (rate, max_frames) = *self.format.lock();
        models.amp.reset(f64::from(rate.hz()), max_frames as usize);
        if let Some(cab) = models.cab.as_mut() {
            cab.reset();
        }
        sync(&mut models, &self.held.lock().0);
        let mut collector = self.collector.lock();
        collector.reserve()?;
        *self.late.lock() = models.amp.latency_frames();
        // `reserve` keeps the rigs in flight within the queue's capacity.
        let _ = self.send_rigs(Box::new(models));
        Ok(())
    }

    /// How many frames late the rig last handed over plays: from the moment
    /// it's sent, before the processor has it.
    #[must_use]
    pub fn latency(&self) -> u32 {
        *self.late.lock()
    }

    /// The most latency it can have with that rig: just that.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        self.latency()
    }

    /// Load `rig`'s models and play them.
    ///
    /// # Errors
    ///
    /// [`AmpSimError::NotAModel`] when one doesn't load; as [`play`](Self::play).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(&self, rig: &amp_sim::Rig) -> Result<(), AmpSimError> {
        let (rate, max_frames) = *self.format.lock();
        self.play(Models::load(rig, rate, max_frames)?)
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`AmpSimError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), AmpSimError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| AmpSimError::NoSuchParameter { id: id.clone() })?;
        held.0.0[at] = held.1[at].plain(value);
        self.set_values(held.0);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), AmpSimError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(AmpSimError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means, so a value taken
    /// off the slot goes back to the contract's default. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut held = self.held.lock();
        let mut all = Values::default();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        held.0 = all;
        self.set_values(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Free the rigs that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }
}

impl Processor for AmpSimProcessor {
    fn name(&self) -> &'static str {
        "amp-sim"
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

    fn latency(&self) -> u32 {
        self.playing.as_ref().map_or(0, |models| models.amp.latency_frames())
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut swapped = false;
        while let Some(rig) = self.rigs.pop() {
            let replaced = self.playing.replace(rig);
            self.returns.give(replaced);
            swapped = true;
        }
        if (self.values.updated() | self.automated.moved() | swapped)
            && let Some(models) = self.playing.as_deref_mut()
        {
            let mut values = *self.values.read();
            self.automated.over(&mut values.0, |_| true);
            sync(models, &values);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames()).min(input.frames()).min(self.spare.len());
        let last = input.channels().saturating_sub(1);
        let (in_left, in_right) = (&input.channel(0)[..frames], &input.channel(1.min(last))[..frames]);
        let mut channels = out.channels_mut();
        let (Some(left), right) = (channels.next(), channels.next()) else {
            return;
        };
        let left = &mut left[..frames];
        let right = match right {
            Some(right) => &mut right[..frames],
            None => &mut self.spare[..frames],
        };
        match self.playing.as_deref_mut() {
            Some(models) => {
                let [heard_left, heard_right] = &mut self.heard;
                for (heard, sound) in [(&mut heard_left[..frames], in_left), (&mut heard_right[..frames], in_right)] {
                    for (into, from) in heard.iter_mut().zip(sound) {
                        *into = playable(*from);
                    }
                }
                models.process((&heard_left[..frames], &heard_right[..frames]), (left, right));
            }
            None => {
                left.copy_from_slice(in_left);
                right.copy_from_slice(in_right);
            }
        }
        if self.tap.is_watched() {
            self.tap.before(in_left.iter().copied());
            self.tap.after(left.iter().copied(), frames);
        }
    }
}

#[cfg(test)]
mod tests;
