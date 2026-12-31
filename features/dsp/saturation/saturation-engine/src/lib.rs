//! Studio’s saturation effect. Existing slots start on the original hardware
//! stage. Multiband slots use a bank prepared on the controller and delivered
//! with the parameter values through a latest-value buffer. Its reader only
//! borrows the plan, so retired FFT storage is freed on the controller.
//!
//! The graph grants the requested latency before a new topology starts.
//! The timeline and MIDI inputs drive musical modulation in multiband mode.

mod live;
mod multiband;
mod shape;
use audio::Audio;
use dsp_core::{Glide, playable};
pub use live::{BAND_BINS, Reader, Readings, SPECTRUM_BINS};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use saturation::profiles::{Controls, Engine, PROFILES, Profile};
use saturation::{EMPHASIS_BANDS, PARAMETER_COUNT, id};
use saturation_dsp::bluebox::Bluebox;
use saturation_dsp::deluxe::Deluxe;
use saturation_dsp::digital::DigitalStage;
use saturation_dsp::emphasis::{EmphBand, EmphShape, EmphasisEq};
use saturation_dsp::multiband::{LINEAR_PHASE_LATENCY, MAX_OVERSAMPLER_LATENCY, MultibandProcessor, PreparedMultiband, ProcessSpec};
use saturation_dsp::preamp::{ClassAPreamp, Makeup};
use saturation_dsp::profiles::{apply, bluebox_params, deluxe_params};
pub use shape::{HARMONICS, Shape, TRANSFER_POINTS};
use std::sync::Arc;
use time::{Block, SampleRate};

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(saturation::parameters()) {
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
        self.0[saturation::position(id).expect("a saturation parameter")]
    }

    /// The profile these select.
    #[must_use]
    pub fn profile(&self) -> &'static Profile {
        &PROFILES[(self.0[PROFILE].round().max(0.0) as usize).min(PROFILES.len() - 1)]
    }

    /// The panel's knobs, as the profiles take them.
    #[must_use]
    pub fn controls(&self) -> Controls {
        let v = &self.0;
        Controls {
            drive: v[DRIVE] as f32,
            bias: v[BIAS] as f32,
            sag: v[SAG] as f32,
            tilt: v[TILT] as f32,
            character_a: v[CHARACTER_A] as f32,
            character_b: v[CHARACTER_B] as f32,
            mix: v[MIX] as f32,
        }
    }

    /// The emphasis bands, as the DSP takes them.
    #[must_use]
    pub fn emphasis(&self) -> [EmphBand; EMPHASIS_BANDS] {
        core::array::from_fn(|band| {
            let at = EMPHASIS + 4 * band;
            EmphBand {
                shape: EmphShape::from_index(self.0[at].round().max(0.0) as u32),
                freq_hz: self.0[at + 1] as f32,
                gain_db: self.0[at + 2] as f32,
                q: self.0[at + 3] as f32,
            }
        })
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `saturation`'s tests fix.
const PROFILE: usize = 0;
const DRIVE: usize = 1;
const BIAS: usize = 2;
const SAG: usize = 3;
const TILT: usize = 4;
const MIX: usize = 5;
const OUTPUT: usize = 6;
const CHARACTER_A: usize = 7;
const CHARACTER_B: usize = 8;
const EMPHASIS: usize = 9;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, String)> {
    let mut places: Vec<(usize, String)> = [
        (PROFILE, id::PROFILE),
        (DRIVE, id::DRIVE),
        (BIAS, id::BIAS),
        (SAG, id::SAG),
        (TILT, id::TILT),
        (MIX, id::MIX),
        (OUTPUT, id::OUTPUT),
        (CHARACTER_A, id::CHARACTER_A),
        (CHARACTER_B, id::CHARACTER_B),
    ]
    .into_iter()
    .map(|(at, id)| (at, id.to_owned()))
    .collect();
    for band in 0..EMPHASIS_BANDS {
        for (k, base) in [id::EMPHASIS_SHAPE, id::EMPHASIS_FREQ, id::EMPHASIS_GAIN, id::EMPHASIS_Q]
            .into_iter()
            .enumerate()
        {
            places.push((EMPHASIS + 4 * band + k, saturation::band_id(base, band)));
        }
    }
    for p in saturation::multiband::multiband_parameters() {
        if let ParameterId::Name(name) = p.id {
            places.push((places.len(), name));
        }
    }
    places
}

