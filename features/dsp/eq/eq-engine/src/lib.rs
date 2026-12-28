//! The EQ on the engine: one stage of the FTS EQ plug-in (the parametric
//! engine, `eq-dsp`'s `CanonicalEq`, or one of its hardware models, then
//! its output gain) as a [`processor::Processor`], ports `in` and `out`
//! (stereo sound).
//!
//! A controller/processor pair. Its parameters are the `eq` contract's
//! (`eq::parameters()`: their ids, ranges and defaults; a parameter's place
//! there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as one value ([`Values`]) and publishes
//! it; the **processor** takes the newest at the start of a block and
//! writes it into the stage ([`sync`], the plug-in shell's `EqStage::sync`
//! at `6985ad98f`). Nothing the EQ does on a parameter change allocates
//! (`tests/play.rs` measures every parameter of every model), so nothing is
//! built on the control side.
//!
//! Hosts opt into the second audio input before graph construction.
//! Analyzer FFTs and instance discovery run on the control side.

mod automation;
mod live;
mod surround;
use audio::Audio;
use automation::{Automation, Edit, Schedule, Settings};
use dsp_core::playable;
use eq::{BAND_PARAMETERS, BANDS, BYPASS_START, STAGE_PARAMETERS};
use eq_dsp::analyzer::{Analyzer, AudioFeed, InstanceId, sharing};
pub use live::{Reader, Readings, SPECTRUM_BINS};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
pub use surround::Layout;
use time::{Block, SampleRate};

/// Every parameter's plain value, in the contract's order (`eq-dsp`'s
/// [`eq_dsp::stage::Values`]: the stage's mapping lives there, shared with
/// a Signal chain's `eq` block).
pub type Values = eq_dsp::stage::Values;
/// One stage: every model's processor, the one it names playing, then the
/// output gain ([`eq_dsp::stage::Stage`]).
pub type Stage = eq_dsp::stage::Stage;

/// The stage `values` select, at `rate` for blocks of `max_frames`: how the
/// processor starts, and how a test makes the same one to call directly.
#[must_use]
pub fn stage(values: &Values, rate: SampleRate, max_frames: u32) -> Stage {
    eq_dsp::stage::stage(values, rate, max_frames)
}

/// Where the model, character, and phase-mode parameters are among the values.
const MODEL: usize = 0;
const CHARACTER: usize = 6;
const AUTO_RANGE: usize = STAGE_PARAMETERS + BANDS * BAND_PARAMETERS;
const PHASE_MODE: usize = AUTO_RANGE + 1;
const LINEAR_PHASE_RES: usize = AUTO_RANGE + 2;

/// A toggle's value read as on.
fn on(value: f64) -> bool {
    value > 0.5
}

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

/// The latency `values` ask for at `rate`, given the spectral engine's:
/// phase mode latency (Zero = 0, Natural = 37, Linear = resolution's latency)
/// plus nonlinear character oversampling (37 for Subtle/Warm)
/// plus the STFT's when any band is on, spectral and with a range, else none.
#[must_use]
pub fn latency_of(values: &Values, spectral: u32, rate: f64) -> u32 {
    if values.model() != 0 {
        return 0;
    }
    let v = &values.0;
    let phase_mode = eq_dsp::PhaseMode::from_params(index(v[PHASE_MODE]), index(v[LINEAR_PHASE_RES]));
    let phase = match phase_mode {
        eq_dsp::PhaseMode::ZeroLatency => 0,
        eq_dsp::PhaseMode::NaturalPhase => eq_dsp::runtime::oversampler::LATENCY_4X as u32,
        eq_dsp::PhaseMode::LinearPhase(res) => res.latency_samples(rate) as u32,
    };
    let character = if index(v[CHARACTER]) > 0 {
        eq_dsp::runtime::oversampler::LATENCY_4X as u32
    } else {
        0
    };
    let band = |b: usize, field: usize| v[STAGE_PARAMETERS + b * BAND_PARAMETERS + field];
    let in_path = (0..BANDS).any(|b| values.sounds(b) && on(band(b, 12)) && band(b, 7).abs() > 1.0e-3);
    phase.saturating_add(character).saturating_add(if in_path { spectral } else { 0 })
}

