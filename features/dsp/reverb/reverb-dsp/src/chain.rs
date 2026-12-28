//! Reverb chain — top-level processor with algorithm dispatch,
//! pre/post processing, mix, width, freeze, output EQ, ducker, saturation.

use dsp_core::num;

use crossbeam_channel::{Receiver, Sender, TryRecvError};
use dsp_core::audio::biquad::{Biquad, FilterType};
use dsp_core::audio::delay_line::DelayLine;
use dsp_core::audio::{AudioConfig, Processor};

use crate::algorithm::EngineTraits;
use crate::algorithm::{
    AlgorithmParams, AlgorithmType, BloomParams, ChamberParams, ChoraleParams, CloudParams, ConvolutionModParams, HallParams,
    ImpulseParams, IrSlot, MagnetoParams, NonLinearParams, ReverbAlgorithm, ReverbVoice, ShimmerParams, SpringParams, SwellType,
};
use crate::algorithms;
use crate::gate::Gate;
use crate::ir::engine::{ProcessedIr, ReshapeJob};
use crate::ir::prepared::PreparedIrPair;
use crate::post_eq::PostEq;
use crate::spectra::SpectraTap;
use crate::tail::Tail;
use dsp_core::audio::envelope::EnvelopeFollower;
use dsp_core::audio::smoothing::ParamSmoother;
use dsp_core::modulation::{EnvFollower, Modulator, TransportInfo};

use crate::primitives::saturation::Saturator;
use crate::primitives::tilt_eq::TiltEq;

/// `BigSky` MX INFINITE footswitch behavior (per-preset `Inf Mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InfiniteMode {
    /// Capture and sustain the current reverb; new playing stays dry.
    #[default]
    Freeze,
    /// Sustain indefinitely while new input keeps entering the wash.
    Infinite,
    /// Footswitch disabled.
    Off,
}

/// The chain's copyable parameter surface — everything `BigSky` MX
/// "copy settings" carries between dual slots (NOT the algorithm
/// selection or internal state).
///
/// One list, used by both [`ReverbChain::param_surface`] and
/// [`ReverbChain::apply_surface`], so a new chain param only needs
/// adding here to travel.
#[derive(Debug, Clone, Copy)]
pub struct ChainParamSurface {
    pub params: AlgorithmParams,
    pub conv_mod: ConvolutionModParams,
    pub shimmer: ShimmerParams,
    pub cloud: CloudParams,
    pub bloom: BloomParams,
    pub chorale: ChoraleParams,
    pub chamber: ChamberParams,
    pub spring: SpringParams,
    pub voice: ReverbVoice,
    pub hall: HallParams,
    pub magneto: MagnetoParams,
    pub nonlinear: NonLinearParams,
    pub predelay_ms: f64,
    /// Tempo-synced pre-delay: when set (in beats) and `tempo_bpm` is
    /// known, overrides `predelay_ms` (e.g. 0.25 = a 16th note).
    pub predelay_sync_beats: Option<f64>,
    pub mix: f64,
    pub wet_gain_db: f64,
    pub width: f64,
    pub pan: f64,
    pub trem_rate_hz: f64,
    pub trem_depth: f64,
    pub input_hp_freq: f64,
    pub input_lp_freq: f64,
    pub output_hp_freq: f64,
    pub output_lp_freq: f64,
    pub output_tilt_db: f64,
    pub output_tilt_pivot: f64,
    pub saturation: f64,
    pub duck_amount: f64,
    pub duck_threshold: f64,
    pub duck_attack_ms: f64,
    pub duck_release_ms: f64,
    pub freeze: bool,
    pub infinite_mode: InfiniteMode,
    pub post_eq: [PostEqBand; POST_EQ_BANDS],
    pub decay_rate: f64,
    pub gate: bool,
    pub gate_hold_ms: f64,
}

pub use crate::post_eq::{POST_EQ_BANDS, Placement, PostEqBand};

/// Longest pre-delay the chain holds, in seconds — BigSky's 1.5 s.
pub const MAX_PREDELAY_S: f64 = reverb::MAX_PREDELAY_S;

/// At or below this the input/output high-passes are off.
const HP_OFF_HZ: f64 = 20.0;
/// At or above this the input/output low-passes are off.
const LP_OFF_HZ: f64 = 19_999.0;

/// Hits [`ReverbChain::trigger_at`] takes in one block.
pub const MAX_TRIGGERS: usize = 16;

/// Where the pre-delay is read. Turned (or its tempo moved), it fades from
/// one place to the other: a jump from one to the other clicks.
struct Read {
    now: usize,
    next: usize,
    /// How far from `now` to `next`, 0 to 1.
    share: f64,
    step: f64,
    started: bool,
}

impl Read {
    /// How long the fade takes, seconds.
    const SECONDS: f64 = 0.01;

    fn new(rate: f64) -> Read {
        Read {
            now: 0,
            next: 0,
            share: 0.0,
            step: (1.0 / (Self::SECONDS * rate.max(1.0))).min(1.0),
            started: false,
        }
    }

    /// For the next frame, `wanted` set: the place it's at, the one it's
    /// going to, and how much of that to play (0: it's there). One asked for
    /// on the way waits till it's there. Real-time safe.
    #[inline]
    fn next(&mut self, wanted: usize) -> (usize, usize, f64) {
        if !self.started {
            self.started = true;
            (self.now, self.next) = (wanted, wanted);
        }
        if self.now == self.next {
            if self.now == wanted {
                return (wanted, wanted, 0.0);
            }
            (self.next, self.share) = (wanted, 0.0);
        }
        self.share += self.step;
        if self.share >= 1.0 {
            self.now = self.next;
            return (self.now, self.now, 0.0);
        }
        (self.now, self.next, self.share)
    }
}

/// Full reverb processing chain.
///
/// Signal flow:
///   Input → Input HP/LP → Pre-Delay → Algorithm (with freeze override)
///        → Wet Saturation → Output Low/High-Cut → Tilt EQ
///        → Width → Ducker → Mix
pub struct ReverbChain {
    // Algorithm
    algorithm: Box<dyn ReverbAlgorithm>,
    /// Keyed from outside ([`Self::set_keyed`]), kept across an algorithm
    /// switch.
    keyed: bool,
    /// Hits for the next `process`, as frame offsets into it
    /// ([`Self::trigger_at`]), and where the block's sample loop is.
    triggers: [usize; MAX_TRIGGERS],
    trigger_count: usize,
    trigger_next: usize,
    trigger_frame: usize,
    algorithm_type: AlgorithmType,
    variant: usize,

    // Pre-delay (up to 500ms), one line per side: the true-stereo
    // engines (Cloud's crossfeed, the split routings) hear both inputs.
    predelay: DelayLine,
    predelay_r: DelayLine,
    predelay_samples: usize,
    predelay_at: Read,
    /// How much of the input the algorithm hears: nothing while frozen.
    let_in: dsp_core::Glide,
    /// The wet level, on its way to where it's set.
    wet_level: dsp_core::Glide,

    // Input conditioning
    input_hp: Biquad,
    input_lp: Biquad,

    // Wet-bus saturation
    sat_l: Saturator,
    sat_r: Saturator,

    // Output EQ
    output_hp: Biquad,
    output_lp: Biquad,
    tilt_l: TiltEq,
    tilt_r: TiltEq,

    // Ducker (sidechain on dry input → gain reduction on wet)
    duck_env: EnvelopeFollower,
    duck_gain: f64,   // smoothed gain reduction (1.0 = no duck, 0.0 = full duck)
    duck_smooth: f64, // sample-rate-correct one-pole coeff for duck_gain

    // Per-sample smoothing of the zipper-prone global controls.
    mix_smoother: ParamSmoother,
    width_smoother: ParamSmoother,
    pan_smoother: ParamSmoother,
    trem_depth_smoother: ParamSmoother,

    // Wet-tremolo oscillator phase (radians).
    trem_phase: f64,

    // Coefficient-level params, ramped at sub-block rate (every
    // SMOOTH_BLOCK samples) so automation doesn't step filter/feedback
    // coefficients audibly. decay/damping re-enter the algorithm via
    // set_params (allocation-free for every algorithm); tilt/saturation
    // re-tune the output stage.
    // Samples left before refreshing the coefficients. A device block
    // or a delayed timeline event can split a smoothing interval.
    smooth_left: usize,
    decay_smoother: ParamSmoother,
    damping_smoother: ParamSmoother,
    tilt_smoother: ParamSmoother,
    sat_smoother: ParamSmoother,

    // Algorithm params
    pub params: AlgorithmParams,

    /// Convolution modulation options (motion / mod sources / IR morph).
    /// Only consumed while the Convolution algorithm is active; the
    /// smoothing (ramp on `update_params`, snap on `update`) lives
    /// inside the algorithm.
    pub conv_mod: ConvolutionModParams,

    /// `BigSky` MX Impulse live shaping params (decay % / tail / attack /
    /// stretch / direction / feedback). Only consumed by Convolution.
    /// Shaping changes trigger a background re-preparation via the
    /// sender attached with [`Self::set_reshape_sender`] (or
    /// synchronously in tests via `Convolution::reprepare_now`).
    /// Reset to defaults whenever a new IR loads (mix preserved),
    /// mirroring the hardware.
    pub impulse: ImpulseParams,

    /// `BigSky` MX Shimmer params (dual shift voices + feedback mode).
    /// Only consumed by Shimmer; defaults are transparent.
    pub shimmer: ShimmerParams,
    /// `BigSky` MX Magneto params (ping pong). Only consumed by Magneto.
    pub magneto: MagnetoParams,
    /// Chamber Color (applies to the Chamber engine).
    pub chamber: ChamberParams,
    /// Spring Dwell + Number of Springs (applies to the Spring engines).
    pub spring: SpringParams,
    /// `BigSky` MX `NonLinear` params (chop / gate speed / late stage).
    /// Only consumed by `NonLinear`; defaults are transparent.
    pub nonlinear: NonLinearParams,
    /// `BigSky` MX Cloud params (Ensemble). Only consumed by Cloud;
    /// default is transparent.
    pub cloud: CloudParams,
    /// `BigSky` MX Bloom params (Harmonics). Only consumed by Bloom;
    /// default is transparent.
    pub bloom: BloomParams,
    /// `BigSky` MX Chorale params (Choir level / voice / mod
    /// randomization). Only consumed by Chorale; defaults transparent.
    pub chorale: ChoraleParams,
    /// `BigSky` MX Voice select (MX / Classic). Plate/Spring toggle
    /// between their two heritage variants; Hall/Room/Shimmer get a
    /// Classic re-tune via `effective_params`. Default MX = transparent.
    pub voice: ReverbVoice,
    /// `BigSky` MX Hall params (Mid EQ + Swell). Applied on the chain's
    /// wet bus while a Hall variant is active; defaults transparent.
    pub hall: HallParams,

    // Global controls
    /// Pre-delay in milliseconds (0-500).
    pub predelay_ms: f64,
    /// Tempo-synced pre-delay: when set (in beats) and `tempo_bpm` is
    /// known, overrides `predelay_ms` (e.g. 0.25 = a 16th note).
    pub predelay_sync_beats: Option<f64>,
    /// Dry/wet mix (0.0 = fully dry, 1.0 = fully wet).
    pub mix: f64,
    /// Wet-bus output trim in dB (-36 .. +36, 0 = unity).
    ///
    /// Separate from `mix` on purpose: `mix` sets how much wet you hear
    /// against the dry, this sets how loud the wet bus itself is. A preset
    /// translated from another reverb needs the second one — its balance is
    /// already described by its own mix, and what does not carry across is the
    /// absolute level the engine puts out.
    pub wet_gain_db: f64,
    /// Stereo width (0.0 = mono, 1.0 = normal, 2.0 = extra wide).
    pub width: f64,
    /// Wet-output pan (-1 left .. +1 right, 0 = centered). Equal-power,
    /// unity at center; a mid setting weights the field rather than
    /// muting the far side (`BigSky` MX per-slot pan).
    pub pan: f64,
    /// Wet tremolo rate in Hz (Flint-style trem on the reverb output;
    /// covers `BigSky` `NonLinear` Chop / `TimeLine` MX Reverb-machine trem).
    pub trem_rate_hz: f64,
    /// Wet tremolo depth (0 = off, 1 = full amplitude modulation).
    pub trem_depth: f64,
    /// Input highpass frequency in Hz (20 = off).
    pub input_hp_freq: f64,
    /// Input lowpass frequency in Hz (20000 = off).
    pub input_lp_freq: f64,
    /// Output highpass frequency in Hz (20 = off).
    pub output_hp_freq: f64,
    /// Output lowpass frequency in Hz (20000 = off).
    pub output_lp_freq: f64,
    /// Output tilt in dB (-12 = dark .. +12 = bright).
    pub output_tilt_db: f64,
    /// Output tilt pivot frequency in Hz.
    pub output_tilt_pivot: f64,
    /// Wet saturation amount (0.0 = clean, 1.0 = heavy).
    pub saturation: f64,
    /// Ducking depth (0.0 = no ducking, 1.0 = silence wet when dry plays).
    pub duck_amount: f64,
    /// Ducker threshold (linear, 0.0 ≈ -inf dB, 1.0 = full-scale).
    pub duck_threshold: f64,
    /// Ducker attack in ms.
    pub duck_attack_ms: f64,
    /// Ducker release in ms.
    pub duck_release_ms: f64,
    /// Freeze / infinite hold (kills new input, forces max feedback).
    pub freeze: bool,
    /// What engaging `freeze` does (`BigSky` MX INFINITE modes): `Freeze`
    /// captures the current tail and mutes new input into the reverb;
    /// `Infinite` pins the decay while input keeps feeding the wash;
    /// `Off` disables the footswitch entirely.
    pub infinite_mode: InfiniteMode,

    /// Receiver for processed IRs from a background loader. Drained at
    /// the top of each `process()` call; the most recent IR wins.
    /// Triggers an FFT precompute on the audio thread — fine for
    /// occasional swaps, not for sweeping.
    ir_swap_rx: Option<Receiver<ProcessedIr>>,

    /// Receiver for fully pre-FFT'd IRs. Audio-thread-safe — no FFT,
    /// just buffer moves. Preferred over `ir_swap_rx` when the plugin
    /// can do the precompute on a worker thread.
    prepared_ir_rx: Option<Receiver<PreparedIrPair>>,