/// One complete saturator: the old plug-in's `SatStage`, as it was.
///
/// The circuits run in `f32`, as they always have; the measured models in
/// `f64`, narrowed back to `f32` at their output, as the plug-in did.
pub struct Stage {
    rate: SampleRate,
    /// One preamp per channel: its sag envelope, DC blocker and tilt
    /// filters are all per-channel state.
    pub pre: [ClassAPreamp; 2],
    /// One quantiser per channel: the hold is state, and a shared dither
    /// sequence would collapse into the middle of the stereo image.
    pub quantiser: [DigitalStage; 2],
    /// The emphasis / de-emphasis pair, around the whole wet path.
    pub emphasis: [EmphasisEq; 2],
    /// The measured models: stereo engines, built for the rate here,
    /// because their filters and tables are designed there.
    pub deluxe: Deluxe,
    pub bluebox: Bluebox,
    /// What the last [`sync`] resolved.
    pub engine: Engine,
    pub crushing: bool,
    pub mix: f32,
    /// Output gain, linear.
    pub output: f32,
    /// The mix and the output on their way there.
    glides: [Glide; 2],
    /// The circuit's drive, bias and matched makeup on theirs: a step in the
    /// bias is a step in the sound, a note playing or not.
    knobs: [Glide; 3],
}

impl Stage {
    fn reset_filters(&mut self) {
        self.deluxe.reset();
        self.bluebox.reset();
        for pre in &mut self.pre {
            pre.reset();
        }
        for eq in &mut self.emphasis {
            eq.reset();
        }
    }

    /// A stage at `rate`, every part at its own defaults (not yet synced).
    /// Allocates (the Bluebox's tables): build it off the audio thread.
    #[must_use]
    pub fn new(rate: SampleRate) -> Stage {
        let hz = rate.hz() as f32;
        Stage {
            rate,
            pre: [ClassAPreamp::new(hz), ClassAPreamp::new(hz)],
            quantiser: [DigitalStage::new(), DigitalStage::new()],
            emphasis: [EmphasisEq::new(hz), EmphasisEq::new(hz)],
            deluxe: Deluxe::new(f64::from(hz)),
            bluebox: Bluebox::new(f64::from(hz)),
            engine: Engine::Preamp,
            crushing: false,
            mix: 1.0,
            output: 1.0,
            glides: [Glide::new(f64::from(hz)); 2],
            knobs: [Glide::new(f64::from(hz)); 3],
        }
    }

    /// How late the Bluebox plays, in frames: the stage's latency on every
    /// profile (the module's note).
    #[must_use]
    pub fn latency(&self) -> u32 {
        self.bluebox.latency() as u32
    }

    /// One block, in place. Real-time safe.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let [mixes, outputs] = &mut self.glides;
        if self.engine != Engine::Preamp {
            // A measured model is a whole stereo algorithm with its own mix
            // law (handed over in `sync`); the emphasis pair still wraps
            // what it distorts, and Output stays ours.
            for (left, right) in left.iter_mut().zip(right.iter_mut()) {
                let output = outputs.next(f64::from(self.output)) as f32;
                let el = self.emphasis[0].pre(*left);
                let er = self.emphasis[1].pre(*right);
                let (wl, wr) = match self.engine {
                    Engine::Deluxe | Engine::DeluxeParallel => self.deluxe.process(f64::from(el), f64::from(er)),
                    Engine::Bluebox { .. } | Engine::Preamp => self.bluebox.process(f64::from(el), f64::from(er)),
                };
                *left = self.emphasis[0].post(wl as f32) * output;
                *right = self.emphasis[1].post(wr as f32) * output;
            }
            return;
        }
        // Both channels have the same knobs.
        let (drive, q_point, makeup) = (self.pre[0].drive, self.pre[0].q_point, self.pre[0].makeup);
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            let [drives, biases, makeups] = &mut self.knobs;
            let on = (drives.next(f64::from(drive)) as f32, biases.next(f64::from(q_point)) as f32);
            let gain = match makeup {
                Makeup::Matched(gain) => Makeup::Matched(makeups.next(f64::from(gain)) as f32),
                other => other,
            };
            for pre in &mut self.pre {
                (pre.drive, pre.q_point, pre.makeup) = (on.0, on.1, gain);
            }
            let mix = mixes.next(f64::from(self.mix)) as f32;
            let output = outputs.next(f64::from(self.output)) as f32;
            for (channel, sample) in [left, right].into_iter().enumerate() {
                let dry = *sample;
                // Emphasis in, the stage, the quantiser, de-emphasis out,
                // and only then the mix: the pair shapes what distorts and
                // is net-flat around it.
                let emphasised = self.emphasis[channel].pre(dry);
                let mut wet = self.pre[channel].process_wet(channel, emphasised);
                if self.crushing {
                    wet = self.quantiser[channel].process(channel, wet);
                }
                wet = self.emphasis[channel].post(wet);
                *sample = (wet - dry).mul_add(mix, dry) * output;
            }
        }
        for pre in &mut self.pre {
            (pre.drive, pre.q_point, pre.makeup) = (drive, q_point, makeup);
        }
    }
}