/// `taken` with what decides the latency (the model, character, phase mode,
/// linear-phase resolution, and each band's on, bypass, range and spectral switch)
/// as `playing` has it: what plays while a graph hasn't compensated `taken`'s latency.
fn held_back(taken: &Values, playing: &Values) -> Values {
    let mut next = *taken;
    next.0[MODEL] = playing.0[MODEL];
    next.0[CHARACTER] = playing.0[CHARACTER];
    next.0[PHASE_MODE] = playing.0[PHASE_MODE];
    next.0[LINEAR_PHASE_RES] = playing.0[LINEAR_PHASE_RES];
    for b in 0..BANDS {
        for field in [0, 7, 12] {
            let at = STAGE_PARAMETERS + b * BAND_PARAMETERS + field;
            next.0[at] = playing.0[at];
        }
        next.0[BYPASS_START + b] = playing.0[BYPASS_START + b];
    }
    next
}

/// The spectral engine's latency at `rate` for blocks of `max_frames`:
/// a stage with one spectral band, asked (an allocation: the control side's).
#[must_use]
pub fn spectral_latency(rate: SampleRate, max_frames: u32) -> u32 {
    let mut values = Values::default();
    for (field, value) in [(0, 1.0), (7, -6.0), (12, 1.0)] {
        values.0[STAGE_PARAMETERS + field] = value;
    }
    stage(&values, rate, max_frames).latency()
}

/// Write `values` into `stage` ([`eq_dsp::stage::sync`]).
pub fn sync(stage: &mut Stage, values: &Values) {
    eq_dsp::stage::sync(stage, values);
}

/// Where the stage reads each model's first parameter, checked against the
/// contract's ids by a test ([`eq_dsp::stage::places`]).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    eq_dsp::stage::places()
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EqError {
    #[error("the EQ has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("automation queue is full")]
    Busy,
    #[error("automation must be scheduled in frame order")]
    OutOfOrder,
    #[error("unknown parameter or change requires graph compensation")]
    NotAutomatable,
}

/// The EQ.
#[architect::processor(name = "eq")]
pub struct Eq {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Settings::new(Values::default()))]
    values: Settings,
    #[command(capacity = 1024)]
    edits: Edit,
    #[control]
    schedule_state: Schedule,
    #[control]
    control_events: Arc<Automation>,
    events: Arc<Automation>,
    parameters: Vec<Parameter>,
    previous: Settings,
    pending: Option<Edit>,
    /// The slot sends one lane at a time, before this block runs.
    lane_edits: Vec<Edit>,
    /// The parameters its envelopes hold.
    laned: [bool; eq::PARAMETER_COUNT],
    midi_input: bool,
    #[control]
    routing: Option<Arc<surround::Routing>>,
    surround: Option<surround::Surround>,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Settings, Vec<Parameter>),
    /// The spectral engine's latency and sample rate, for both sides to say a value's latency.
    #[control]
    control_latency_info: (u32, f64),
    #[control]
    analyzer: Arc<Analyzer>,
    #[control]
    live: Arc<live::Bands>,
    bands: Arc<live::Bands>,
    feed: AudioFeed,
    meter: Vec<f32>,
    key: Option<[Vec<f64>; 2]>,
    spectral: u32,
    rate: f64,
    stage: Box<Stage>,
    /// Its latency: the values playing's.
    declared: u32,
    /// The values last taken, those playing (held back while a graph
    /// hasn't compensated their latency), and the latency compensated
    /// (`None` run by hand: a change is heard at once).
    taken: Values,
    playing: Values,
    granted: Option<u32>,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
}