    /// Submission handle to an [`crate::ir::ImpulseReshaper`] worker.
    /// When attached, dirty impulse shaping params are re-baked off
    /// the audio thread and hot-swapped back via `prepared_ir_rx`.
    reshape_tx: Option<Sender<ReshapeJob>>,
    /// Disposal channel for audio-thread IR swaps (re-applied to fresh
    /// algorithms). `None` = drop inline.
    ir_trash_tx: Option<Sender<crate::ir::IrTrash>>,

    /// MSEG pattern modulators (fts-modulation, the tiagolr-style
    /// pipeline: 12-pattern bank + Sync/Free/MIDI/Audio triggers +
    /// smoothing + anticlick): `send` gates the signal INTO the
    /// algorithm, `wet` gates the reverb output. A pattern point
    /// flagged `clear_tails` hard-resets the algorithm as it is
    /// crossed. Tempo for synced lanes comes from `tempo_bpm`; the
    /// chain advances its own transport position.
    send_mod: Option<Box<Modulator>>,
    wet_mod: Option<Box<Modulator>>,
    /// Envelope-follower lane on the wet output: rides (or, inverted,
    /// ducks) the reverb with the dry input's envelope.
    wet_follower: Option<Box<EnvFollower>>,
    send_prev_phase: f64,
    wet_prev_phase: f64,
    transport_qn: f64,
    pub tempo_bpm: Option<f64>,

    /// Voice value last applied to the variant pairing (Plate/Spring),
    /// so an explicit `set_variant` isn't clobbered on every
    /// `update_params`.
    applied_voice: ReverbVoice,
    /// Hall Mid EQ (wet-bus peak around 1 kHz; stereo via channel idx).
    mid_eq: Biquad,

    /// The Post EQ (`fx.reverb.post-eq`): the band table the plugin writes,
    /// and the filters designed from it with their wet-gain compensation.
    pub post_eq: [PostEqBand; POST_EQ_BANDS],
    post_eq_running: PostEq,
    /// The decay time of every engine that has one, as a multiple of what
    /// its settings ask for (0.25 to 4): the decay bands' overall one. Held
    /// to what the engine reaches, and short of a hold.
    pub decay_rate: f64,
    /// The gate after the tail ([`crate::gate`]), and how long it stays
    /// open after the input stops, ms (the pre-delay on top).
    pub gate: bool,
    pub gate_hold_ms: f64,
    gate_running: Gate,
    /// Hall Swell state: input envelope + the ramped swell gain.
    swell_env: EnvelopeFollower,
    swell_level: f64,

    /// Where a panel's spectra are taken ([`Self::set_spectra`]).
    spectra: Option<SpectraTap>,

    sample_rate: f64,
}

/// Sub-block length for coefficient-level parameter ramping. Smoothers
/// advance per-sample; coefficients are refreshed at this granularity
/// (0.67 ms at 48 kHz) while a ramp is in motion.
const SMOOTH_BLOCK: usize = 32;

impl Default for ReverbChain {
    fn default() -> Self {
        Self::new()
    }
}

/// A `ParamSmoother` at `initial`, ramping over `time_ms`, settling
/// within `epsilon`. Eight of these were spelled out as four-line block
/// expressions in `ReverbChain::new`.
fn smoother(initial: f64, time_ms: f64, epsilon: f64, sample_rate: f64) -> ParamSmoother {
    let mut s = ParamSmoother::new(initial);
    s.set_time_ms(time_ms, sample_rate);
    s.set_epsilon(epsilon);
    s
}

impl ReverbChain {
    #[must_use]
    pub fn new() -> Self {
        let sample_rate = 48000.0;
        let max_predelay = num::f64_to_index(sample_rate * MAX_PREDELAY_S);

        Self {
            algorithm: algorithms::create(AlgorithmType::Room, 0, sample_rate),
            keyed: false,
            triggers: [0; MAX_TRIGGERS],
            trigger_count: 0,
            trigger_next: 0,
            trigger_frame: 0,
            algorithm_type: AlgorithmType::Room,
            variant: 0,
            predelay: DelayLine::new(max_predelay.saturating_add(1)),
            predelay_r: DelayLine::new(max_predelay.saturating_add(1)),
            predelay_samples: 0,
            predelay_at: Read::new(sample_rate),
            let_in: dsp_core::Glide::new(sample_rate),
            wet_level: dsp_core::Glide::new(sample_rate),
            input_hp: Biquad::new(),
            input_lp: Biquad::new(),
            sat_l: Saturator::new(),
            sat_r: Saturator::new(),
            output_hp: Biquad::new(),
            output_lp: Biquad::new(),
            tilt_l: TiltEq::new(sample_rate),
            tilt_r: TiltEq::new(sample_rate),
            duck_env: EnvelopeFollower::new(0.0),
            duck_gain: 1.0,
            duck_smooth: EnvelopeFollower::coeff(0.001, sample_rate),
            mix_smoother: smoother(0.5, 5.0, 1e-4, sample_rate),
            width_smoother: smoother(1.0, 5.0, 1e-4, sample_rate),
            pan_smoother: smoother(0.0, 5.0, 1e-4, sample_rate),
            trem_depth_smoother: smoother(0.0, 10.0, 1e-4, sample_rate),
            trem_phase: 0.0,
            // Initial values match AlgorithmParams::default().
            smooth_left: 0,
            decay_smoother: smoother(0.5, 30.0, 1e-4, sample_rate),
            damping_smoother: smoother(0.3, 30.0, 1e-4, sample_rate),
            tilt_smoother: smoother(0.0, 30.0, 1e-3, sample_rate),
            sat_smoother: smoother(0.0, 10.0, 1e-4, sample_rate),
            params: AlgorithmParams::default(),
            conv_mod: ConvolutionModParams::default(),
            impulse: ImpulseParams::default(),
            shimmer: ShimmerParams::default(),
            magneto: MagnetoParams::default(),
            chamber: ChamberParams::default(),
            spring: SpringParams::default(),
            nonlinear: NonLinearParams::default(),
            cloud: CloudParams::default(),
            bloom: BloomParams::default(),
            chorale: ChoraleParams::default(),
            voice: ReverbVoice::default(),
            hall: HallParams::default(),
            predelay_ms: 0.0,
            predelay_sync_beats: None,
            mix: 0.5,
            wet_gain_db: 0.0,
            width: 1.0,
            pan: 0.0,
            trem_rate_hz: 4.0,
            trem_depth: 0.0,
            input_hp_freq: 20.0,
            input_lp_freq: 20000.0,
            output_hp_freq: 20.0,
            output_lp_freq: 20000.0,
            output_tilt_db: 0.0,
            output_tilt_pivot: 700.0,
            saturation: 0.0,
            duck_amount: 0.0,
            duck_threshold: 0.1,
            duck_attack_ms: 5.0,
            duck_release_ms: 120.0,
            freeze: false,
            infinite_mode: InfiniteMode::Freeze,
            ir_swap_rx: None,
            prepared_ir_rx: None,
            reshape_tx: None,
            ir_trash_tx: None,
            send_mod: None,
            wet_mod: None,
            wet_follower: None,
            send_prev_phase: 0.0,
            wet_prev_phase: 0.0,
            transport_qn: 0.0,
            tempo_bpm: None,
            applied_voice: ReverbVoice::default(),
            mid_eq: Biquad::new(),
            post_eq: [PostEqBand::default(); POST_EQ_BANDS],
            post_eq_running: PostEq::new(),
            decay_rate: 1.0,
            gate: false,
            gate_hold_ms: 250.0,
            gate_running: Gate::new(),
            swell_env: {
                let mut e = EnvelopeFollower::new(0.0);
                e.set_times_ms(10.0, 600.0, sample_rate);
                e
            },
            swell_level: 1.0,
            spectra: None,
            sample_rate,
        }
    }

    /// Take a panel's spectra here from now on (`None`: nowhere). Returns
    /// the tap it had, so a chain that replaces another carries it over.
    pub const fn set_spectra(&mut self, tap: Option<SpectraTap>) -> Option<SpectraTap> {
        core::mem::replace(&mut self.spectra, tap)
    }

    /// The tap, taken out.
    pub const fn take_spectra(&mut self) -> Option<SpectraTap> {
        self.set_spectra(None)
    }

    /// Attach a background IR loader's result channel. Whenever a new
    /// [`ProcessedIr`] arrives, it's pushed into the active algorithm
    /// via [`ReverbAlgorithm::try_load_ir`]. Algorithms that don't
    /// support IRs silently ignore it.
    pub fn set_ir_swap_receiver(&mut self, rx: Receiver<ProcessedIr>) {
        self.ir_swap_rx = Some(rx);
    }

    /// Attach a background loader's prepared-IR channel. Pre-FFT'd
    /// pairs arriving here are swapped in on the audio thread with no
    /// FFT cost — preferred over [`Self::set_ir_swap_receiver`] for
    /// glitch-free runtime IR changes.
    pub fn set_prepared_ir_receiver(&mut self, rx: Receiver<PreparedIrPair>) {
        self.prepared_ir_rx = Some(rx);
    }

    /// Install (or clear) the send-pattern modulator: rhythmically
    /// gates the signal feeding the algorithm (pumping/gated-input
    /// reverb).
    pub fn set_send_modulator(&mut self, m: Option<Box<Modulator>>) {
        self.send_mod = m;
        if let Some(m) = &mut self.send_mod {
            m.update(self.sample_rate);
        }
    }

    /// Install (or clear) the wet-pattern modulator: rhythmically
    /// gates the reverb output.
    pub fn set_wet_modulator(&mut self, m: Option<Box<Modulator>>) {
        self.wet_mod = m;
        if let Some(m) = &mut self.wet_mod {
            m.update(self.sample_rate);
        }
    }

    /// Install (or clear) the wet envelope follower: the dry input's
    /// envelope rides the reverb output (invert = ducking reverb).
    pub fn set_wet_follower(&mut self, f: Option<Box<EnvFollower>>) {
        self.wet_follower = f;
        if let Some(f) = &mut self.wet_follower {
            f.update(self.sample_rate);
        }
    }

    /// MIDI trigger both lanes (Midi trigger mode restarts the cycle).
    pub fn midi_trigger_patterns(&mut self) {
        if let Some(m) = &mut self.send_mod {
            m.midi_trigger();
        }
        if let Some(m) = &mut self.wet_mod {
            m.midi_trigger();
        }
    }

    /// Attach a disposal channel for buffers displaced by audio-thread
    /// IR swaps. Stored on the chain and re-applied whenever the
    /// algorithm is recreated.
    pub fn set_ir_trash_sender(&mut self, tx: Sender<crate::ir::IrTrash>) {
        self.algorithm.set_ir_trash_sender(tx.clone());
        self.ir_trash_tx = Some(tx);
    }

    /// Attach an [`crate::ir::ImpulseReshaper`]'s submission handle.
    /// With this in place, changing `impulse` shaping params re-bakes
    /// the IR on the worker and hot-swaps it back through the
    /// prepared-IR receiver — nothing heavy touches the audio thread.
    pub fn set_reshape_sender(&mut self, tx: Sender<ReshapeJob>) {
        self.reshape_tx = Some(tx);
    }

    /// Submit reshape jobs for any dirty impulse slots. RT-safe: `Arc`
    /// clones + a `Copy` transform set over a lock-free channel.
    fn pump_reshapes(&mut self) {
        let Some(tx) = self.reshape_tx.as_ref() else {
            return;
        };
        for slot in [IrSlot::A, IrSlot::B] {
            if let Some((left, right)) = self.algorithm.impulse_reshape_source(slot) {
                let job = ReshapeJob {
                    slot,
                    left,
                    right,
                    transforms: crate::ir::IrTransforms::from_impulse(&self.impulse),
                    sample_rate: self.sample_rate,
                    cross: match slot {
                        IrSlot::A => self.algorithm.impulse_reshape_cross_source(),
                        IrSlot::B => None,
                    },
                };
                if tx.send(job).is_err() {
                    self.reshape_tx = None;
                    return;
                }
            }
        }
    }

    /// Synchronously load a stereo IR into the active algorithm.
    /// Returns `true` if the algorithm accepted it (i.e. Convolution).
    pub fn load_convolution_ir(&mut self, left: &[f64], right: &[f64]) -> bool {
        let ok = self.algorithm.try_load_ir(left, right);
        if ok {
            self.reset_impulse_after_load();
        }
        ok
    }

    /// Slot-addressed synchronous IR load (slot B feeds the morph's
    /// second convolver). Returns `true` if accepted.
    pub fn load_convolution_ir_slot(&mut self, left: &[f64], right: &[f64], slot: IrSlot) -> bool {
        let ok = self.algorithm.try_load_ir_slot(left, right, slot);
        if ok {
            self.reset_impulse_after_load();
        }
        ok
    }

    /// Synchronously swap in a pre-FFT'd IR pair. No FFT on the audio
    /// thread. Returns `true` if accepted.
    pub fn load_prepared_ir(&mut self, pair: PreparedIrPair) -> bool {
        self.algorithm.try_load_prepared_ir(pair)
    }

    /// Slot-addressed pre-FFT'd IR swap. Returns `true` if accepted.
    pub fn load_prepared_ir_slot(&mut self, pair: PreparedIrPair, slot: IrSlot) -> bool {
        self.algorithm.try_load_prepared_ir_slot(pair, slot)
    }

    /// Does the current algorithm accept IRs?
    #[must_use]
    pub fn algorithm_supports_ir(&self) -> bool {
        self.algorithm.supports_ir_loading()
    }

    /// Keyed from outside, from now on: an algorithm that opens a window on
    /// each hit (Non-Linear) opens it on [`Self::trigger_at`]'s hits only,
    /// its onset detector off ([`ReverbAlgorithm::set_keyed`]). Kept across
    /// an algorithm switch.
    pub fn set_keyed(&mut self, keyed: bool) {
        self.keyed = keyed;
        self.algorithm.set_keyed(keyed);
    }

    /// A hit `offset` frames into the next [`Processor::process`]: a
    /// hit-driven algorithm opens its window on that frame (Non-Linear has
    /// no pre-delay ahead of it, so on the frame the hit arrives). At most
    /// [`MAX_TRIGGERS`] a block; more are dropped. No allocation.
    pub fn trigger_at(&mut self, offset: usize) {
        if let Some(slot) = self.triggers.get_mut(self.trigger_count) {
            *slot = offset;
            self.trigger_count = self.trigger_count.saturating_add(1);
        }
    }

    /// Switch to a different algorithm type and/or variant. Resets algorithm state.
    pub fn set_algorithm(&mut self, algo: AlgorithmType) {
        self.set_algorithm_variant(algo, self.variant);
    }