/// Write `values` into `stage`: the plug-in's `SatStage::sync`.
/// Allocation-free: everything it calls re-tunes, nothing rebuilds.
pub fn sync(stage: &mut Stage, values: &Values) {
    let profile = values.profile();
    let controls = values.controls();
    let bands = values.emphasis();
    for emphasis in &mut stage.emphasis {
        if *emphasis.bands() != bands {
            emphasis.set_bands(&bands);
        }
    }
    // The makeup calibrates at the level the shaper sees, which the
    // emphasis raises like the tilt does: before `apply`, which refreshes it.
    let sigma_gain = stage.emphasis[0].sigma_gain();
    for (pre, quantiser) in stage.pre.iter_mut().zip(stage.quantiser.iter_mut()) {
        pre.set_emphasis_sigma_gain(sigma_gain);
        apply(profile, &controls, pre, quantiser);
    }
    // The measured models take the same knobs through their own mapping.
    match profile.engine {
        Engine::Deluxe | Engine::DeluxeParallel => {
            stage.deluxe.align_parallel(profile.engine == Engine::DeluxeParallel);
            stage.deluxe.set(deluxe_params(&controls));
        }
        Engine::Bluebox { sat_freq, alt_tube } => stage.bluebox.set(bluebox_params(&controls, sat_freq, alt_tube)),
        Engine::Preamp => {}
    }
    stage.crushing = profile.voicing.digital && !stage.quantiser[0].is_transparent();
    stage.engine = profile.engine;
    stage.mix = controls.mix;
    stage.output = 10.0_f32.powf(values.0[OUTPUT] as f32 / 20.0);
}

/// The stage `values` select, at `rate`: how the pair makes one, and how a
/// test makes the same one to call directly.
#[must_use]
pub fn stage(values: &Values, rate: SampleRate) -> Stage {
    let mut stage = Stage::new(rate);
    sync(&mut stage, values);
    stage
}

