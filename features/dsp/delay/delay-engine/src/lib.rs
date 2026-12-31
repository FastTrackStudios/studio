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

use std::sync::Arc;

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use delay::filters::{BANDS, Band, Routing, Shape};
use delay::{DelayStyle, MAX_TIME_MS, MIN_TIME_MS, PARAMETER_COUNT, PLACED_TAPS, Repeat, id, numbered, place};
use delay_dsp::DelayChain;
use delay_dsp::taps::Placed;
use delay_dsp::{loop_fx, pattern};
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::playable;
use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

mod live;
mod meters;

pub use meters::Meters;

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

/// The places in a group, from its start ([`place`]).
mod side {
    pub const BOOST: usize = 0;
    pub const STEREO: usize = 1;
    pub const CROSS: usize = 2;
    pub const INVERT_LEFT: usize = 3;
    pub const INVERT_RIGHT: usize = 4;
    pub const PAN: usize = 5;
    pub const WIDTH: usize = 6;
}
mod colour {
    pub const FREEZE: usize = 0;
    pub const DUCK_LOOP: usize = 1;
    pub const TIME_CHANGE: usize = 2;
    pub const DIFFUSION: usize = 3;
    pub const DIFFUSION_SIZE: usize = 4;
    pub const DIFFUSION_PLACE: usize = 5;
    pub const PITCH: usize = 6;
    pub const PITCH_PLACE: usize = 7;
}

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, String)> {
    let mut all: Vec<(usize, String)> = [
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
        (place::UNITY_CENTER, id::UNITY_CENTER),
        (place::RIGHT_LATE, id::RIGHT_LATE),
        (CHARACTER_A, id::CHARACTER_A),
        (CHARACTER_B, id::CHARACTER_B),
        (place::FILTER_ROUTING, id::FILTER_ROUTING),
        (place::FILTER_ROUTING + 1, id::FILTER_AUTO_MUTE),
        (place::SIDES + side::BOOST, id::BOOST),
        (place::SIDES + side::STEREO, id::STEREO),
        (place::SIDES + side::CROSS, id::CROSS),
        (place::SIDES + side::INVERT_LEFT, id::INVERT_LEFT),
        (place::SIDES + side::INVERT_RIGHT, id::INVERT_RIGHT),
        (place::SIDES + side::PAN, id::PAN),
        (place::SIDES + side::WIDTH, id::WIDTH),
        (place::COLOUR + colour::FREEZE, id::FREEZE),
        (place::COLOUR + colour::DUCK_LOOP, id::DUCK_LOOP),
        (place::COLOUR + colour::TIME_CHANGE, id::TIME_CHANGE),
        (place::COLOUR + colour::DIFFUSION, id::DIFFUSION),
        (place::COLOUR + colour::DIFFUSION_SIZE, id::DIFFUSION_SIZE),
        (place::COLOUR + colour::DIFFUSION_PLACE, id::DIFFUSION_PLACE),
        (place::COLOUR + colour::PITCH, id::PITCH),
        (place::COLOUR + colour::PITCH_PLACE, id::PITCH_PLACE),
        (place::TAPS, id::TAPS),
        (place::TAPS + 1, id::MAIN_LEVEL),
        (place::TAPS + 2, id::MAIN_PAN),
    ]
    .map(|(at, id)| (at, id.to_string()))
    .to_vec();
    for band in 0..BANDS {
        let ids = [
            id::FILTER_ON,
            id::FILTER_SHAPE,
            id::FILTER_FREQUENCY,
            id::FILTER_GAIN,
            id::FILTER_Q,
            id::FILTER_SLOPE,
            id::FILTER_PAN,
        ];
        all.extend(
            ids.iter()
                .zip(place::FILTERS + band * place::FILTER..)
                .map(|(id, at)| (at, numbered(id, band + 1))),
        );
    }
    for tap in 0..PLACED_TAPS {
        let ids = [id::TAP_ON, id::TAP_TIME, id::TAP_LEVEL, id::TAP_PAN];
        all.extend(
            ids.iter()
                .zip(place::TAPS + 3 + tap * place::TAP..)
                .map(|(id, at)| (at, numbered(id, tap + 1))),
        );
    }
    all
}

/// The loop's filters as `values` have them, and how they're joined.
#[must_use]
pub fn filters(values: &Values) -> ([Band; BANDS], Routing) {
    let index = |v: f64| v.round().max(0.0) as usize;
    let bands = core::array::from_fn(|band| {
        let at = place::FILTERS + band * place::FILTER;
        let [on, shape, hz, gain_db, q, slope, pan] = core::array::from_fn(|k| values.0[at + k]);
        Band {
            on: on >= 0.5,
            shape: Shape::from_index(index(shape)),
            hz,
            gain_db,
            q,
            slope: index(slope),
            pan,
        }
    });
    (bands, Routing::from_index(index(values.0[place::FILTER_ROUTING])))
}