    /// Switch to a specific algorithm type and variant.
    pub fn set_algorithm_variant(&mut self, algo: AlgorithmType, variant: usize) {
        let variant = variant.min(algo.variant_count().saturating_sub(1));
        if algo != self.algorithm_type || variant != self.variant {
            self.algorithm_type = algo;
            self.variant = variant;
            self.algorithm = algorithms::create(algo, variant, self.sample_rate);
            self.algorithm.set_keyed(self.keyed);
            if let Some(tx) = &self.ir_trash_tx {
                self.algorithm.set_ir_trash_sender(tx.clone());
            }
            // Fresh algorithm state — land on the target params directly
            // instead of ramping from wherever the old algorithm was.
            let p = self.effective_params();
            self.decay_smoother.set_immediate(p.decay);
            self.damping_smoother.set_immediate(p.damping);
            self.algorithm.set_params(&p);
            // Fresh algorithm — convolution mod options land instantly.
            self.algorithm.set_conv_mod_params(&self.conv_mod, true);
            self.algorithm.set_shimmer_params(&self.shimmer);
            self.algorithm.set_magneto_params(&self.effective_magneto());
            self.algorithm.set_chamber_params(&self.chamber);
            self.algorithm.set_spring_params(&self.spring);
            self.algorithm.set_vintage(
                self.voice == ReverbVoice::Classic
                    && matches!(
                        self.algorithm_type,
                        AlgorithmType::Hall | AlgorithmType::Room | AlgorithmType::Shimmer
                    ),
            );
            self.algorithm.set_nonlinear_params(&self.effective_nonlinear());
        }
    }

    /// Set decay by target reverberation time, in seconds.
    ///
    /// Maps through the active engine's own T60 range
    /// ([`AlgorithmType::t60_range`]), so the same request produces the same
    /// tail whichever algorithm is selected — which the raw `decay` control
    /// does not, because each engine spans a different range.
    ///
    /// Returns the normalized decay actually applied. `None` if the active
    /// engine has no time model (the plate tank and the character engines set
    /// a feedback coefficient directly), leaving `decay` untouched — callers
    /// should fall back to setting `decay` themselves.
    ///
    /// A time outside the engine's reach saturates at the nearest end rather
    /// than being refused.
    pub fn set_decay_seconds(&mut self, t60_s: f64) -> Option<f64> {
        let decay = self.decay_for_seconds(t60_s)?;
        self.params.decay = decay;
        self.update_params();
        Some(decay)
    }

    /// The normalized decay that gives a tail `t60_s` long on the active
    /// engine, without applying it — what [`Self::set_decay_seconds`] sets,
    /// for a caller that pushes its params in one go and updates once.
    ///
    /// The time is the engine's RT60 across its own range, compensated for
    /// the decay tilt; for Non-Linear, the window each hit opens — where
    /// its gate shuts ([`crate::algorithms::nonlinear::WINDOW_S`]). `None`
    /// for an engine with no time model: a convolution's tail is its IR's;
    /// Magneto's heads, Reflections and Freeverb set a feedback. A time
    /// outside the engine's reach saturates at the nearest end.
    #[must_use]
    pub fn decay_for_seconds(&self, t60_s: f64) -> Option<f64> {
        if self.algorithm_type == AlgorithmType::NonLinear {
            // Its time is the window a hit opens: the gate shuts there.
            let (shortest, span) = crate::algorithms::nonlinear::WINDOW_S;
            return Some(((t60_s - shortest) / span).clamp(0.0, 1.0));
        }
        let (lo, hi) = self.algorithm_type.t60_range(self.variant)?;
        // A decay tilt moves the midband, so ask the engine for a
        // correspondingly longer (or shorter) time to land on the requested
        // one. Without this, "2.5 seconds with tamed lows" quietly became
        // 1.36 seconds.
        let low = if self.algorithm_type.low_end_is_filter() {
            1.0
        } else {
            self.params.low_decay_mult
        };
        let compensated = t60_s / crate::algorithm::tilt_midband_factor(low, self.params.high_decay_mult);
        // Never the freeze: a time asks for a tail that ends, and every
        // engine holds forever from `FREEZE_DECAY` up — the longest time a
        // space reaches is its range's top, not Infinite.
        Some(crate::algorithm::t60_to_decay(compensated, lo, hi).min(crate::algorithm::FREEZE_DECAY - 1e-3))
    }

    /// The times the active engine can ring at its current size, s — what
    /// a time-set decay is held to. `None` for an engine with no time
    /// model.
    #[must_use]
    pub fn decay_reach(&self) -> Option<(f64, f64)> {
        match crate::calibration::table(self.algorithm_type, self.variant) {
            Some(t) => Some(t.reach(self.params.size)),
            None => self.algorithm_type.t60_range(self.variant),
        }
    }

    /// How long the reverb rings at each frequency and altogether, with the
    /// settings it has ([`crate::tail`]). Not for the audio thread, and not
    /// for a chain that plays: an algorithm with no loop has its impulse
    /// response rendered here, which leaves it cleared.
    pub fn tail(&mut self) -> Tail {
        /// The longest response rendered.
        const LONGEST_S: f64 = 8.0;
        if self.infinite_engaged() && self.algorithm_type.decay_bands() {
            return Tail::even(f64::INFINITY);
        }
        if self.algorithm_type == AlgorithmType::NonLinear {
            // The window a hit opens; its shape isn't a decay.
            let (shortest, span) = crate::algorithms::nonlinear::WINDOW_S;
            return Tail::even(self.effective_params().decay.mul_add(span, shortest));
        }
        if let Some(curve) = self.algorithm.tail_curve() {
            return Tail::from_bins(&curve);
        }
        if self.algorithm.tail_t60(1000.0).is_some() {
            return Tail::from_curve(|hz| self.algorithm.tail_t60(hz).unwrap_or(0.0));
        }
        self.algorithm.reset();
        let frames = num::f64_to_index(LONGEST_S * self.sample_rate);
        let quiet = num::f64_to_index(0.25 * self.sample_rate);
        let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
        let (mut peak, mut heard) = (0.0_f64, 0);
        for n in 0..frames {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let (l, r) = self.algorithm.tick(x, x);
            let level = l.abs().max(r.abs());
            peak = peak.max(level);
            if level > peak * 1e-4 {
                heard = n;
            }
            left.push(l);
            right.push(r);
            if n > heard.saturating_add(quiet) && peak > 0.0 {
                break;
            }
        }
        self.algorithm.reset();
        crate::tail::measured(&left, &right, self.sample_rate)
    }

    /// The reverberation-time range the active engine's `decay` spans.
    #[must_use]
    pub fn decay_seconds_range(&self) -> Option<(f64, f64)> {
        self.algorithm_type.t60_range(self.variant)
    }

    /// Set just the variant for the current algorithm type.
    pub fn set_variant(&mut self, variant: usize) {
        self.set_algorithm_variant(self.algorithm_type, variant);
    }

    /// Get the current algorithm type.
    #[must_use]
    pub const fn algorithm_type(&self) -> AlgorithmType {
        self.algorithm_type
    }

    /// Get the current variant index.
    #[must_use]
    pub const fn variant(&self) -> usize {
        self.variant
    }

    /// Snapshot the copyable parameter surface (see
    /// [`ChainParamSurface`]).
    #[must_use]
    pub const fn param_surface(&self) -> ChainParamSurface {
        ChainParamSurface {
            params: self.params,
            conv_mod: self.conv_mod,
            shimmer: self.shimmer,
            cloud: self.cloud,
            bloom: self.bloom,
            chorale: self.chorale,
            chamber: self.chamber,
            spring: self.spring,
            voice: self.voice,
            hall: self.hall,
            magneto: self.magneto,
            nonlinear: self.nonlinear,
            predelay_ms: self.predelay_ms,
            predelay_sync_beats: self.predelay_sync_beats,
            mix: self.mix,
            wet_gain_db: self.wet_gain_db,
            width: self.width,
            pan: self.pan,
            trem_rate_hz: self.trem_rate_hz,
            trem_depth: self.trem_depth,
            input_hp_freq: self.input_hp_freq,
            input_lp_freq: self.input_lp_freq,
            output_hp_freq: self.output_hp_freq,
            output_lp_freq: self.output_lp_freq,
            output_tilt_db: self.output_tilt_db,
            output_tilt_pivot: self.output_tilt_pivot,
            saturation: self.saturation,
            duck_amount: self.duck_amount,
            duck_threshold: self.duck_threshold,
            duck_attack_ms: self.duck_attack_ms,
            duck_release_ms: self.duck_release_ms,
            freeze: self.freeze,
            infinite_mode: self.infinite_mode,
            post_eq: self.post_eq,
            decay_rate: self.decay_rate,
            gate: self.gate,
            gate_hold_ms: self.gate_hold_ms,
        }
    }

    /// Apply a copied parameter surface. Call `update_params()`
    /// afterwards so filters and smoothers pick the values up.
    pub const fn apply_surface(&mut self, s: &ChainParamSurface) {
        self.params = s.params;
        self.conv_mod = s.conv_mod;
        self.shimmer = s.shimmer;
        self.cloud = s.cloud;
        self.bloom = s.bloom;
        self.chorale = s.chorale;
        self.chamber = s.chamber;
        self.spring = s.spring;
        self.voice = s.voice;
        self.hall = s.hall;
        self.magneto = s.magneto;
        self.nonlinear = s.nonlinear;
        self.predelay_ms = s.predelay_ms;
        self.predelay_sync_beats = s.predelay_sync_beats;
        self.mix = s.mix;
        self.wet_gain_db = s.wet_gain_db;
        self.width = s.width;
        self.pan = s.pan;
        self.trem_rate_hz = s.trem_rate_hz;
        self.trem_depth = s.trem_depth;
        self.input_hp_freq = s.input_hp_freq;
        self.input_lp_freq = s.input_lp_freq;
        self.output_hp_freq = s.output_hp_freq;
        self.output_lp_freq = s.output_lp_freq;
        self.output_tilt_db = s.output_tilt_db;
        self.output_tilt_pivot = s.output_tilt_pivot;
        self.saturation = s.saturation;
        self.duck_amount = s.duck_amount;
        self.duck_threshold = s.duck_threshold;
        self.duck_attack_ms = s.duck_attack_ms;
        self.duck_release_ms = s.duck_release_ms;
        self.freeze = s.freeze;
        self.infinite_mode = s.infinite_mode;
        self.post_eq = s.post_eq;
        self.decay_rate = s.decay_rate;
        self.gate = s.gate;
        self.gate_hold_ms = s.gate_hold_ms;
    }

    /// Input bandwidth including the Classic-voice vintage cap: the
    /// early-'80s color is bandwidth + interpolation grain, not just
    /// EQ (`VintageVerb`'s lesson) — Classic on the retuned engines caps
    /// the input at ~9 kHz before the user's own input LP.
    fn effective_input_lp(&self) -> f64 {
        let user = self.input_lp_freq.min(20000.0);
        let vintage_capped = self.voice == ReverbVoice::Classic
            && matches!(
                self.algorithm_type,
                AlgorithmType::Hall | AlgorithmType::Room | AlgorithmType::Shimmer
            );
        if vintage_capped { user.min(9000.0) } else { user }
    }

    /// Magneto's knob remap: PRE-DELAY drives the engine's feedback.
    /// Compute the params to push, folding the remap in whenever the
    /// Magneto engine is active.
    fn effective_magneto(&self) -> MagnetoParams {
        let mut m = self.magneto;
        if self.algorithm_type == AlgorithmType::Magneto {
            m.feedback = (self.predelay_ms / 200.0).clamp(0.0, 1.0);
        }
        m
    }

    /// `NonLinear` shares the PRE-DELAY→feedback knob remap.
    fn effective_nonlinear(&self) -> NonLinearParams {
        let mut n = self.nonlinear;
        if self.algorithm_type == AlgorithmType::NonLinear {
            n.feedback = (self.predelay_ms / 200.0).clamp(0.0, 1.0);
        }
        n
    }

    /// True while the INFINITE footswitch state should sustain the tail
    /// (`freeze` engaged and the mode isn't `Off`).
    fn infinite_engaged(&self) -> bool {
        self.freeze && self.infinite_mode != InfiniteMode::Off
    }

    /// Compute params that get sent to the algorithm. An engaged
    /// Freeze/Infinite forces decay=1.0 so the tail sustains.
    fn effective_params(&self) -> AlgorithmParams {
        let mut p = self.params;
        // An engine with no loop has nothing to hold: frozen, it takes nothing
        // in, and its response plays out.
        if self.infinite_engaged() && self.algorithm_type.decay_bands() {
            p.decay = 1.0;
        } else if let Some(t) = crate::calibration::table(self.algorithm_type, self.variant).filter(|_| !crate::calibration::raw()) {
            // `decay` is a time on every engine: 0..1 across the engine's
            // measured span, log-spaced like the calibrated ones. Engines
            // with their own feedback law get the setting that measured to
            // that time.
            // The engine's nominal span (its own for the engines that
            // convert time themselves), then the setting that rang that
            // time at this size.
            let (lo, hi) = self.algorithm_type.t60_range(self.variant).unwrap_or_else(|| t.range());
            let mut seconds = crate::algorithm::decay_to_t60(p.decay, lo, hi);
            if self.decay_rate != 1.0 {
                seconds *= self.decay_rate;
            }
            p.decay = t.engine_decay(seconds, p.size);
        } else if self.decay_rate != 1.0 {
            // The engines whose decay is a time of their own; the loops that
            // take a feedback take the rate with it (`decay_rate`).
            let scaled =
                |(shortest, span): (f64, f64)| ((p.decay.mul_add(span, shortest) * self.decay_rate - shortest) / span).clamp(0.0, 1.0);
            match self.algorithm_type {
                AlgorithmType::NonLinear => p.decay = scaled(crate::algorithms::nonlinear::WINDOW_S),
                AlgorithmType::Velvet => p.decay = scaled(crate::algorithms::velvet::length_span(p.size)),
                AlgorithmType::Convolution => p.decay = scaled(crate::algorithms::convolution::synth_span(p.size)),
                _ => p.decay_rate = self.decay_rate,
            }
        }
        // Engines without a per-frequency feedback path collapse the Decay
        // Rate EQ onto the legacy low/high multiplier pair. Engines that DO
        // realize the curve exactly must be left alone, or it lands twice —
        // see `AlgorithmType::realizes_decay_curve`.
        if !self.algorithm_type.realizes_decay_curve() {
            let (lo, hi) = crate::algorithm::decay_bands_collapsed(&p.decay_bands);
            if (lo - 1.0).abs() > 0.005 || (hi - 1.0).abs() > 0.005 {
                p.low_decay_mult = (p.low_decay_mult * lo).clamp(0.05, 4.0);
                p.high_decay_mult = (p.high_decay_mult * hi).clamp(0.05, 4.0);
            }
        }
        // Classic voice re-tune for the engines without a second
        // heritage implementation (Plate/Spring pair-map onto variants
        // instead — see `apply_voice_pairing`).
        // // interpretation: the manual describes Classic as slappier,
        // punchier, with more resonant harmonic buildup — approximated
        // as sparser diffusion, less tail motion, and a brighter-
        // ringing high band.
        if self.voice == ReverbVoice::Classic {
            match self.algorithm_type {
                AlgorithmType::Hall => {
                    p.diffusion *= 0.85;
                    p.high_decay_mult = (p.high_decay_mult * 1.15).min(2.0);
                }
                AlgorithmType::Room => {
                    p.diffusion *= 0.7;
                    p.modulation *= 0.7;
                    p.high_decay_mult = (p.high_decay_mult * 1.2).min(2.0);
                }
                AlgorithmType::Shimmer => {
                    p.diffusion *= 0.85;
                    p.damping *= 0.8;
                }
                _ => {}
            }
        }
        p
    }