/// The latency `values`' profile has, given the Bluebox's: the Bluebox's
/// on a Bluebox and the dry return delay on Deluxe Parallel.
#[must_use]
pub fn latency_of(values: &Values, bluebox: u32) -> u32 {
    if matches!(values.profile().engine, Engine::Bluebox { .. }) {
        bluebox
    } else if values.profile().engine == Engine::DeluxeParallel {
        saturation_dsp::deluxe::PARALLEL_LATENCY as u32
    } else {
        0
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SaturationError {
    #[error("the saturator has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The saturator.
#[architect::processor(name = "saturation")]
pub struct Saturation {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(None)]
    values: Option<(Values, Option<PreparedMultiband>)>,
    #[control]
    spec: ProcessSpec,
    bands: Box<MultibandProcessor>,
    clock: multiband::Clock,
    /// What its envelopes hold, and the values last taken without it.
    automated: Automated,
    set: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// What's measured while a panel reads it.
    #[control]
    control_live: Arc<live::Live>,
    live: Arc<live::Live>,
    /// The Bluebox's latency, for the controller to say a profile's.
    #[control]
    bluebox_latency: u32,
    stage: Box<Stage>,
    /// The Bluebox's latency; the values last taken, and those playing (the
    /// last profile, while a graph hasn't compensated a new one's latency).
    bluebox: u32,

    playing: Values,
    /// The latency a graph compensates; `None` run by hand.
    granted: Option<u32>,
    /// The block, left and right.
    left: Vec<f32>,
    right: Vec<f32>,
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<transport::Timeline>("timeline"),
    Port::input::<midi::Midi>("midi"),
    Port::input::<Audio>("key"),
    Port::output::<Audio>("out"),
];

impl Saturation {
    /// A saturator at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the contract's: a triode).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (SaturationController, SaturationProcessor) {
        Saturation::with_values(Values::default(), rate, max_frames)
    }

    /// A saturator with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (SaturationController, SaturationProcessor) {
        Saturation::assemble(values, values, stage(&values, rate), max_frames, false)
    }

    /// A saturator playing `stage` as it's set up: how saturation-dsp's
    /// reference renders run through the engine. Its controller holds the
    /// defaults; the first value set through it writes them all in.
    #[must_use]
    pub fn with_stage(stage: Stage, max_frames: u32) -> (SaturationController, SaturationProcessor) {
        // A stage made elsewhere plays its own engine: its latency is that engine's.
        let playing = stage_values(&stage).unwrap_or_default();
        Saturation::assemble(Values::default(), playing, stage, max_frames, false)
    }

    /// The live panel subscribes by project block id.
    pub fn insert(rate: SampleRate, max_frames: u32, slot: &str) -> (SaturationController, SaturationProcessor) {
        let (controller, mut processor) = Self::new(rate, max_frames);
        processor.bands.monitor(slot);
        (controller, processor)
    }

    /// Build the same slot for an offline export, honoring its HQ selection.
    #[must_use]
    pub fn offline(rate: SampleRate, max_frames: u32) -> (SaturationController, SaturationProcessor) {
        let values = Values::default();
        Self::assemble(values, values, stage(&values, rate), max_frames, true)
    }

    fn assemble(
        values: Values,
        playing: Values,
        stage: Stage,
        max_frames: u32,
        offline: bool,
    ) -> (SaturationController, SaturationProcessor) {
        let bluebox = stage.latency();
        let frames = max_frames as usize;
        let spec = ProcessSpec::new(f64::from(stage.rate.hz()), frames.max(1))
            .expect("engine sample rate")
            .with_offline(offline);
        let prepared = playing.config().prepare(spec).expect("valid slot parameters");
        let bands = MultibandProcessor::new(&prepared).expect("prepared filters");
        let live = Arc::new(live::Live::new(spec.sample_rate));
        Saturation::pair(
            spec,
            Box::new(bands),
            multiband::Clock::default(),
            Automated::new(saturation::parameters()),
            playing,
            (values, saturation::parameters()),
            Arc::clone(&live),
            live,
            bluebox,
            Box::new(stage),
            bluebox,
            playing,
            None,
            vec![0.0; frames],
            vec![0.0; frames],
        )
    }
}