/// What the loop does to a repeat, as `values` have it.
fn in_loop(values: &Values) -> loop_fx::Settings {
    let v = &values.0;
    let (bands, routing) = filters(values);
    let place_of = |at: usize| v[place::COLOUR + at] < 0.5;
    loop_fx::Settings {
        bands,
        routing,
        auto_mute: v[place::FILTER_ROUTING + 1] >= 0.5,
        cross: v[place::SIDES + side::CROSS],
        invert: [
            v[place::SIDES + side::INVERT_LEFT] >= 0.5,
            v[place::SIDES + side::INVERT_RIGHT] >= 0.5,
        ],
        ping_pong: v[place::SIDES + side::STEREO] >= 0.5,
        pushed: v[place::SIDES + side::BOOST] > 0.0,
        diffusion: if place_of(colour::DIFFUSION_PLACE) {
            v[place::COLOUR + colour::DIFFUSION]
        } else {
            0.0
        },
        diffusion_size: v[place::COLOUR + colour::DIFFUSION_SIZE],
        pitch: if place_of(colour::PITCH_PLACE) {
            v[place::COLOUR + colour::PITCH]
        } else {
            0.0
        },
    }
}

/// The machine's own level and pan, and the placed taps.
fn taps(values: &Values) -> (Placed, [Placed; PLACED_TAPS]) {
    let v = &values.0;
    let main = Placed {
        on: true,
        share: 1.0,
        level: v[place::TAPS + 1],
        pan: v[place::TAPS + 2],
    };
    let placed = core::array::from_fn(|tap| {
        let at = place::TAPS + 3 + tap * place::TAP;
        Placed {
            on: v[at] >= 0.5,
            share: v[at + 1],
            level: v[at + 2],
            pan: v[at + 3],
        }
    });
    (main, placed)
}

/// A time in ms: `free_ms`, or (synced) note value `note` at `tempo` (bpm;
/// without one, the free time: a host with no transport writes the note's
/// time there). Within the contract's range; a synced one is halved or
/// doubled into the machine's own.
fn time_ms(style: DelayStyle, sync: bool, free_ms: f64, note: f64, tempo: Option<f64>) -> f64 {
    let time = SyncedTime {
        mode: if sync { TimeMode::Synced } else { TimeMode::Free },
        free_ms,
        division: MusicalTime::from_param(note.round() as i32),
    };
    if sync {
        style.note_in_range_ms(time.resolve_ms(tempo))
    } else {
        time.resolve_ms_clamped(tempo, MIN_TIME_MS, MAX_TIME_MS)
    }
}