    /// Voice → variant pairing for the engines whose two heritages both
    /// exist as implementations. Applied only when the voice actually
    /// changes, so an explicit `set_variant` (e.g. Plate Progenitor)
    /// isn't clobbered on every `update_params`.
    fn apply_voice_pairing(&mut self) {
        if self.voice == self.applied_voice {
            return;
        }
        self.applied_voice = self.voice;
        let variant = match (self.voice, self.algorithm_type) {
            // Plate: MX rebuild = Dattorro, Classic = the Lexicon 224
            // port. (Progenitor stays reachable via set_variant.)
            (ReverbVoice::Mx, AlgorithmType::Plate | AlgorithmType::Spring) => Some(0),
            (ReverbVoice::Classic, AlgorithmType::Plate | AlgorithmType::Spring) => Some(1),
            _ => None,
        };
        if let Some(v) = variant {
            self.set_variant(v);
        }
    }

    /// `BigSky` MX named-Size selector (see
    /// [`AlgorithmType::size_names`]). Hall and Room sizes are distinct
    /// tunings, so they map onto the existing variant system
    /// (Hall: Concert/Arena; Room: Studio/Club ≈ Studio/Medium);
    /// everything else steps `params.size`.
    pub fn set_size_index(&mut self, idx: usize) {
        match self.algorithm_type {
            AlgorithmType::Hall => {
                let v = if idx == 0 { 0usize } else { 2usize };
                self.set_variant(v);
            }
            AlgorithmType::Room => {
                let v = if idx == 0 { 2usize } else { 0usize };
                self.set_variant(v);
            }
            _ => {
                let size = if idx == 0 {
                    0.3
                } else if idx == 1 {
                    0.55
                } else {
                    0.8
                };
                self.params.size = size;
                self.update_params();
            }
        }
    }

    /// Re-derive the Hall Mid EQ + Swell configuration from
    /// `self.hall`. Cheap; called from both update paths.
    fn configure_hall(&mut self) {
        let mid = self.hall.mid_db.clamp(-6.0, 6.0);
        self.mid_eq.set(FilterType::Peak { gain_db: mid }, 1000.0, 0.9, self.sample_rate);
        self.swell_env.set_times_ms(10.0, 600.0, self.sample_rate);
    }

    /// The gate's settings; its hold starts when the reverb does, so the
    /// pre-delay is on top.
    fn configure_gate(&mut self) {
        let predelay_ms = if matches!(self.algorithm_type, AlgorithmType::Magneto | AlgorithmType::NonLinear) {
            0.0
        } else {
            self.predelay_ms
        };
        self.gate_running
            .set(self.gate, (self.gate_hold_ms.max(0.0) + predelay_ms) * 1e-3, self.sample_rate);
    }

    /// Re-design the wet output's low cut and high cut from
    /// `output_hp_freq` / `output_lp_freq` — the live path. `update` does it
    /// too, but also re-sizes the pre-delay line (an allocation); this only
    /// sets two filters' coefficients, so it is safe on the audio thread.
    pub fn refresh_output_filters(&mut self) {
        self.output_hp
            .set(FilterType::Highpass, self.output_hp_freq.max(20.0), 0.707, self.sample_rate);
        self.output_lp
            .set(FilterType::Lowpass, self.output_lp_freq.min(20000.0), 0.707, self.sample_rate);
    }

    /// Update all algorithm parameters.
    ///
    /// This is the automation path: decay, damping, tilt, and saturation
    /// become smoother *targets* and ramp inside `process` (30/30/30/10 ms)
    /// instead of stepping coefficients instantly. Everything else (size,
    /// diffusion, modulation, tone, ...) still applies immediately.
    /// For an instant snap (preset load), call `update()` instead.
    pub fn update_params(&mut self) {
        self.smooth_left = 0;
        self.apply_voice_pairing();
        self.configure_hall();
        self.post_eq_running.set(&self.post_eq, self.sample_rate);
        self.configure_gate();
        let mut p = self.effective_params();
        self.decay_smoother.set_target(p.decay);
        self.damping_smoother.set_target(p.damping);
        // Magneto's decay is where its heads are: a freeze that ramped it
        // would drag them along the tape it is to hold.
        let freezing = self.infinite_engaged() || self.decay_smoother.value() >= crate::algorithm::FREEZE_DECAY;
        if self.algorithm_type == AlgorithmType::Magneto && freezing {
            self.decay_smoother.set_immediate(p.decay);
        }
        // Push non-smoothed params now, holding decay/damping at their
        // current ramp position so this call never steps them.
        p.decay = self.decay_smoother.value();
        p.damping = self.damping_smoother.value();
        self.algorithm.set_params(&p);

        self.sat_smoother.set_target(self.saturation);
        self.tilt_smoother.set_target(self.output_tilt_db);
        self.tilt_l.set_pivot(self.output_tilt_pivot);
        self.tilt_r.set_pivot(self.output_tilt_pivot);
        self.duck_env
            .set_times_ms(self.duck_attack_ms, self.duck_release_ms, self.sample_rate);
        // Convolution mod options ride the automation path too (the
        // algorithm ramps its own smoothers). No-op outside Convolution.
        self.algorithm.set_conv_mod_params(&self.conv_mod, false);
        // Impulse params: feedback ramps inside the algorithm; shaping
        // changes mark slots dirty, picked up by pump_reshapes().
        self.algorithm.set_impulse_params(&self.impulse, false);
        self.pump_reshapes();
        // Per-engine MX params — each is a no-op outside its algorithm.
        self.algorithm.set_shimmer_params(&self.shimmer);
        self.algorithm.set_magneto_params(&self.effective_magneto());
        self.algorithm.set_chamber_params(&self.chamber);
        self.algorithm.set_spring_params(&self.spring);
        self.algorithm.set_vintage(
            self.voice == ReverbVoice::Classic
                && matches!(
                    self.algorithm_type,
                    AlgorithmType::Hall | AlgorithmType::Room | AlgorithmType::Shimmer
                ),
        );
        self.algorithm.set_nonlinear_params(&self.effective_nonlinear());
        self.algorithm.set_cloud_params(&self.cloud);
        self.algorithm.set_bloom_params(&self.bloom);
        self.algorithm.set_chorale_params(&self.chorale);
    }

    /// Synchronous load helpers reset the impulse params (new IR ⇒
    /// defaults, per the MX manual). Mix is untouched.
    fn reset_impulse_after_load(&mut self) {
        self.impulse = ImpulseParams::default();
    }
}

impl Processor for ReverbChain {
    /// As a new chain with these settings: every ramp lands on its
    /// value and every line, filter, envelope and phase clears, so what
    /// plays after a reset never depends on what played before it.
    fn reset(&mut self) {
        self.smooth_left = 0;
        self.trigger_count = 0;
        self.mix_smoother.set_immediate(self.mix);
        self.width_smoother.set_immediate(self.width);
        self.pan_smoother.set_immediate(self.pan);
        self.trem_depth_smoother.set_immediate(self.trem_depth);
        let p = self.effective_params();
        self.decay_smoother.set_immediate(p.decay);
        self.damping_smoother.set_immediate(p.damping);
        self.tilt_smoother.set_immediate(self.output_tilt_db);
        self.sat_smoother.set_immediate(self.saturation);
        self.sat_l.set_drive(self.saturation);
        self.sat_r.set_drive(self.saturation);
        self.tilt_l.set_tilt_db(self.output_tilt_db);
        self.tilt_r.set_tilt_db(self.output_tilt_db);
        self.algorithm.set_params(&p);
        self.algorithm.reset();
        self.predelay.clear();
        self.predelay_r.clear();
        self.predelay_at = Read::new(self.sample_rate);
        self.let_in = dsp_core::Glide::new(self.sample_rate);
        self.wet_level = dsp_core::Glide::new(self.sample_rate);
        self.input_hp.reset();
        self.input_lp.reset();
        self.output_hp.reset();
        self.output_lp.reset();
        self.tilt_l.reset();
        self.tilt_r.reset();
        self.duck_env.reset(0.0);
        self.duck_gain = 1.0;
        self.mid_eq.reset();
        self.post_eq_running.reset();
        self.gate_running.reset();
        self.swell_env.reset(0.0);
        self.swell_level = if self.hall.swell_rise > 1e-9 { 0.0 } else { 1.0 };
        self.trem_phase = 0.0;
    }

    fn update(&mut self, config: AudioConfig) {
        self.smooth_left = 0;
        self.sample_rate = config.sample_rate;
        self.apply_voice_pairing();
        self.configure_hall();
        // Re-design at the new sample rate even if the bands are unchanged.
        self.post_eq_running.design(&self.post_eq, self.sample_rate);
        self.gate_running.set_sample_rate(self.sample_rate);
        self.configure_gate();
        self.swell_level = if self.hall.swell_rise > 1e-9 { 0.0 } else { 1.0 };

        let max_predelay = num::f64_to_index(config.sample_rate * MAX_PREDELAY_S);
        self.predelay = DelayLine::new(max_predelay.saturating_add(1));
        self.predelay_r = DelayLine::new(max_predelay.saturating_add(1));
        self.let_in = dsp_core::Glide::new(config.sample_rate);
        self.wet_level = dsp_core::Glide::new(config.sample_rate);
        self.predelay_at = Read::new(config.sample_rate);
        self.predelay_samples = if matches!(self.algorithm_type, AlgorithmType::Magneto | AlgorithmType::NonLinear) {
            0
        } else {
            num::f64_to_index(self.predelay_ms * 0.001 * config.sample_rate).min(max_predelay)
        };

        self.input_hp
            .set(FilterType::Highpass, self.input_hp_freq.max(20.0), 0.707, config.sample_rate);
        self.input_lp
            .set(FilterType::Lowpass, self.effective_input_lp(), 0.707, config.sample_rate);
        self.output_hp
            .set(FilterType::Highpass, self.output_hp_freq.max(20.0), 0.707, config.sample_rate);
        self.output_lp
            .set(FilterType::Lowpass, self.output_lp_freq.min(20000.0), 0.707, config.sample_rate);
        self.tilt_l.set_sample_rate(config.sample_rate);
        self.tilt_r.set_sample_rate(config.sample_rate);
        self.tilt_l.set_pivot(self.output_tilt_pivot);
        self.tilt_l.set_tilt_db(self.output_tilt_db);
        self.tilt_r.set_pivot(self.output_tilt_pivot);
        self.tilt_r.set_tilt_db(self.output_tilt_db);

        self.duck_env
            .set_times_ms(self.duck_attack_ms, self.duck_release_ms, config.sample_rate);
        // ~1ms duck-gain smoothing, independent of sample rate (the old
        // hard-coded 0.25 step made duck timing vary with the SR).
        self.duck_smooth = EnvelopeFollower::coeff(0.001, config.sample_rate);
        self.mix_smoother.set_time_ms(5.0, config.sample_rate);
        self.width_smoother.set_time_ms(5.0, config.sample_rate);
        self.pan_smoother.set_time_ms(5.0, config.sample_rate);
        self.trem_depth_smoother.set_time_ms(10.0, config.sample_rate);
        self.decay_smoother.set_time_ms(30.0, config.sample_rate);
        self.damping_smoother.set_time_ms(30.0, config.sample_rate);
        self.tilt_smoother.set_time_ms(30.0, config.sample_rate);
        self.sat_smoother.set_time_ms(10.0, config.sample_rate);
        // update() is a reconfiguration point, not an automation path —
        // land on the new values instantly instead of ramping.
        self.mix_smoother.set_immediate(self.mix);
        self.width_smoother.set_immediate(self.width);
        self.pan_smoother.set_immediate(self.pan);
        self.trem_depth_smoother.set_immediate(self.trem_depth);
        let p = self.effective_params();
        self.decay_smoother.set_immediate(p.decay);
        self.damping_smoother.set_immediate(p.damping);
        self.tilt_smoother.set_immediate(self.output_tilt_db);
        self.sat_smoother.set_immediate(self.saturation);

        self.sat_l.set_drive(self.saturation);
        self.sat_r.set_drive(self.saturation);

        self.algorithm.set_sample_rate(config.sample_rate);
        self.algorithm.set_params(&p);
        // Reconfiguration point — convolution mod options snap.
        self.algorithm.set_conv_mod_params(&self.conv_mod, true);
        self.algorithm.set_impulse_params(&self.impulse, true);
        self.pump_reshapes();
        self.algorithm.set_shimmer_params(&self.shimmer);
        self.algorithm.set_magneto_params(&self.effective_magneto());
        self.algorithm.set_chamber_params(&self.chamber);
        self.algorithm.set_spring_params(&self.spring);
        self.algorithm.set_vintage(
            self.voice == ReverbVoice::Classic
                && matches!(
                    self.algorithm_type,
                    AlgorithmType::Hall | AlgorithmType::Room | AlgorithmType::Shimmer
                ),
        );
        self.algorithm.set_nonlinear_params(&self.effective_nonlinear());
        self.algorithm.set_cloud_params(&self.cloud);
        self.algorithm.set_bloom_params(&self.bloom);
        self.algorithm.set_chorale_params(&self.chorale);
    }

    fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        let n = left.len().min(right.len());
        if let Some(t) = self.triggers.get_mut(..self.trigger_count) {
            t.sort_unstable();
        }
        self.trigger_next = 0;
        self.trigger_frame = 0;

        self.drain_ir_queues();
        let mut block = self.begin_block();
        block.looked_at = self.spectra.as_ref().is_some_and(|tap| tap.begin(n));