const MIDI_PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<midi::Midi>("midi"),
    Port::output::<Audio>("out"),
];
const BOTH_PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::input::<midi::Midi>("midi"),
    Port::output::<Audio>("out"),
];
const KEYED_PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::output::<Audio>("out"),
];
const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Eq {
    /// An EQ at `rate`, for blocks of up to `max_frames`, its parameters at
    /// their defaults (the contract's: two flat shelves).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        Eq::with_values(Values::default(), rate, max_frames)
    }

    /// Prepare an insert before the first callback. Numeric slot keys store
    /// normalized values, while named Signal controls store plain units.
    #[must_use]
    pub fn from_slot(params: &std::collections::BTreeMap<String, f64>, rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        let mut values = Values::default();
        for (i, parameter) in eq::parameters().iter().enumerate() {
            let ParameterId::Name(key) = &parameter.id else { continue };
            let position = params
                .get(key)
                .map(|&value| parameter.normalize(value))
                .or_else(|| params.get(&i.to_string()).copied().map(Normalized::new));
            if let Some(position) = position {
                values.0[i] = parameter.plain(position);
            }
        }
        Self::with_values(values, rate, max_frames)
    }

    /// An EQ with `values` set from the start: its latency is theirs.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        let stage = stage(&values, rate, max_frames);
        let rate_hz = stage.parametric.sample_rate();
        Eq::assemble(values, values, stage, spectral_latency(rate, max_frames), rate_hz, max_frames)
    }

    /// An EQ playing `stage` as it's set up: how eq-dsp's reference renders
    /// run through the engine. Its controller holds the defaults; the first
    /// value set through it writes them all into the stage.
    #[must_use]
    pub fn with_stage(stage: Stage, max_frames: u32) -> (EqController, EqProcessor) {
        let spectral = stage.parametric.spectral_latency();
        let rate_hz = stage.parametric.sample_rate();
        Eq::assemble(Values::default(), Values::default(), stage, spectral, rate_hz, max_frames)
    }

    fn assemble(values: Values, playing: Values, stage: Stage, spectral: u32, rate: f64, max_frames: u32) -> (EqController, EqProcessor) {
        let frames = max_frames as usize;
        let declared = stage.latency();
        // The stage is set already: nothing is published until a value is set.
        // Keep engine-generated IDs separate from low, host-supplied plugin IDs.
        static NEXT_ID: AtomicU64 = AtomicU64::new(1 << 63);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (analyzer, feed) = Analyzer::new(id, rate as f32);
        analyzer.set_label(&format!("EQ {}", id - (1 << 63) + 1));
        let events = Arc::new(Automation::new());
        let settings = Settings::new(values);
        let bands = Arc::new(live::Bands::new());
        let pair = Eq::pair(
            Schedule::default(),
            events.clone(),
            events,
            eq::parameters(),
            settings,
            None,
            Vec::with_capacity(frames * eq::PARAMETER_COUNT),
            [false; eq::PARAMETER_COUNT],
            false,
            None,
            None,
            (settings, eq::parameters()),
            (spectral, rate),
            analyzer,
            Arc::clone(&bands),
            bands,
            feed,
            vec![0.0; frames],
            None,
            spectral,
            rate,
            Box::new(stage),
            declared,
            playing,
            playing,
            None,
            vec![0.0; frames],
            vec![0.0; frames],
        );
        pair.0.attach_controls(id);
        pair
    }
}

impl EqController {
    /// Tick this handle on the display thread, including when publishing to a peer.
    pub fn analyzer(&self) -> Arc<Analyzer> {
        Arc::clone(&self.analyzer.lock())
    }