impl SaturationController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`SaturationError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), SaturationError> {
        let mut values = self.held.lock().0;
        let at = self.place(id)?;
        values.0[at] = self.held.lock().1[at].plain(value);
        self.apply(values);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), SaturationError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(SaturationError::NoSuchParameter {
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
        let mut all = Values::default();
        {
            let held = self.held.lock();
            for (index, value) in values {
                if let Some(parameter) = held.1.get(index as usize) {
                    all.0[index as usize] = parameter.plain(value);
                }
            }
        }
        self.apply(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Requested latency for the current rendering mode.
    #[must_use]
    pub fn latency(&self) -> u32 {
        let values = self.held.lock().0;
        if values.multiband() {
            let c = values.config();
            let (os, hq) = c.offline_oversampling.resolve(c.oversampling, self.spec.lock().offline);
            return (saturation_dsp::multiband::crossover_latency(c.band_count, c.crossover_mode)
                + saturation_dsp::multiband::oversampler_latency(os, hq)) as u32;
        }
        latency_of(&values, *self.bluebox_latency.lock())
    }

    /// Storage bound for linear phase plus the longest offline oversampler.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        (LINEAR_PHASE_LATENCY + MAX_OVERSAMPLER_LATENCY) as u32
    }

    fn place(&self, id: &ParameterId) -> Result<usize, SaturationError> {
        self.held
            .lock()
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| SaturationError::NoSuchParameter { id: id.clone() })
    }

    fn apply(&self, values: Values) {
        if values == self.held.lock().0 {
            return;
        }
        self.held.lock().0 = values;
        let prepared = values
            .multiband()
            .then(|| values.config().prepare(*self.spec.lock()).expect("bounded contract values"));
        self.set_values(Some((values, prepared)));
    }
}

impl Processor for SaturationProcessor {
    fn restart_dynamics(&mut self, rolling: bool) {
        self.bands.reset();
        if !rolling {
            self.stage.reset_filters();
            let glide = Glide::new(f64::from(self.stage.rate.hz()));
            self.stage.glides.fill(glide);
            self.stage.knobs.fill(glide);
            for quantiser in &mut self.stage.quantiser {
                quantiser.restart();
            }
        }
    }
    fn skip_bypassed(&mut self, entering: bool) -> bool {
        if self.live.is_watched() || self.values.updated() || self.automated.holds() || self.stage.crushing {
            return false;
        }
        if entering {
            self.live.rest();
            self.bands.reset();
            self.stage.reset_filters();
        }
        true
    }

    fn name(&self) -> &'static str {
        "saturation"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// The profile's it plays (the module's note).
    fn latency(&self) -> u32 {
        if self.playing.multiband() {
            self.bands.latency() as u32
        } else {
            latency_of(&self.playing, self.bluebox)
        }
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    // The slot supplies the current block's normalized lane values in order.
    // Coalesce them before updating the smoothers. The first six controls
    // describe the prepared topology and require graph latency negotiation.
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
        if self.values.updated() {
            self.follow();
        }
        if self.automated.moved() {
            self.play_automation();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = playable(*from);
            }
        }
        let watched = self.live.is_watched();
        if watched {
            self.live.enter(&self.left[..frames], &self.right[..frames]);
        } else {
            self.live.rest();
        }
        self.bands.keep_bands(watched);
        if self.playing.multiband() {
            self.clock.play(
                &mut self.bands,
                inputs,
                f64::from(block.rate.hz()),
                &mut self.left[..frames],
                &mut self.right[..frames],
            );
        } else {
            self.stage.process(&mut self.left[..frames], &mut self.right[..frames]);
        }
        if watched {
            let bands = self.playing.multiband().then_some(&*self.bands);
            self.live.leave(&self.left[..frames], &self.right[..frames], &self.playing, bands);
        }
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                out.channel_mut(channel)[..frames].copy_from_slice(&buffer[..frames]);
            }
        }
    }
}

impl SaturationProcessor {
    /// Play the values last taken; in a graph, a profile whose latency
    /// isn't the one compensated waits, the last one playing on.
    fn follow(&mut self) {
        self.playing = self.set;
        self.take_values();
        self.set = self.playing;
        if self.automated.holds() {
            self.play_automation();
        }
    }

    /// Play the values taken with what the envelopes hold over them.
    fn play_automation(&mut self) {
        let mut next = self.set;
        // What changes the latency, or how the bands are split, is the control
        // side's to work out: not from an envelope.
        let (set, bluebox) = (self.set, self.bluebox);
        self.automated.over(&mut next.0, |next| {
            let next = Values(*next);
            next.multiband() == set.multiband()
                && if set.multiband() {
                    split(&next) == split(&set)
                } else {
                    latency_of(&next, bluebox) == latency_of(&set, bluebox)
                }
        });
        if next.multiband() {
            self.bands.automate(&next.config());
        } else {
            sync(&mut self.stage, &next);
        }
        self.playing = next;
    }

    fn take_values(&mut self) {
        let Some((values, prepared)) = self.values.read() else { return };
        let mut next = *values;
        if let Some(plan) = prepared {
            if self.granted.is_none_or(|frames| frames == plan.latency() as u32) && next != self.playing {
                if !self.playing.multiband() {
                    self.bands.reset();
                }
                self.bands.apply(plan);
                self.playing = next;
            }
            return;
        }
        if let Some(frames) = self.granted
            && latency_of(&next, self.bluebox) != frames
        {
            if self.playing.multiband() {
                return;
            }
            next.0[PROFILE] = self.playing.0[PROFILE];
        }
        if next != self.playing {
            sync(&mut self.stage, &next);
            self.playing = next;
        }
    }
}

/// The multiband's settings only a plan made by the control side changes.
fn split(values: &Values) -> (&[f64], &[f64]) {
    use saturation::{LEGACY_PARAMETER_COUNT as FIRST, multiband};
    (
        &values.0[FIRST..FIRST + 6],
        &values.0[FIRST + multiband::SPLIT_SLOPES..FIRST + multiband::COLOR],
    )
}

/// Values with a profile on the engine a stage made by hand plays, as far
/// as its latency goes (the first profile on that engine).
fn stage_values(stage: &Stage) -> Option<Values> {
    let at = PROFILES
        .iter()
        .position(|p| core::mem::discriminant(&p.engine) == core::mem::discriminant(&stage.engine))?;
    let mut values = Values::default();
    values.0[PROFILE] = at as f64;
    Some(values)
}

#[cfg(test)]
mod tests;