        let mut block_start = 0;
        while block_start < n {
            if self.smooth_left == 0 {
                self.smooth_left = SMOOTH_BLOCK;
                // Refresh coefficient-level params only while a ramp is in
                // motion; settled smoothers cost one comparison per sub-block.
                if !self.decay_smoother.is_settled() || !self.damping_smoother.is_settled() {
                    let mut p = self.effective_params();
                    p.decay = self.decay_smoother.value();
                    p.damping = self.damping_smoother.value();
                    self.algorithm.set_params(&p);
                }
                if !self.tilt_smoother.is_settled() {
                    let tilt = self.tilt_smoother.value();
                    self.tilt_l.set_tilt_db(tilt);
                    self.tilt_r.set_tilt_db(tilt);
                }
                if !self.sat_smoother.is_settled() {
                    let drive = self.sat_smoother.value();
                    self.sat_l.set_drive(drive);
                    self.sat_r.set_drive(drive);
                }
            }
            let count = (n - block_start).min(self.smooth_left);
            self.smooth_left -= count;
            let block_end = block_start + count;

            // `block_end <= n <= min(len)`, so both sub-blocks exist;
            // bailing on the impossible `None` keeps the render callback
            // panic-free.
            let (Some(block_l), Some(block_r)) = (left.get_mut(block_start..block_end), right.get_mut(block_start..block_end)) else {
                return;
            };
            self.render_sub_block(block_l, block_r, &block);

            block_start = block_end;
        }
        // A hit past the block's end (an offset beyond it) is dropped, not
        // carried: the caller hands each block its own.
        self.trigger_count = 0;
    }
}

/// The per-block values `process` computes once and the sample loop
/// reads — the return of [`ReverbChain::begin_block`].
struct BlockSetup {
    /// Wet-bus level: the algorithm's calibration constant plus the
    /// user's trim. Per-block, not per-sample.
    wet_gain: f64,
    duck_thresh: f64,
    mid_on: bool,
    swell_on: bool,
    swell_rate: f64,
    trem_inc: f64,
    /// Someone looks at the spectra.
    looked_at: bool,
}