    /// Available comparison sources, excluding this processor.
    pub fn instances(&self) -> Vec<(InstanceId, String)> {
        let mut instances = sharing::list_others(self.analyzer().id());
        instances.sort_by_key(|entry| entry.0);
        instances
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`EqError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), EqError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| EqError::NoSuchParameter { id: id.clone() })?;
        let plain = held.1[at].plain(value);
        held.0.update(at, plain);
        self.control_events.lock().clear(at);
        self.set_values(held.0);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), EqError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(EqError::NoSuchParameter {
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
        let values = self.held.lock().0.values;
        self.control_events.lock().read(values)
    }

    /// The latency the values as last set ask for: phase mode + spectral engine's.
    #[must_use]
    pub fn latency(&self) -> u32 {
        let (spectral, rate) = *self.control_latency_info.lock();
        latency_of(&self.values(), spectral, rate)
    }

    /// The most latency it can have: Linear Phase Maximum + Character 4× OS + spectral engine's.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        let (spectral, rate) = *self.control_latency_info.lock();
        let lp_max = eq_dsp::LinearPhaseResolution::Maximum.latency_samples(rate) as u32;
        lp_max
            .saturating_add(eq_dsp::runtime::oversampler::LATENCY_4X as u32)
            .saturating_add(spectral)
    }

    fn apply(&self, values: Values) {
        let mut held = self.held.lock();
        let events = self.control_events.lock();
        for (i, v) in values.0.into_iter().enumerate() {
            held.0.update(i, v);
            events.clear(i);
        }
        self.set_values(held.0);
    }
}

impl Processor for EqProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.stage.reset();
        if let Some(bus) = &mut self.surround {
            bus.reset();
        }
    }

    fn batch(&self) -> Option<processor::Batch> {
        (self.surround.is_none() && self.stage.can_group(self.left.len())).then(|| processor::Batch::new::<Self>(Self::process_group))
    }
    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        if self.feed.is_watched()
            || self.surround.is_some()
            || self.pending.is_some()
            || !self.lane_edits.is_empty()
            || self.values.updated()
            || self.taken != self.playing
            || !self.stage.can_group(self.left.len())
        {
            return None;
        }
        self.pending = self.edits.pop();
        if self.pending.is_some() {
            return None;
        }
        Some(self)
    }

    fn skip_bypassed(&mut self, entering: bool) -> bool {
        if self.feed.is_watched() || self.surround.is_some() || !self.lane_edits.is_empty() {
            return false;
        }
        if self.pending.is_none() {
            self.pending = self.edits.pop();
        }
        if self.pending.is_some() {
            return false;
        }
        self.receive_settings();
        self.follow();
        if entering {
            self.stage.reset();
        }
        true
    }

    fn name(&self) -> &'static str {
        "eq"
    }

    fn ports(&self) -> &[Port] {
        match (self.key.is_some(), self.midi_input) {
            (true, true) => BOTH_PORTS,
            (true, false) => KEYED_PORTS,
            (false, true) => MIDI_PORTS,
            _ => PORTS,
        }
    }

    fn latency(&self) -> u32 {
        self.declared
    }

    /// The graph compensates `frames` from this block: values whose
    /// latency that is play from now.
    fn compensate(&mut self, frames: u32) {
        self.receive_settings();
        self.granted = Some(frames);
        self.follow();
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        self.queue_lane(at, index as usize, value);
    }

    fn release_automation(&mut self) {
        self.release_lanes();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.receive_settings();
        self.follow();
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        if input.channels() == 0 {
            return;
        }
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames()).min(input.frames());
        if let Some(bus) = &mut self.surround {
            bus.load(input, frames);
        }
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(playable(*from));
            }
        }
        // Nobody reading the analyser: nothing is measured for it.
        let watched = self.feed.is_watched();
        let meter = &mut self.meter[..frames];
        let left = &mut self.left[..frames];
        let right = &mut self.right[..frames];
        if watched {
            if self.surround.is_some() {
                meter.fill(0.);
                for ch in 0..input.channels() {
                    for (v, x) in meter.iter_mut().zip(input.channel(ch)) {
                        *v += *x / input.channels() as f32;
                    }
                }
            } else {
                downmix(meter, left, right);
            }
            self.feed.push_pre(meter);
        }
        let key = self.key.as_mut().and_then(|[kl, kr]| {
            let source = inputs.get::<Audio>(1)?;
            if source.channels() == 0 || source.frames() < frames {
                return None;
            }
            let (kl, kr) = (&mut kl[..frames], &mut kr[..frames]);
            for (dst, channel) in [(&mut *kl, 0), (&mut *kr, 1.min(source.channels() - 1))] {
                for (sample, &x) in dst.iter_mut().zip(source.channel(channel)) {
                    *sample = f64::from(playable(x));
                }
            }
            if watched {
                downmix(meter, kl, kr);
                self.feed.push_sidechain(meter);
            }
            Some(())
        });
        let midi = if self.midi_input {
            inputs
                .get::<midi::Midi>(1 + usize::from(self.key.is_some()))
                .map_or(&[][..], |m| m.as_slice())
        } else {
            &[]
        };
        self.render(block, frames, key.is_some(), midi);
        let meter = &mut self.meter[..frames];
        if watched {
            let stage = self.surround.as_ref().map_or(&*self.stage, surround::Surround::front);
            self.bands.publish(stage, frames);
        }
        if let Some(bus) = &self.surround {
            bus.write(out, frames, meter);
        } else if watched {
            downmix(meter, &self.left[..frames], &self.right[..frames]);
        }
        if watched {
            self.feed.push_post(meter);
            self.feed.played(frames as u32);
        }
        if self.surround.is_some() {
            return;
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

fn downmix(meter: &mut [f32], left: &[f64], right: &[f64]) {
    for ((dst, l), r) in meter.iter_mut().zip(left).zip(right) {
        *dst = ((l + r) * 0.5) as f32;
    }
}

impl EqProcessor {
    /// Enable a frame-stamped MIDI input before graph construction.
    pub fn with_midi(mut self) -> Self {
        self.midi_input = true;
        self
    }

    /// Call before the graph inspects ports. With this input wired, silence
    /// is a silent key, distinct from an absent key.
    pub fn with_sidechain(mut self) -> Self {
        self.key = Some(std::array::from_fn(|_| vec![0.0; self.left.len()]));
        self
    }

    /// Play the values last taken; in a graph, what decides the latency
    /// waits (as it plays now) until the graph compensates theirs.
    fn follow(&mut self) {
        let next = match self.granted {
            Some(frames) if latency_of(&self.taken, self.spectral, self.rate) != frames => held_back(&self.taken, &self.playing),
            Some(_) | None => self.taken,
        };
        if next != self.playing {
            sync(&mut self.stage, &next);
            self.playing = next;
            self.declared = self.stage.latency();
        }
    }
}

#[cfg(test)]
mod tests;

mod group;