/// Both sides' times, ms.
fn times(values: &Values, tempo: Option<f64>) -> [f64; 2] {
    let v = &values.0;
    let sync = v[TIME_SYNC] >= 0.5;
    let style = values.profile().style;
    let left = time_ms(style, sync, v[TIME_LEFT], v[NOTE_LEFT], tempo);
    // Link mirrors the left time onto the right, note value included.
    let right = if v[LINK] >= 0.5 {
        left
    } else {
        time_ms(style, sync, v[TIME_RIGHT], v[NOTE_RIGHT], tempo)
    };
    [left, right]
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
    let [left, right] = times(values, tempo);
    for (engine, time) in [(&mut chain.delay_l, left), (&mut chain.delay_r, right)] {
        engine.time_ms = time;
        engine.feedback = v[FEEDBACK];
        // Tone is the feedback loop's high cut.
        engine.hicut_freq = tone_hz(v[TONE]);
        // These two have a tone of their own: at half, where it's always been.
        let turned = engine.hicut_freq / tone_hz(0.5);
        engine.bbd_tone = 4000.0 * turned;
        engine.oilcan_tone = 2500.0 * turned;
        engine.drive = v[DRIVE];
        // Wobble: the rates stay at the engine's own.
        engine.wow_depth = v[WOW];
        engine.flutter_depth = v[FLUTTER];
    }
    // The amount doubles as the switch (0 is off).
    chain.duck_gate = v[place::COLOUR + colour::DUCK_LOOP] >= 0.5;
    chain.ducking_enabled = v[DUCK] > 0.001 || chain.duck_gate;
    chain.ducker.amount = v[DUCK];
    chain.ducker.threshold = 0.1;
    chain.mix = v[MIX];
    chain.unity_center = v[place::UNITY_CENTER] >= 0.5;
    chain.lr_offset_ms = v[place::RIGHT_LATE];
    chain.boost = v[place::SIDES + side::BOOST];
    chain.in_loop = in_loop(values);
    chain.starts_right = v[place::SIDES + side::STEREO] >= 1.5;
    [chain.pan_l, chain.pan_r] = pattern::line_pans(v[place::SIDES + side::PAN]);
    chain.width = v[place::SIDES + side::WIDTH];
    chain.freeze = v[place::COLOUR + colour::FREEZE] >= 0.5;
    chain.time_jumps = v[place::COLOUR + colour::TIME_CHANGE] >= 0.5;
    let after = |place: usize, amount: usize| {
        if v[place::COLOUR + place] >= 0.5 {
            v[place::COLOUR + amount]
        } else {
            0.0
        }
    };
    chain.after = (
        after(colour::DIFFUSION_PLACE, colour::DIFFUSION),
        v[place::COLOUR + colour::DIFFUSION_SIZE],
        after(colour::PITCH_PLACE, colour::PITCH),
    );
    chain.taps.on = v[place::TAPS] >= 0.5;
    (chain.taps.main, chain.taps.placed) = taps(values);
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
/// allocates). A new chain starts with no repeats, as the plug-in's engines
/// did on a profile change.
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

/// The first `most` repeats of a delay set to `values`, at `tempo` (bpm; for
/// a synced time), up to `until_ms`, earliest first: the machine's real taps
/// and heads, the placed ones, and how the loop throws them between the
/// sides. Runs no sound: a panel asks when a value changes.
#[must_use]
pub fn repeats(values: &Values, tempo: Option<f64>, until_ms: f64, most: usize) -> Vec<Repeat> {
    let v = &values.0;
    let style = values.profile().style;
    let times = times(values, tempo);
    let (least, longest) = style.time_range_ms();
    let loops = in_loop(values);
    let field = matches!(style, DelayStyle::Drum | DelayStyle::MultiTap | DelayStyle::Spectral);
    let bounces = loops.ping_pong && style != DelayStyle::Reverb;
    let one_tap = matches!(
        style,
        DelayStyle::Tape
            | DelayStyle::Clean
            | DelayStyle::Bbd
            | DelayStyle::LoFi
            | DelayStyle::Shimmer
            | DelayStyle::Pitch
            | DelayStyle::Filter
    );
    // One machine for both sides plays the left's time.
    let split = field && loops.sides_differ();
    let times = if field && !split { [times[0]; 2] } else { times };
    pattern::repeats(
        &pattern::Setup {
            style,
            time_ms: times.map(|t| t.clamp(least, longest)),
            feedback: v[FEEDBACK] + v[place::SIDES + side::BOOST],
            cross: loops.cross,
            invert: loops.invert,
            ping_pong: loops.ping_pong.then_some(usize::from(v[place::SIDES + side::STEREO] >= 1.5)),
            frozen: v[place::COLOUR + colour::FREEZE] >= 0.5,
            offset_ms: if field || bounces { 0.0 } else { SIDE_OFFSET_MS },
            late_ms: if loops.pitch == 0.0 || one_tap { 0.0 } else { loop_fx::LATE_MS },
            width: v[place::SIDES + side::WIDTH],
            pan: v[place::SIDES + side::PAN],
            taps: (v[place::TAPS] >= 0.5).then(|| taps(values)),
        },
        until_ms,
        most,
    )
}

/// How late the right side plays, ms (the chain's own default, which the
/// parameters don't reach): what spreads a linked pair.
const SIDE_OFFSET_MS: f64 = 8.0;

/// The filters' curve on one side (0 left) as `values` have them, in dB at
/// each of `hz`: one trip round the loop. `rate` is the engine's.
pub fn filter_curve(values: &Values, side: usize, rate: f64, hz: &[f64], out: &mut [f64]) {
    let (bands, routing) = filters(values);
    delay_dsp::loop_filter::response(&bands, routing, side, rate, hz, out);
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
    /// What a panel draws of it.
    #[control]
    shown: Arc<Meters>,
    meters: Arc<Meters>,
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
    /// It has played a block: something may ring in it.
    has_played: bool,
    /// Where the transport is, carried from block to block, and one
    /// block's runs of it.
    follow: Follow,
    runs: Vec<Run>,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    /// What its envelopes hold.
    automated: Automated,
    mix_events: Vec<(u64, f64)>,
    mix_targets: Vec<f64>,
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
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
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
        let meters = Arc::new(Meters::new(config.sample_rate));
        // The chain is made already: nothing is published until a value is set.
        Delay::pair(
            (values, delay::parameters()),
            config,
            Arc::clone(&meters),
            meters,
            returns,
            collector,
            chain,
            config,
            values,
            None,
            false,
            Follow::default(),
            Vec::with_capacity(RUNS),
            vec![0.0; frames],
            vec![0.0; frames],
            Automated::new(delay::parameters()),
            Vec::with_capacity(frames),
            Vec::with_capacity(frames),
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

    /// The wet signal's levels and spectrum, and what went in over the last
    /// seconds: what lights a panel's repeats.
    #[must_use]
    pub fn meters(&self) -> Arc<Meters> {
        Arc::clone(&self.shown.lock())
    }

    /// The first `most` repeats as the delay is set, at `tempo` (bpm; for a
    /// synced time), up to `until_ms`: when each comes, how loud on each
    /// side ([`repeats`]).
    #[must_use]
    pub fn repeats(&self, tempo: Option<f64>, until_ms: f64, most: usize) -> Vec<Repeat> {
        repeats(&self.values(), tempo, until_ms, most)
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

    /// Its mix rides every frame; the rest at the start of a block.
    fn automation(&self, index: u32) -> processor::Automation {
        if index as usize == MIX {
            processor::Automation::EveryFrame
        } else {
            processor::Automation::BlockStart
        }
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        if index as usize == MIX && value.is_finite() && self.mix_events.len() < self.mix_events.capacity() {
            self.mix_events.push((at, value.clamp(0., 1.)));
        }
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
        self.mix_events.clear();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.left.len());
        self.mix_targets.clear();
        if !self.mix_events.is_empty() {
            let mut mix = self.playing.0[MIX];
            for (when, value) in self.mix_events.drain(..) {
                let offset = (when.saturating_sub(block.start) as usize).min(frames);
                self.mix_targets.resize(offset, mix);
                mix = value;
            }
            self.mix_targets.resize(frames, mix);
        }
        let mut arrived = false;
        let mut leaving = None;
        while let Some((chain, values)) = self.chains.pop() {
            let replaced = core::mem::replace(&mut self.chain, chain);
            // The first is the one sounding: it's let go of below.
            if leaving.is_none() {
                leaving = Some(replaced);
            } else {
                self.returns.give(replaced);
            }
            self.playing = values;
            arrived = true;
        }
        if arrived && self.tempo.is_some() {
            // One just made starts at its synced time, not gliding to it
            // from the free one. (Its lines are empty: clearing them all
            // again would take longer than a block has.)
            for engine in [&mut self.chain.delay_l, &mut self.chain.delay_r] {
                if !engine.can_jump() {
                    engine.reset();
                }
            }
            sync_at(&mut self.chain, &self.playing, self.config, self.tempo);
            for engine in [&mut self.chain.delay_l, &mut self.chain.delay_r] {
                engine.jump(engine.time_ms);
            }
        }
        if self.values.updated() | self.automated.moved() | arrived {
            let set = *self.values.read();
            let mut values = set;
            // One that needs another chain is the control side's to send: not
            // from an envelope.
            self.automated.over(&mut values.0, |next| !rebuilds(&set, &Values(*next)));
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
        let mut seen = self.meters.begin(&self.left[..frames], &self.right[..frames]);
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
        if !self.has_played
            && let Some(&initial) = self.mix_targets.first()
        {
            self.chain.mix = initial;
        }
        // Without a timeline there may be no first tempo event to
        // initialize the ramps from the saved and automated controls.
        if !self.has_played && frames != 0 && self.runs.first().is_none_or(|run| run.offset != 0) {
            self.chain.reset();
            self.chain.update(self.config);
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
                let first = self.tempo.is_none() && !self.has_played && run.offset == 0;
                self.tempo = Some(run.bpm);
                self.meters.set_tempo(run.bpm);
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
                self.chain.process_with_mix(
                    &mut self.left[at..from],
                    &mut self.right[at..from],
                    self.mix_targets.get(at..from).unwrap_or_default(),
                    |wet| seen.wet(wet),
                );
            }
            self.chain.process_with_mix(
                &mut self.left[from..end],
                &mut self.right[from..end],
                self.mix_targets.get(from..end).unwrap_or_default(),
                |wet| seen.wet(wet),
            );
            at = end;
        }
        if at < frames {
            self.chain.process_with_mix(
                &mut self.left[at..frames],
                &mut self.right[at..frames],
                self.mix_targets.get(at..frames).unwrap_or_default(),
                |wet| seen.wet(wet),
            );
        }
        seen.end();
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