impl ReverbChain {
    /// Take whatever IRs arrived since the last block. Runs on the audio
    /// thread, so the prepared path is preferred and the raw path is
    /// last-one-wins per slot.
    fn drain_ir_queues(&mut self) {
        // Prepared (pre-FFT'd) IRs — preferred path. No FFT cost here.
        // Applied in arrival order: swaps are cheap (buffer moves) and
        // the reshape worker already debounces bursts, so ordering
        // beats last-one-wins when loads and reshapes interleave.
        if let Some(rx) = self.prepared_ir_rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(pair) => {
                        let slot = pair.slot;
                        if pair.reshape {
                            self.algorithm.swap_reshaped_ir(pair, slot);
                        } else {
                            self.algorithm.try_load_prepared_ir_slot(pair, slot);
                            self.impulse = ImpulseParams::default();
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.prepared_ir_rx = None;
                        break;
                    }
                }
            }
        }

        // Drain pending raw f64 IRs — last-one-wins per slot so
        // back-to-back loads don't each trigger an FFT precompute.
        // Latency is one audio block. This path DOES run FFTs on the
        // audio thread.
        if let Some(rx) = self.ir_swap_rx.as_ref() {
            let mut latest_a: Option<ProcessedIr> = None;
            let mut latest_b: Option<ProcessedIr> = None;
            loop {
                match rx.try_recv() {
                    Ok(ir) => match ir.slot {
                        IrSlot::A => latest_a = Some(ir),
                        IrSlot::B => latest_b = Some(ir),
                    },
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.ir_swap_rx = None;
                        break;
                    }
                }
            }
            let mut loaded = false;
            for ir in [latest_a, latest_b].into_iter().flatten() {
                loaded |= match (&ir.cross, ir.slot) {
                    // True-stereo loads (slot A only) carry LR/RL legs.
                    (Some((lr, rl)), IrSlot::A) => {
                        self.algorithm.try_load_ir_true_stereo(&ir.left, lr, rl, &ir.right)
                            || self.algorithm.try_load_ir_slot(&ir.left, &ir.right, ir.slot)
                    }
                    _ => self.algorithm.try_load_ir_slot(&ir.left, &ir.right, ir.slot),
                };
            }
            if loaded {
                self.reset_impulse_after_load();
            }
        }
    }

    /// Everything between the dry input and the algorithm: the ducking
    /// sidechain, the Hall swell envelope, input filtering, freeze and
    /// pre-delay, and the send pattern's rhythmic gate.
    fn drive_algorithm_input(&mut self, dry_l: f64, dry_r: f64, duck_thresh: f64, swell_on: bool, swell_rate: f64) -> (f64, f64) {
        // Sidechain envelope from dry sum (rectified — the follower is
        // domain-agnostic and needs |x|).
        let env = self.duck_env.tick((dry_l + dry_r).abs());
        let over = (env / duck_thresh - 1.0).max(0.0);
        let target_duck = over.min(1.0).mul_add(-self.duck_amount, 1.0);
        // 1-pole smooth toward target_duck (independent of attack/release
        // — env already shapes the rate).
        self.duck_gain = self.duck_smooth.mul_add(self.duck_gain - target_duck, target_duck);

        // Hall Swell: gain builds behind each note (envelope
        // logic borrowed from the Swell algorithm).
        if swell_on {
            let env = self.swell_env.tick((dry_l + dry_r).abs());
            let target = (env * 4.0).min(1.0);
            if self.swell_level < target {
                self.swell_level = (self.swell_level + swell_rate).min(target);
            } else {
                self.swell_level = swell_rate.mul_add(-0.5, self.swell_level).max(0.0);
            }
        }

        // Input filtering. 20 Hz / 20 kHz mean off, as documented — and must
        // BE off: a 2-pole low-pass at 20 kHz sits at 0.83 of Nyquist at
        // 48 kHz, dulls the top octave and rings on every transient (it was
        // on every reverb's input and output; measured against BigSky's
        // Cloud pulse by pulse).
        let (mut filt_l, mut filt_r) = (dry_l, dry_r);
        if self.input_hp_freq > HP_OFF_HZ {
            filt_l = self.input_hp.tick(filt_l, 0);
            filt_r = self.input_hp.tick(filt_r, 1);
        }
        if self.effective_input_lp() < LP_OFF_HZ {
            filt_l = self.input_lp.tick(filt_l, 0);
            filt_r = self.input_lp.tick(filt_r, 1);
        }

        // Freeze: kill input to the algorithm but keep feedback
        // running. Infinite keeps feeding input into the
        // sustained wash instead.
        //
        // The pre-delay hears the input whatever is played from it, so
        // letting go of freeze, or turning it up, never plays what was in
        // it long ago.
        self.predelay.write(filt_l);
        self.predelay_r.write(filt_r);
        let (now, next, share) = self.predelay_at.next(self.predelay_samples);
        let played = |samples: usize| match samples {
            0 => (filt_l, filt_r),
            _ => (self.predelay.read(samples), self.predelay_r.read(samples)),
        };
        let (mut delayed_l, mut delayed_r) = played(now);
        if share > 0.0 {
            let (next_l, next_r) = played(next);
            delayed_l += (next_l - delayed_l) * share;
            delayed_r += (next_r - delayed_r) * share;
        }
        let frozen = self.freeze && self.infinite_mode == InfiniteMode::Freeze;
        let let_in = self.let_in.next(if frozen { 0.0 } else { 1.0 });
        let (mut alg_in_l, mut alg_in_r) = (delayed_l * let_in, delayed_r * let_in);

        // Send pattern: rhythmic gate on the algorithm input.
        // The modulator's Audio trigger listens to the dry
        // input; clear-tails points hard-reset the algorithm.
        if let Some(m) = &mut self.send_mod {
            let transport = TransportInfo {
                position_qn: self.transport_qn,
                tempo_bpm: self.tempo_bpm.unwrap_or(120.0),
                playing: true,
            };
            let g = m.tick(&transport, dry_l + dry_r);
            let phase = m.trigger.phase();
            if m.patterns.active().clear_crossed(self.send_prev_phase, phase) {
                self.algorithm.reset();
            }
            self.send_prev_phase = phase;
            alg_in_l *= g;
            alg_in_r *= g;
        }
        (alg_in_l, alg_in_r)
    }

    /// Everything between the algorithm's wet output and the mix: width,
    /// pan, the wet pattern and follower lanes, tremolo, the ducker, the
    /// Hall swell's wet form, and the wet-bus level.
    fn stage_wet(&mut self, wet_l: f64, wet_r: f64, dry_l: f64, dry_r: f64, width: f64, block: &BlockSetup) -> (f64, f64) {
        let &BlockSetup {
            wet_gain,
            swell_on,
            trem_inc,
            ..
        } = block;
        // Width (mid-side)
        let (mut final_l, mut final_r) = if (width - 1.0).abs() > 0.001 {
            dsp_core::audio::stereo::width(wet_l, wet_r, width)
        } else {
            (wet_l, wet_r)
        };

        // Wet pan (equal-power, unity at center — same law as
        // delay's pan_gains; a mid setting weights the field,
        // leaving decay audible on the far side).
        let pan = self.pan_smoother.tick();
        if pan.abs() > 1e-6 {
            let (gl, gr) = dsp_core::audio::stereo::pan_equal_power(pan);
            final_l *= gl;
            final_r *= gr;
        }

        // Wet pattern: rhythmic gate on the reverb output.
        if let Some(m) = &mut self.wet_mod {
            let transport = TransportInfo {
                position_qn: self.transport_qn,
                tempo_bpm: self.tempo_bpm.unwrap_or(120.0),
                playing: true,
            };
            let g = m.tick(&transport, dry_l + dry_r);
            let phase = m.trigger.phase();
            if m.patterns.active().clear_crossed(self.wet_prev_phase, phase) {
                self.algorithm.reset();
            }
            self.wet_prev_phase = phase;
            final_l *= g;
            final_r *= g;
        }

        // Follower lane: dry envelope rides/ducks the wet.
        if let Some(f) = &mut self.wet_follower {
            let g = f.tick((dry_l + dry_r) * 0.5);
            final_l *= g;
            final_r *= g;
        }

        // Advance the chain's transport clock.
        self.transport_qn += self.tempo_bpm.unwrap_or(120.0) / 60.0 / self.sample_rate;

        // Wet tremolo (sine, wet path only). Phase advances only
        // while the ramped depth is non-zero, so depth 0 stays
        // bit-identical and re-engaging starts at full gain.
        let trem_depth = self.trem_depth_smoother.tick();
        if trem_depth > 1e-6 {
            let g = (trem_depth * 0.5).mul_add(-(1.0 - self.trem_phase.cos()), 1.0);
            final_l *= g;
            final_r *= g;
            self.trem_phase += trem_inc;
            if self.trem_phase > 2.0 * std::f64::consts::PI {
                self.trem_phase -= 2.0 * std::f64::consts::PI;
            }
        }

        // Ducker (until its gain is back at one, so turning it off doesn't
        // step).
        if self.duck_amount > 0.0 || self.duck_gain < 1.0 {
            final_l *= self.duck_gain;
            final_r *= self.duck_gain;
        }

        // The gate, opened by the dry input.
        let gate = self.gate_running.tick(dry_l.abs().max(dry_r.abs()));
        final_l *= gate;
        final_r *= gate;

        // Hall Swell, Wet type: shape the reverb only.
        if swell_on && self.hall.swell_type == SwellType::Wet {
            final_l *= self.swell_level;
            final_r *= self.swell_level;
        }

        // Wet-bus level: the algorithm's calibration (so every
        // engine puts out the same level for the same decay) and the
        // user's own trim on top of it.
        let wet_level = self.wet_level.next(wet_gain);
        if (wet_level - 1.0).abs() > 1e-9 {
            final_l *= wet_level;
            final_r *= wet_level;
        }

        (final_l, final_r)
    }

    /// The sample loop: one sub-block of at most `SMOOTH_BLOCK` samples,
    /// with every per-sample smoother advanced inside it so a ramp's rate
    /// is independent of the host's buffer size.
    fn render_sub_block(&mut self, block_l: &mut [f64], block_r: &mut [f64], block: &BlockSetup) {
        // Neither pattern lane fitted (Signal's reverb block never fits
        // one): nothing the input side computes depends on the algorithm
        // or the wet side within a sample, so the sub-block runs as three
        // passes — inputs, the algorithm a stage at a time, outputs. Same
        // numbers, same order per object. A pattern lane can reset the
        // algorithm mid-sample, so with one fitted it runs sample by sample.
        if self.send_mod.is_none() && self.wet_mod.is_none() && block_l.len() <= SMOOTH_BLOCK {
            self.render_sub_block_passes(block_l, block_r, block);
            return;
        }

        let &BlockSetup {
            duck_thresh,
            mid_on,
            swell_on,
            swell_rate,
            ..
        } = block;
        for (out_l, out_r) in block_l.iter_mut().zip(block_r.iter_mut()) {
            // Advance the coefficient ramps per-sample so their rate is
            // independent of buffer/sub-block size.
            self.decay_smoother.tick();
            self.damping_smoother.tick();
            self.tilt_smoother.tick();
            self.sat_smoother.tick();
            let dry_l = *out_l;
            let dry_r = *out_r;
            let mix = self.mix_smoother.tick();
            let width = self.width_smoother.tick();

            let (alg_in_l, alg_in_r) = self.drive_algorithm_input(dry_l, dry_r, duck_thresh, swell_on, swell_rate);

            // A hit on this frame: the algorithm opens its window here.
            while self
                .triggers
                .get(self.trigger_next)
                .filter(|_| self.trigger_next < self.trigger_count)
                .is_some_and(|&at| at <= self.trigger_frame)
            {
                self.algorithm.trigger();
                self.trigger_next = self.trigger_next.saturating_add(1);
            }
            self.trigger_frame = self.trigger_frame.saturating_add(1);

            // Algorithm
            let (mut wet_l, mut wet_r) = self.algorithm.tick(alg_in_l, alg_in_r);

            // Wet saturation (gate on the ramped drive, not the raw param,
            // so a saturation fade-out stays engaged until it lands on 0)
            if self.sat_l.drive() > 0.0 {
                wet_l = self.sat_l.tick(wet_l);
                wet_r = self.sat_r.tick(wet_r);
            }

            // Output band-shaping (off at 20 Hz / 20 kHz — see the input's).
            if self.output_hp_freq > HP_OFF_HZ {
                wet_l = self.output_hp.tick(wet_l, 0);
                wet_r = self.output_hp.tick(wet_r, 1);
            }
            if self.output_lp_freq < LP_OFF_HZ {
                wet_l = self.output_lp.tick(wet_l, 0);
                wet_r = self.output_lp.tick(wet_r, 1);
            }

            // Tilt EQ (gate on the ramped tilt for the same reason)
            if self.tilt_smoother.value().abs() > 0.01 {
                wet_l = self.tilt_l.tick(wet_l);
                wet_r = self.tilt_r.tick(wet_r);
            }

            // Hall Mid EQ (~1 kHz peak on the wet bus; negative =
            // the mid-scooped "space for the dry" curve).
            if mid_on {
                wet_l = self.mid_eq.tick(wet_l, 0);
                wet_r = self.mid_eq.tick(wet_r, 1);
            }

            // Post EQ (`fx.reverb.post-eq`): the 6-band curve on the
            // final reverb sound, wet path only, with the wet gain
            // compensated for the curve so shaping never rides the mix.
            (wet_l, wet_r) = self.post_eq_running.tick(wet_l, wet_r);

            let (final_l, final_r) = self.stage_wet(wet_l, wet_r, dry_l, dry_r, width, block);

            // Mix
            *out_l = dry_l.mul_add(1.0 - mix, final_l * mix);
            *out_r = dry_r.mul_add(1.0 - mix, final_r * mix);

            // Hall Swell, Wet+Dry type: volume-pedal feel on the
            // whole output.
            if swell_on && self.hall.swell_type == SwellType::WetPlusDry {
                *out_l *= self.swell_level;
                *out_r *= self.swell_level;
            }
            if block.looked_at
                && let Some(tap) = &mut self.spectra
            {
                tap.push((dry_l, dry_r), (final_l, final_r), (*out_l, *out_r));
            }
        }
    }

    /// [`render_sub_block`](Self::render_sub_block) as three passes over
    /// the sub-block; see there. Every object is advanced sample by sample
    /// exactly as the one-pass loop advances it: the smoothers the wet side
    /// reads tick on the wet side, and what the input side hands the wet
    /// side (the ducker's and the swell's gains) is kept per sample.
    fn render_sub_block_passes(&mut self, block_l: &mut [f64], block_r: &mut [f64], block: &BlockSetup) {
        let &BlockSetup {
            duck_thresh,
            mid_on,
            swell_on,
            swell_rate,
            ..
        } = block;
        let n = block_l.len().min(block_r.len()).min(SMOOTH_BLOCK);
        let mut wet_l = [0.0f64; SMOOTH_BLOCK];
        let mut wet_r = [0.0f64; SMOOTH_BLOCK];
        let mut duck = [0.0f64; SMOOTH_BLOCK];
        let mut swell = [0.0f64; SMOOTH_BLOCK];
        // Hits to open before each sample's tick.
        let mut hits = [0u32; SMOOTH_BLOCK];

        // The input side.
        for i in 0..n {
            self.decay_smoother.tick();
            self.damping_smoother.tick();
            self.sat_smoother.tick();
            let (a, b) = self.drive_algorithm_input(block_l[i], block_r[i], duck_thresh, swell_on, swell_rate);
            wet_l[i] = a;
            wet_r[i] = b;
            duck[i] = self.duck_gain;
            swell[i] = self.swell_level;
            while self
                .triggers
                .get(self.trigger_next)
                .filter(|_| self.trigger_next < self.trigger_count)
                .is_some_and(|&at| at <= self.trigger_frame)
            {
                hits[i] = hits[i].saturating_add(1);
                self.trigger_next = self.trigger_next.saturating_add(1);
            }
            self.trigger_frame = self.trigger_frame.saturating_add(1);
        }

        // The algorithm, cut at each hit.
        let mut from = 0;
        while from < n {
            for _ in 0..hits[from] {
                self.algorithm.trigger();
            }
            let to = (from + 1..n).find(|&i| hits[i] > 0).unwrap_or(n);
            self.algorithm.process_block(&mut wet_l[from..to], &mut wet_r[from..to]);
            from = to;
        }

        // The wet side and the mix.
        for i in 0..n {
            self.tilt_smoother.tick();
            let mix = self.mix_smoother.tick();
            let width = self.width_smoother.tick();
            let dry_l = block_l[i];
            let dry_r = block_r[i];
            self.duck_gain = duck[i];
            self.swell_level = swell[i];
            let (mut wet_l, mut wet_r) = (wet_l[i], wet_r[i]);
            // Wet saturation (gate on the ramped drive, not the raw param,
            // so a saturation fade-out stays engaged until it lands on 0)
            if self.sat_l.drive() > 0.0 {
                wet_l = self.sat_l.tick(wet_l);
                wet_r = self.sat_r.tick(wet_r);
            }

            // Output band-shaping (off at 20 Hz / 20 kHz — see the input's).
            if self.output_hp_freq > HP_OFF_HZ {
                wet_l = self.output_hp.tick(wet_l, 0);
                wet_r = self.output_hp.tick(wet_r, 1);
            }
            if self.output_lp_freq < LP_OFF_HZ {
                wet_l = self.output_lp.tick(wet_l, 0);
                wet_r = self.output_lp.tick(wet_r, 1);
            }

            // Tilt EQ (gate on the ramped tilt for the same reason)
            if self.tilt_smoother.value().abs() > 0.01 {
                wet_l = self.tilt_l.tick(wet_l);
                wet_r = self.tilt_r.tick(wet_r);
            }

            // Hall Mid EQ (~1 kHz peak on the wet bus; negative =
            // the mid-scooped "space for the dry" curve).
            if mid_on {
                wet_l = self.mid_eq.tick(wet_l, 0);
                wet_r = self.mid_eq.tick(wet_r, 1);
            }

            // Post EQ (`fx.reverb.post-eq`): the 6-band curve on the
            // final reverb sound, wet path only, with the wet gain
            // compensated for the curve so shaping never rides the mix.
            (wet_l, wet_r) = self.post_eq_running.tick(wet_l, wet_r);

            let (final_l, final_r) = self.stage_wet(wet_l, wet_r, dry_l, dry_r, width, block);

            // Mix
            block_l[i] = dry_l.mul_add(1.0 - mix, final_l * mix);
            block_r[i] = dry_r.mul_add(1.0 - mix, final_r * mix);

            // Hall Swell, Wet+Dry type: volume-pedal feel on the
            // whole output.
            if swell_on && self.hall.swell_type == SwellType::WetPlusDry {
                block_l[i] *= self.swell_level;
                block_r[i] *= self.swell_level;
            }
            if block.looked_at
                && let Some(tap) = &mut self.spectra
            {
                tap.push((dry_l, dry_r), (final_l, final_r), (block_l[i], block_r[i]));
            }
        }
    }

    /// Push this block's parameter targets into the engines and smoothers,
    /// and hand back the values the sample loop needs.
    fn begin_block(&mut self) -> BlockSetup {
        // The wet bus's level: this algorithm's calibration constant, so
        // every engine sits at the same output for the same decay, plus the
        // user's trim. Both are per-block, not per-sample — neither changes
        // inside a buffer.
        let wet_gain = dsp_core::audio::db::db_to_linear(self.wet_gain_db.clamp(-36.0, 36.0) + self.algorithm_type.wet_calibration_db());
        // Magneto knob remap (manual): PRE-DELAY becomes the engine's
        // feedback (see `effective_magneto`) and the chain's own
        // pre-delay line disengages (DECAY -> last-head time happens
        // inside the engine).
        if matches!(self.algorithm_type, AlgorithmType::Magneto | AlgorithmType::NonLinear) {
            self.predelay_samples = 0;
        } else {
            // Tempo sync wins over the ms knob when both are set.
            let ms = match (self.predelay_sync_beats, self.tempo_bpm) {
                (Some(beats), Some(bpm)) if beats > 0.0 && bpm > 0.0 => (beats * 60_000.0 / bpm).min(MAX_PREDELAY_S * 1000.0),
                _ => self.predelay_ms,
            };
            // The line holds `MAX_PREDELAY_S`; a longer read would wrap (or,
            // in a debug build, underflow) inside `DelayLine::read`.
            self.predelay_samples =
                num::f64_to_index(ms * 0.001 * self.sample_rate).min(num::f64_to_index(self.sample_rate * MAX_PREDELAY_S));
        }

        // Re-apply the input LP here too: the Classic-voice vintage cap
        // must engage when the voice changes via update_params, not
        // only on the next full config update.
        self.input_lp
            .set(FilterType::Lowpass, self.effective_input_lp(), 0.707, self.sample_rate);
        let duck_thresh = self.duck_threshold.max(1.0e-6);

        // Hall Mid EQ + Swell engage flags (chain-level Hall params).
        let hall_active = self.algorithm_type == AlgorithmType::Hall;
        let mid_on = hall_active && self.hall.mid_db.abs() > 0.01;
        let swell_on = hall_active && self.hall.swell_rise > 1e-9;
        // Rise 0..1 → 50 ms .. ~2 s swell.
        let swell_rate = 1.0 / (self.hall.swell_rise.clamp(0.0, 1.0).mul_add(2.0, 0.05) * self.sample_rate.max(1.0));
        self.mix_smoother.set_target(self.mix);
        self.width_smoother.set_target(self.width);
        self.pan_smoother.set_target(self.pan);
        self.trem_depth_smoother.set_target(self.trem_depth);
        let trem_inc = 2.0 * std::f64::consts::PI * self.trem_rate_hz.clamp(0.1, 12.0) / self.sample_rate;
        BlockSetup {
            wet_gain,
            duck_thresh,
            mid_on,
            swell_on,
            swell_rate,
            trem_inc,
            looked_at: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const SR: f64 = 48000.0;

    fn config() -> AudioConfig {
        AudioConfig {
            sample_rate: SR,
            max_buffer_size: 512,
        }
    }

    #[test]
    fn dry_wet_mix() {
        let mut c = ReverbChain::new();
        c.mix = 0.0;
        c.update(config());

        let mut l = vec![0.5; 512];
        let mut r = vec![0.5; 512];
        c.process(&mut l, &mut r);

        assert!((l[0] - 0.5).abs() < 1e-10, "Dry pass-through");
    }

    #[test]
    fn wet_produces_output() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.update(config());

        let n = 4800;
        let mut l: Vec<f64> = (0..n).map(|i| if i < 10 { 1.0 } else { 0.0 }).collect();
        let mut r = l.clone();

        c.process(&mut l, &mut r);

        let late_energy: f64 = l[100..].iter().map(|x| x * x).sum();
        assert!(late_energy > 0.001, "Reverb should produce a tail: {late_energy}");
    }

    #[test]
    fn all_algorithms_no_nan() {
        for &algo in AlgorithmType::ALL {
            for variant in 0..algo.variant_count() {
                let mut c = ReverbChain::new();
                c.set_algorithm_variant(algo, variant);
                c.mix = 1.0;
                c.update(config());

                let n = 4800;
                let mut l: Vec<f64> = (0..n).map(|i| (2.0 * PI * 440.0 * f64::from(i) / SR).sin() * 0.5).collect();
                let mut r = l.clone();

                c.process(&mut l, &mut r);

                let vname = algo.variant_name(variant);
                for (i, (&lv, &rv)) in l.iter().zip(r.iter()).enumerate() {
                    assert!(lv.is_finite(), "{} {}: L NaN/Inf at sample {i}: {lv}", algo.name(), vname,);
                    assert!(rv.is_finite(), "{} {}: R NaN/Inf at sample {i}: {rv}", algo.name(), vname,);
                }
            }
        }
    }

    #[test]
    fn algorithm_switching() {
        let mut c = ReverbChain::new();
        c.update(config());

        for &algo in AlgorithmType::ALL {
            for variant in 0..algo.variant_count() {
                c.set_algorithm_variant(algo, variant);
                assert_eq!(c.algorithm_type(), algo);
                assert_eq!(c.variant(), variant);

                let mut l = vec![0.1; 128];
                let mut r = vec![0.1; 128];
                c.process(&mut l, &mut r);
            }
        }
    }

    #[test]
    fn predelay_delays_signal() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.predelay_ms = 10.0;
        c.update(config());

        let n = 2400;
        let mut l: Vec<f64> = (0..n).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        let mut r = l.clone();

        c.process(&mut l, &mut r);

        let early_energy: f64 = l[..400].iter().map(|x| x * x).sum();
        let late_energy: f64 = l[400..].iter().map(|x| x * x).sum();

        assert!(
            late_energy > early_energy,
            "Predelay should shift energy later: early={early_energy}, late={late_energy}"
        );
    }

    #[test]
    fn freeze_sustains_after_input_stops() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.set_algorithm(AlgorithmType::Hall);
        c.update(config());

        // Excite for ~50ms, then freeze with input=0
        let mut l: Vec<f64> = (0..2400).map(|i| (2.0 * PI * 440.0 * f64::from(i) / SR).sin() * 0.5).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);

        c.freeze = true;
        c.update_params();

        // Now feed silence for 2 seconds, then check tail still has energy.
        let mut l2 = vec![0.0; num::f64_to_index(SR) * 2];
        let mut r2 = l2.clone();
        c.process(&mut l2, &mut r2);

        let tail_energy: f64 = l2[(l2.len() - 1000)..].iter().map(|x| x * x).sum();
        assert!(tail_energy > 1e-6, "Freeze should sustain tail: {tail_energy}");
    }

    /// What was played before a freeze isn't heard again when it's let go
    /// of: the pre-delay went on hearing the (silent) input.
    #[test]
    fn letting_go_of_freeze_plays_nothing_old() {
        let after = |frozen: bool| {
            let mut c = ReverbChain::new();
            c.mix = 1.0;
            c.predelay_ms = 200.0;
            c.set_algorithm(AlgorithmType::Room);
            c.update(config());
            // A hit ends just before the freeze, still in the pre-delay.
            c.process(&mut vec![0.0; 4_800], &mut vec![0.0; 4_800]);
            c.process(&mut vec![0.8; 480], &mut vec![0.8; 480]);
            c.freeze = frozen;
            c.update_params();
            c.process(&mut vec![0.0; 96_000], &mut vec![0.0; 96_000]);
            c.freeze = false;
            c.update_params();
            (1..=9_600).map(|back| c.predelay.read(back).abs()).fold(0.0, f64::max)
        };
        assert!(after(false) < 1e-9);
        assert!(after(true) < 1e-9, "the hit is still waiting in the pre-delay");
    }

    #[test]
    fn saturation_affects_output() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.update(config());

        let make_input = || -> (Vec<f64>, Vec<f64>) {
            let l: Vec<f64> = (0..2400).map(|i| if i < 50 { 1.0 } else { 0.0 }).collect();
            let r = l.clone();
            (l, r)
        };

        let (mut l1, mut r1) = make_input();
        c.process(&mut l1, &mut r1);

        let mut c2 = ReverbChain::new();
        c2.mix = 1.0;
        c2.saturation = 1.0;
        c2.update(config());
        let (mut l2, mut r2) = make_input();
        c2.process(&mut l2, &mut r2);

        // Some sample should differ.
        let diff: f64 = l1.iter().zip(l2.iter()).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1e-3, "Saturation should change output: {diff}");
    }

    #[test]
    fn ducker_reduces_wet_when_dry_plays() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.duck_amount = 1.0;
        c.duck_threshold = 0.05;
        c.duck_attack_ms = 1.0;
        c.duck_release_ms = 50.0;
        c.update(config());

        // Loud sustained input → ducker should pull wet output down.
        // mix=1.0 means output = wet alone, so |output| measures wet level.
        let n = 9600;
        let mut l: Vec<f64> = (0..n).map(|i| (2.0 * PI * 200.0 * f64::from(i) / SR).sin() * 0.6).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let ducked: f64 = l[4800..].iter().map(|x| x * x).sum();

        let mut c2 = ReverbChain::new();
        c2.mix = 1.0;
        c2.duck_amount = 0.0;
        c2.update(config());
        let mut l2: Vec<f64> = (0..n).map(|i| (2.0 * PI * 200.0 * f64::from(i) / SR).sin() * 0.6).collect();
        let mut r2 = l2.clone();
        c2.process(&mut l2, &mut r2);
        let undccked: f64 = l2[4800..].iter().map(|x| x * x).sum();

        assert!(
            ducked < undccked,
            "Ducking should reduce wet level: ducked={ducked}, no_duck={undccked}"
        );
    }

    #[test]
    fn ir_hot_swap_changes_convolution_output() {
        use crate::ir::engine::ProcessedIr;
        use crossbeam_channel::unbounded;

        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Convolution);
        c.mix = 1.0;
        c.update(config());

        // Hammer the chain with a known input, get baseline (default synth IR).
        let make_input = || -> (Vec<f64>, Vec<f64>) {
            let l: Vec<f64> = (0..4800).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
            (l.clone(), l)
        };
        let (mut l1, mut r1) = make_input();
        c.process(&mut l1, &mut r1);
        let baseline_sum: f64 = l1.iter().map(|x| x.abs()).sum();

        // Wire up swap channel and shove a custom IR (single positive spike).
        let (tx, rx) = unbounded::<ProcessedIr>();
        c.set_ir_swap_receiver(rx);
        let ir_l = vec![0.5; 1000];
        let ir_r = vec![0.5; 1000];
        tx.send(ProcessedIr {
            left: ir_l,
            right: ir_r,
            sample_rate: SR,
            source_frames: 1000,
            source_channels: 2,
            slot: IrSlot::A,
            cross: None,
        })
        .unwrap();

        let (mut l2, mut r2) = make_input();
        c.process(&mut l2, &mut r2);
        let swapped_sum: f64 = l2.iter().map(|x| x.abs()).sum();

        // Different IR → different total energy in the response.
        assert!(
            (baseline_sum - swapped_sum).abs() > 1e-3,
            "Hot-swap should change Convolution output: baseline={baseline_sum} swapped={swapped_sum}"
        );
    }

    #[test]
    fn prepared_ir_hot_swap_no_fft_on_audio_thread() {
        use crate::ir::prepared::PreparedIrPair;
        use crossbeam_channel::unbounded;

        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Convolution);
        c.mix = 1.0;
        c.update(config());

        // Baseline: default synthetic IR, click input.
        let make_input = || -> (Vec<f64>, Vec<f64>) {
            let l: Vec<f64> = (0..4800).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
            (l.clone(), l)
        };
        let (mut l1, mut r1) = make_input();
        c.process(&mut l1, &mut r1);
        let baseline_energy: f64 = l1.iter().map(|x| x * x).sum();

        // Build a prepared IR off-thread (test thread substituting for
        // the worker) and ship it via the prepared channel.
        let (tx, rx) = unbounded::<PreparedIrPair>();
        c.set_prepared_ir_receiver(rx);

        let custom_l: Vec<f64> = (0..2000).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        let custom_r = custom_l.clone();
        let pair = PreparedIrPair::build(&custom_l, &custom_r);
        // Make sure the partition count is non-trivial.
        assert!(pair.left.num_partitions() >= 2);
        tx.send(pair).unwrap();

        let (mut l2, mut r2) = make_input();
        c.process(&mut l2, &mut r2);
        let swapped_energy: f64 = l2.iter().map(|x| x * x).sum();

        assert!(
            (baseline_energy - swapped_energy).abs() > 1e-6,
            "Prepared swap should change output: base={baseline_energy} swap={swapped_energy}"
        );
    }

    #[test]
    fn ir_loader_supports_check() {
        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Hall);
        c.update(config());
        assert!(!c.algorithm_supports_ir());

        c.set_algorithm(AlgorithmType::Convolution);
        assert!(c.algorithm_supports_ir());
    }

    /// Max adjacent-sample delta over a slice — a proxy for clicks.
    fn max_step(x: &[f64]) -> f64 {
        x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max)
    }

    /// Drive a chain with a steady sine, step `mutate` mid-stream via
    /// `update_params`, and assert the post-step region has no adjacent-
    /// sample jump grossly larger than the pre-step region's natural
    /// slope (i.e. the ramp, not the step, reaches the audio).
    fn assert_step_click_free(freq: f64, setup: impl Fn(&mut ReverbChain), mutate: impl Fn(&mut ReverbChain)) {
        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Hall);
        c.mix = 1.0;
        setup(&mut c);
        c.update(config());

        let n = 9600;
        let sine = |off: usize| -> Vec<f64> {
            (0..n)
                .map(|i| (2.0 * PI * freq * num::count_to_f64(off.saturating_add(i)) / SR).sin() * 0.5)
                .collect()
        };

        // Pre-roll several blocks so the tail is fully developed before
        // the reference slope is measured (the Hall T60 at default
        // decay is now seconds long — measuring during buildup would
        // understate the natural slope).
        let mut off = 0;
        for _ in 0..40 {
            let mut lp = sine(off);
            let mut rp = lp.clone();
            c.process(&mut lp, &mut rp);
            off = off.saturating_add(n);
        }

        let mut l1 = sine(off);
        let mut r1 = l1.clone();
        c.process(&mut l1, &mut r1);
        off = off.saturating_add(n);
        // Natural signal slope, measured after the reverb has built up.
        let before = max_step(&l1[4800..]);

        mutate(&mut c);
        c.update_params();

        let mut l2 = sine(off);
        let mut r2 = l2.clone();
        c.process(&mut l2, &mut r2);
        // The 30 ms ramp lives inside the first ~1440 samples + margin.
        let after = max_step(&l2[..2400]);
        // Post-ramp steady slope at the NEW setting — the level-shift-
        // immune reference (a tilt swing legitimately scales the wet
        // level, and with it the natural slope).
        let settled = max_step(&l2[4800..]);

        for &v in &l2 {
            assert!(v.is_finite());
        }
        // ×2.5: a saturation engage legitimately has a ramp window
        // slightly steeper than its own compressed settled slope; a
        // hard step still lands well above this.
        let reference = before.max(settled);
        assert!(
            after < reference * 2.5 + 0.02,
            "param step should be ramped, not stepped: \
             before={before}, after={after}, settled={settled}"
        );
    }

    #[test]
    fn decay_damping_automation_click_free() {
        assert_step_click_free(
            200.0,
            |c| {
                c.params.decay = 0.2;
                c.params.damping = 0.8;
            },
            |c| {
                c.params.decay = 0.95;
                c.params.damping = 0.05;
            },
        );
    }

    #[test]
    fn saturation_automation_click_free() {
        assert_step_click_free(200.0, |_| {}, |c| c.saturation = 1.0);
    }

    #[test]
    fn tilt_automation_click_free() {
        assert_step_click_free(2000.0, |c| c.output_tilt_db = -12.0, |c| c.output_tilt_db = 12.0);
    }

    /// A gated Non-Linear set to a time shuts there, stays shut, and opens
    /// again on the next hit.
    #[test]
    fn a_gated_nonlinear_shuts_at_its_time_and_opens_on_each_hit() {
        let render = |seconds: f64, hits: &[f64], total_s: f64| -> Vec<f64> {
            let mut c = ReverbChain::new();
            c.set_algorithm_variant(AlgorithmType::NonLinear, 0);
            c.nonlinear.shape = Some(crate::algorithm::NlShape::Gate);
            c.mix = 1.0;
            c.predelay_ms = 0.0;
            c.update(config());
            assert!(c.set_decay_seconds(seconds).is_some(), "Non-Linear takes a time");
            let total = num::f64_to_index(SR * total_s);
            let mut l = vec![0.0; total];
            for &h in hits {
                if let Some(s) = l.get_mut(num::f64_to_index(SR * h)) {
                    *s = 1.0;
                }
            }
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l
        };
        // Where the burst after `from` falls under −40 dB of its peak for good.
        let ends = |out: &[f64], from: f64, to: f64| -> f64 {
            let (a, b) = (num::f64_to_index(SR * from), num::f64_to_index(SR * to));
            let span = out.get(a..b).unwrap_or(&[]);
            let peak = span.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            let last = span.iter().rposition(|v| v.abs() > peak * 0.01).unwrap_or(0);
            from + num::count_to_f64(last) / SR
        };
        for seconds in [0.15, 0.3, 0.6, 1.2, 1.9] {
            let out = render(seconds, &[0.0], seconds + 1.5);
            let end = ends(&out, 0.0, seconds + 1.5);
            assert!((end / seconds - 1.0).abs() < 0.05, "{seconds} s shut at {end} s");
        }
        // Two hits a second apart: two bursts, silence between.
        let out = render(0.3, &[0.0, 1.0], 2.0);
        assert!((ends(&out, 0.0, 0.9) - 0.3).abs() < 0.02, "the first burst");
        assert!((ends(&out, 1.0, 2.0) - 1.3).abs() < 0.02, "the second burst");
        let gap = out.get(num::f64_to_index(SR * 0.4)..num::f64_to_index(SR * 0.95)).unwrap_or(&[]);
        assert!(gap.iter().all(|v| v.abs() < 1e-6), "shut between hits");
    }

    /// Every space with a time model takes one; the timeless ones say so.
    #[test]
    fn a_time_is_taken_where_the_space_has_one() {
        let mut c = ReverbChain::new();
        for (algorithm, variant) in [(AlgorithmType::Room, 0), (AlgorithmType::Hall, 0), (AlgorithmType::Plate, 0)] {
            c.set_algorithm_variant(algorithm, variant);
            assert!(c.decay_for_seconds(1.0).is_some(), "{algorithm:?}");
        }
        c.set_algorithm_variant(AlgorithmType::NonLinear, 0);
        assert!(c.decay_for_seconds(1.0).is_some(), "Non-Linear's window");
        c.set_algorithm_variant(AlgorithmType::Convolution, 0);
        assert!(c.decay_for_seconds(1.0).is_none());
    }

    #[test]
    fn decay_ramp_reaches_target() {
        // After stepping decay up, the new decay must actually take
        // effect (ramp completes): the tail outlives the old setting.
        let tail_energy = |decay: f64, automate: bool| -> f64 {
            let mut c = ReverbChain::new();
            c.set_algorithm(AlgorithmType::Hall);
            c.mix = 1.0;
            c.params.decay = if automate { 0.2 } else { decay };
            c.update(config());
            if automate {
                c.params.decay = decay;
                c.update_params(); // ramped path
            }
            let n = num::f64_to_index(SR) * 2;
            let mut l: Vec<f64> = (0..n)
                .map(|i| {
                    if i < 4800 {
                        (2.0 * PI * 300.0 * num::count_to_f64(i) / SR).sin() * 0.5
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l[(n - 9600)..].iter().map(|x| x * x).sum::<f64>()
        };
        let automated = tail_energy(0.95, true);
        let short = tail_energy(0.2, false);
        assert!(
            automated > short * 10.0,
            "ramped decay change must reach the algorithm: automated={automated}, short={short}"
        );
    }

    /// A Decay Rate EQ shelf must change the decay only in its own region.
    ///
    /// Measured through the whole chain, because the bare FDN already proves
    /// the filter and the feedback path get this right — if a shelf leaks
    /// broadband it is something above the FDN doing it, and this is where
    /// that shows up.
    fn shelf_decay_db_per_s(bands: [crate::algorithm::DecayBand; crate::algorithm::DECAY_BANDS], probe_hz: f64) -> f64 {
        let mut c = ReverbChain::new();
        c.set_algorithm_variant(AlgorithmType::Room, 1); // chamber
        c.mix = 1.0;
        c.params.size = 0.5;
        c.params.decay_bands = bands;
        c.update(config());
        c.set_decay_seconds(2.5);

        let drive = num::f64_to_index(SR * 0.2);
        let total = num::f64_to_index(SR * 4.0);
        let mut l: Vec<f64> = (0..total)
            .map(|i| {
                if i < drive {
                    let env = (PI * num::count_to_f64(i) / num::count_to_f64(drive)).sin();
                    (2.0 * PI * probe_hz * num::count_to_f64(i) / SR).sin() * env
                } else {
                    0.0
                }
            })
            .collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);

        let win = num::f64_to_index(SR * 0.4);
        let a0 = drive.saturating_add(num::f64_to_index(SR * 0.3));
        let b0 = a0.saturating_add(num::f64_to_index(SR * 1.0));
        let energy = |start: usize| -> f64 {
            l[start..(start.saturating_add(win)).min(l.len())]
                .iter()
                .map(|x| x * x)
                .sum::<f64>()
                .max(1e-300)
        };
        10.0 * (energy(b0) / energy(a0)).log10()
    }

    #[test]
    fn a_decay_shelf_localizes_through_the_whole_chain() {
        use crate::algorithm::{DECAY_BANDS, DecayBand};
        let flat = [DecayBand::default(); DECAY_BANDS];
        let mut cut = flat;
        cut[0] = DecayBand {
            shape: 1,
            freq_hz: 300.0,
            rate: 0.5,
            q: 0.707,
        };

        let lf_flat = shelf_decay_db_per_s(flat, 125.0);
        let lf_cut = shelf_decay_db_per_s(cut, 125.0);
        let hf_flat = shelf_decay_db_per_s(flat, 4000.0);
        let hf_cut = shelf_decay_db_per_s(cut, 4000.0);

        assert!(
            lf_cut < lf_flat - 3.0,
            "125 Hz must decay faster with a 0.5x low shelf: {lf_flat:.1} -> {lf_cut:.1} dB/s"
        );
        assert!(
            (hf_cut - hf_flat).abs() < 3.0,
            "4 kHz must be untouched by a 300 Hz low shelf: {hf_flat:.1} -> {hf_cut:.1} dB/s"
        );
    }

    #[test]
    fn multi_band_decay_changes_low_energy() {
        // Excite 100 Hz on a Hall reverb, then STOP, and compare the energy
        // left in the decaying tail with low_decay_mult = 0.3 (kills lows)
        // against 1.0.
        //
        // The excitation has to stop. Driving the sine for the whole buffer
        // and reading its end measures the reverb's steady-state gain at
        // 100 Hz, not how fast it decays — two different things, and the
        // shelf's tonal correction moves the former in the opposite
        // direction to the latter. With the input running throughout, the
        // two cases landed within 2% of each other and the comparison could
        // sit either side of zero.
        let make = |low_mult: f64| -> f64 {
            let mut c = ReverbChain::new();
            c.set_algorithm(AlgorithmType::Hall);
            c.mix = 1.0;
            c.params.decay = 0.5;
            c.params.low_decay_mult = low_mult;
            c.params.high_decay_mult = 1.0;
            c.params.band_crossover_hz = 400.0;
            c.update(config());

            let n = num::f64_to_index(SR) * 3;
            let drive = num::f64_to_index(SR) / 2; // 0.5 s of excitation, then silence
            let mut l: Vec<f64> = (0..n)
                .map(|i| {
                    if i < drive {
                        (2.0 * PI * 100.0 * num::count_to_f64(i) / SR).sin() * 0.4
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            // Energy in the last second — pure tail, well after the input.
            l[(n - num::f64_to_index(SR))..].iter().map(|x| x * x).sum::<f64>()
        };
        let low_kept = make(1.0);
        let low_cut = make(0.3);
        assert!(
            low_cut < low_kept,
            "Lower low_decay_mult should reduce LF tail energy: kept={low_kept}, cut={low_cut}"
        );
    }

    /// A flat Post EQ never touches the samples (`fx.reverb.post-eq`).
    // r[verify fx.reverb.post-eq]
    #[test]
    fn flat_post_eq_is_bit_identical() {
        let render = |set: bool| -> Vec<f64> {
            let mut c = ReverbChain::new();
            c.mix = 1.0;
            if set {
                // Touch the table but leave every band inactive.
                c.post_eq[2].freq_hz = 3000.0;
                c.post_eq[2].q = 2.0;
            }
            c.update(config());
            let mut l: Vec<f64> = (0..9600).map(|i| if i < 8 { 1.0 } else { 0.0 }).collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l
        };
        for (a, b) in render(false).iter().zip(render(true).iter()) {
            assert!((a - b).abs() < 1e-15, "flat post EQ must be bit-identical");
        }
    }

    /// A high-shelf cut on the Post EQ darkens the wet tail, and the
    /// compensation keeps the overall wet level in the same ballpark.
    // r[verify fx.reverb.post-eq]
    #[test]
    fn post_eq_shapes_the_wet_and_stays_level() {
        let render = |gain_db: f64| -> (f64, f64) {
            let mut c = ReverbChain::new();
            c.set_algorithm(AlgorithmType::Hall);
            c.mix = 1.0;
            c.post_eq[0] = PostEqBand {
                shape: 2,
                freq_hz: 3000.0,
                gain_db,
                q: 0.707,
                ..PostEqBand::default()
            };
            c.update(config());
            let n = num::f64_to_index(SR).saturating_mul(2);
            let mut l: Vec<f64> = (0..n).map(|i| if i < 32 { 0.5 } else { 0.0 }).collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            // Total energy, and HF energy via a crude first difference.
            let total: f64 = l.iter().map(|x| x * x).sum();
            let hf: f64 = l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            (total, hf)
        };
        let (flat_total, flat_hf) = render(0.0);
        let (cut_total, cut_hf) = render(-12.0);
        // The comparison is compensated (the wet gain rises to keep the
        // level), so the HF ratio understates the shelf; what matters is a
        // clear darkening at roughly constant level.
        assert!(
            cut_hf < flat_hf * 0.8,
            "a −12 dB high shelf must darken the tail: {flat_hf} → {cut_hf}"
        );
        // Compensated: the overall level moves far less than the 12 dB the
        // shelf takes out of the top.
        let ratio_db = 10.0 * (cut_total / flat_total).log10();
        assert!(ratio_db.abs() < 6.0, "wet-gain compensation failed: total moved {ratio_db:.1} dB");
    }

    /// The Decay Rate EQ stretches the band it boosts: rate 4 on a low
    /// shelf keeps LF tail energy alive far longer than rate 1
    /// (`fx.reverb.decay-eq`).
    // r[verify fx.reverb.decay-eq]
    #[test]
    fn decay_rate_eq_stretches_the_band() {
        let make = |rate: f64| -> f64 {
            let mut c = ReverbChain::new();
            c.set_algorithm(AlgorithmType::Hall);
            c.mix = 1.0;
            c.params.decay = 0.5;
            c.params.decay_bands[0] = crate::algorithm::DecayBand {
                shape: 1,
                freq_hz: 300.0,
                rate,
                q: 0.707,
            };
            c.update(config());
            let n = num::f64_to_index(SR) * 2;
            let mut l: Vec<f64> = (0..n)
                .map(|i| (2.0 * PI * 100.0 * num::count_to_f64(i) / SR).sin() * 0.4 * f64::from(i < 4800))
                .collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l[(n - 9600)..].iter().map(|x| x * x).sum::<f64>()
        };
        let natural = make(1.0);
        let stretched = make(4.0);
        let shortened = make(0.25);
        assert!(
            stretched > natural * 2.0,
            "rate 4 low shelf must extend the LF tail: {natural} → {stretched}"
        );
        assert!(
            shortened < natural * 0.5,
            "rate 0.25 low shelf must shorten the LF tail: {natural} → {shortened}"
        );
    }

    #[test]
    fn pan_zero_is_bit_identical() {
        let render = |pan: f64| -> Vec<f64> {
            let mut c = ReverbChain::new();
            c.mix = 1.0;
            c.pan = pan;
            c.update(config());
            let mut l: Vec<f64> = (0..9600).map(|i| if i < 8 { 1.0 } else { 0.0 }).collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l
        };
        let base = render(0.0);
        // Re-render with the field left at its default (never set).
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.update(config());
        let mut l: Vec<f64> = (0..9600).map(|i| if i < 8 { 1.0 } else { 0.0 }).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        for (a, b) in base.iter().zip(l.iter()) {
            assert!((a - b).abs() < 1e-15, "pan=0 must be bit-identical");
        }
    }

    #[test]
    fn pan_weights_field_but_keeps_far_side() {
        // Mid-left pan: left louder than right, but the right still
        // carries decay (weighted, not muted).
        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Hall);
        c.mix = 1.0;
        c.pan = -0.5;
        c.update(config());
        let n = 48000;
        let mut l: Vec<f64> = (0..n).map(|i| if i < 8 { 1.0 } else { 0.0 }).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let el: f64 = l.iter().map(|x| x * x).sum();
        let er: f64 = r.iter().map(|x| x * x).sum();
        assert!(el > er * 1.5, "left must be weighted: L={el}, R={er}");
        assert!(er > el * 0.05, "right must still carry decay at mid pan: L={el}, R={er}");

        // Full left: right side essentially gone.
        let mut c2 = ReverbChain::new();
        c2.set_algorithm(AlgorithmType::Hall);
        c2.mix = 1.0;
        c2.pan = -1.0;
        c2.update(config());
        let mut l2: Vec<f64> = (0..n).map(|i| if i < 8 { 1.0 } else { 0.0 }).collect();
        let mut r2 = l2.clone();
        c2.process(&mut l2, &mut r2);
        let el2: f64 = l2.iter().map(|x| x * x).sum();
        let er2: f64 = r2.iter().map(|x| x * x).sum();
        assert!(er2 < el2 * 1e-6, "full-left pan should mute the right wet: L={el2}, R={er2}");
    }

    #[test]
    fn trem_zero_is_bit_identical_and_dry_untouched() {
        let render = |depth: f64, mix: f64| -> Vec<f64> {
            let mut c = ReverbChain::new();
            c.mix = mix;
            c.trem_depth = depth;
            c.trem_rate_hz = 6.0;
            c.update(config());
            let mut l: Vec<f64> = (0..9600).map(|i| (2.0 * PI * 220.0 * f64::from(i) / SR).sin() * 0.5).collect();
            let mut r = l.clone();
            c.process(&mut l, &mut r);
            l
        };
        // depth 0 == default, bit-identical.
        let off = render(0.0, 1.0);
        let base = render(-0.0, 1.0);
        for (a, b) in off.iter().zip(base.iter()) {
            assert!((a - b).abs() < 1e-15);
        }
        // mix 0 (all dry): trem must not touch the output at all.
        let dry_trem = render(1.0, 0.0);
        let dry_plain = render(0.0, 0.0);
        for (a, b) in dry_trem.iter().zip(dry_plain.iter()) {
            assert!((a - b).abs() < 1e-12, "trem must be wet-only");
        }
    }

    #[test]
    fn trem_modulates_wet_at_set_rate() {
        // Full-wet steady sine through a frozen-ish long hall: the wet
        // envelope should dip periodically at ~4 Hz (12000 samples).
        let mut c = ReverbChain::new();
        c.set_algorithm(AlgorithmType::Hall);
        c.mix = 1.0;
        c.params.decay = 0.9;
        c.trem_depth = 1.0;
        c.trem_rate_hz = 4.0;
        c.update(config());

        let n = 96000;
        let mut l: Vec<f64> = (0..n).map(|i| (2.0 * PI * 220.0 * num::count_to_f64(i) / SR).sin() * 0.5).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);

        // RMS in 1000-sample windows over the steady-state region.
        let win = 1000;
        let rms: Vec<f64> = (24000..n - win)
            .step_by(win)
            .map(|s| (l[s..s + win].iter().map(|x| x * x).sum::<f64>() / num::count_to_f64(win)).sqrt())
            .collect();
        let max = rms.iter().copied().fold(0.0f64, f64::max);
        let min = rms.iter().copied().fold(f64::MAX, f64::min);
        assert!(
            min < max * 0.6,
            "trem at depth 1 should visibly modulate the wet envelope: min={min}, max={max}"
        );
    }

    #[test]
    fn output_tilt_changes_spectrum() {
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.output_tilt_db = -12.0; // dark
        c.update(config());
        let mut l: Vec<f64> = (0..4800).map(|i| (2.0 * PI * 8000.0 * f64::from(i) / SR).sin() * 0.5).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let dark_hf: f64 = l.iter().map(|x| x * x).sum();

        let mut c2 = ReverbChain::new();
        c2.mix = 1.0;
        c2.output_tilt_db = 12.0; // bright
        c2.update(config());
        let mut l2: Vec<f64> = (0..4800).map(|i| (2.0 * PI * 8000.0 * f64::from(i) / SR).sin() * 0.5).collect();
        let mut r2 = l2.clone();
        c2.process(&mut l2, &mut r2);
        let bright_hf: f64 = l2.iter().map(|x| x * x).sum();

        assert!(
            bright_hf > dark_hf,
            "Bright tilt should keep more HF energy than dark: bright={bright_hf}, dark={dark_hf}"
        );
    }

    #[test]
    fn infinite_mode_keeps_feeding_input() {
        let sr = 48000.0;
        let cfg = dsp_core::audio::AudioConfig {
            sample_rate: sr,
            max_buffer_size: 256,
        };
        let run = |mode: InfiniteMode| -> f64 {
            let mut c = ReverbChain::new();
            c.mix = 1.0;
            c.params.decay = 0.4;
            c.update(cfg);
            // Excite, engage the footswitch, then keep playing.
            let mut buf_l = [0.0f64; 256];
            let mut buf_r = [0.0f64; 256];
            let mut feed = |c: &mut ReverbChain, level: f64, blocks: usize| -> f64 {
                let mut energy = 0.0;
                for b in 0..blocks {
                    for i in 0..256 {
                        let t = num::count_to_f64(b * 256 + i);
                        let x = (core::f64::consts::TAU * 220.0 * t / sr).sin() * level;
                        buf_l[i] = x;
                        buf_r[i] = x;
                    }
                    c.process(&mut buf_l, &mut buf_r);
                    energy += buf_l.iter().map(|x| x * x).sum::<f64>();
                }
                energy
            };
            feed(&mut c, 0.5, 40);
            c.freeze = true;
            c.infinite_mode = mode;
            c.update(cfg);
            // While held: play MUCH louder. Freeze must ignore it;
            // Infinite must fold it into the wash.
            feed(&mut c, 0.9, 40)
        };
        let frozen = run(InfiniteMode::Freeze);
        let infinite = run(InfiniteMode::Infinite);
        assert!(
            infinite > frozen * 1.3,
            "Infinite should keep absorbing input: {infinite} vs frozen {frozen}"
        );
    }

    #[test]
    fn infinite_mode_off_disables_the_switch() {
        let sr = 48000.0;
        let cfg = dsp_core::audio::AudioConfig {
            sample_rate: sr,
            max_buffer_size: 256,
        };
        let mut c = ReverbChain::new();
        c.mix = 1.0;
        c.params.decay = 0.3;
        c.infinite_mode = InfiniteMode::Off;
        c.freeze = true; // footswitch held, but mode Off = no-op
        c.update(cfg);
        let mut buf_l = [0.0f64; 256];
        let mut buf_r = [0.0f64; 256];
        // One burst block, then silence: the tail must DECAY.
        for i in 0..256 {
            buf_l[i] = if i < 64 { 0.8 } else { 0.0 };
            buf_r[i] = buf_l[i];
        }
        c.process(&mut buf_l, &mut buf_r);
        let mut early = 0.0;
        let mut late = 0.0;
        for b in 0..80 {
            buf_l.fill(0.0);
            buf_r.fill(0.0);
            c.process(&mut buf_l, &mut buf_r);
            let e: f64 = buf_l.iter().map(|x| x * x).sum();
            if b < 10 {
                early += e;
            } else if b >= 70 {
                late += e;
            }
        }
        assert!(late < early * 0.5, "mode Off must not sustain: early {early} late {late}");
    }
}
