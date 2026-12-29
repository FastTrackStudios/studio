//! The drum trigger on the engine: `drum-trigger-dsp`'s detection chain
//! ([`TriggerChain::detect_tick`]) as a [`processor::Processor`], what FTS
//! Trigger was (old Studio's `plugins/fx/trigger` at `6985ad98f`). It
//! detects hits and plays nothing of its own: every hit is a note.
//!
//! Ports: `in` (sound: the drum, or its trigger), `out` (that sound,
//! untouched but late by the latency; with Listen on, silence and a 2 ms
//! click at each hit, for setting the threshold) and `midi` out (a note-on
//! at each hit's onset, its velocity from the hit's level, and a note-off
//! 4 ms later, carried into later blocks when it has to be).
//!
//! **Latency: how late a hit is found** ([`latency_of`]). A hit is found
//! once the level has held above the threshold for the confirmation window
//! (Sensitivity), and an FFT algorithm finds it later still, by its FFT's
//! latency. The trigger declares that, and plays both the sound and the
//! notes that late: each note lands exactly on its hit's onset in the sound
//! it passes on, never clamped to a block's start, and the graph lines up
//! everything else (another track's instrument playing these notes is in
//! time with the drums). The latency follows Sensitivity and the algorithm
//! through its controller ([`TriggerController::latency`]); in a graph the
//! trigger moves to a new one on the block the graph does
//! ([`Processor::compensate`]), and until then a hit found later than the
//! latency allows is played as soon as it's found. Run by hand it moves at
//! once.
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
use dsp_core::playable;
use dynamics_dsp::history::Point;
use dynamics_dsp::panel::{self, Tap};
use midi::{Midi, MidiEvent};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Events, Inputs, Outputs, Port, Processor};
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
    /// Notes and note-offs on their way to later blocks.
    #[init([None; PENDING])]
    pending: [Option<Pending>; PENDING],
    #[init(Click::default())]
    click: Click,
    /// How late each algorithm finds a hit beyond its window, for the
    /// latency: the controller's copy, and the processor's.
    #[control]
    control_latencies: [u32; ALGORITHMS],
    latencies: [u32; ALGORITHMS],
    /// The latency the graph compensates, once it has said (`None` run by
    /// hand: then the latency of the values playing).
    granted: Option<u32>,
    /// The sound on its way out, one ring per side, as long as the most
    /// latency, written at `at`.
    lines: [Vec<f32>; 2],
    at: usize,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

/// A panel's end: how loud what the detector hears was, and every hit.
#[derive(Clone)]
pub struct Reader(panel::Reader);

impl Reader {
    /// Look: `input_trace` (dB, the oldest first) and `sidechain` (now) are
    /// what the detector hears; `hit_levels` how loud each hit was where it
    /// was found, silence between them, and `hit_velocities` the note it
    /// played (1 to 127, 0 between them).
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let feeds = self.0.feeds().into_iter();
        let feeds = feeds.filter_map(|(name, values)| match name.as_str() {
            "input_trace" | "sidechain" => Some((name, values)),
            "output_trace" => Some(("hit_levels".into(), values)),
            "gain_reduction_trace" => Some(("hit_velocities".into(), values)),
            _ => None,
        });
        feeds.collect()
    }
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::output::<Audio>("out"),
    Port::output::<Midi>("midi"),
];

/// How many algorithms there are.
const ALGORITHMS: usize = DetectAlgorithm::ALL.len();

/// How many notes and note-offs can wait for a later block. Hits are at
/// least 5 ms apart (the shortest retrigger), so at the most latency
/// (10 ms and the slowest FFT) a few dozen at most are on their way.
const PENDING: usize = 64;

/// How late each algorithm finds a hit beyond the confirmation window, at
/// `rate`: its FFT's latency (none for the peak envelope). Made on the
/// control side: each spectral detector allocates.
#[must_use]
pub fn algorithm_latencies(rate: SampleRate, max_frames: u32) -> [u32; ALGORITHMS] {
    core::array::from_fn(|n| {
        let mut values = Values::default();
        values.0[ALGORITHM] = n as f64;
        chain(&values, rate, max_frames).latency_samples() as u32
    })
}

/// How late `values` find a hit after its onset, at `rate`, frames: their
/// confirmation window and their algorithm's latency (`latencies`, from
/// [`algorithm_latencies`]). The trigger's latency.
#[must_use]
pub fn latency_of(values: &Values, rate: SampleRate, latencies: &[u32; ALGORITHMS]) -> u32 {
    values.confirmation(rate) + latencies[index(values.0[ALGORITHM]).min(ALGORITHMS - 1)]
}

/// The most latency the trigger can have: the longest confirmation window
/// and the slowest algorithm.
#[must_use]
pub fn most_latency(rate: SampleRate, latencies: &[u32; ALGORITHMS]) -> u32 {
    let mut longest = Values::default();
    longest.0[SENSITIVITY] = drum_trigger::parameters()[SENSITIVITY].plain(Normalized::new(1.0));
    longest.confirmation(rate) + latencies.iter().copied().max().unwrap_or(0)
}

/// Put `event` out: in this block of `frames` if it falls in it, else on
/// its way to a later one in `pending` (dropped if there's no room: no
/// worse than a late note).
fn send(pending: &mut [Option<Pending>; PENDING], midi: Option<&mut Events<MidiEvent>>, event: Pending, frames: u32) {
    if event.at < frames {
        if let Some(midi) = midi {
            // A full buffer drops it: no worse than a late note.
            let _ = midi.push(event.event(event.at));
        }
    } else if let Some(slot) = pending.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(Pending {
            at: event.at - frames,
            ..event
        });
    }
}

/// A note-on (with its velocity) or a note-off, on its way to a later block.
#[derive(Debug, Clone, Copy)]
struct Pending {
    /// Frames from the next block's start.
    at: u32,
    note: u8,
    /// `Some` for a note-on.
    velocity: Option<u8>,
}

impl Pending {
    fn event(self, at: u32) -> MidiEvent {
        match self.velocity {
            Some(velocity) => MidiEvent::note_on(at, CHANNEL, self.note, velocity),
            None => MidiEvent::note_off(at, CHANNEL, self.note),
        }
    }
}

impl Trigger {
    /// A drum trigger at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the peak envelope at −30 dB, playing a
    /// kick).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (TriggerController, TriggerProcessor) {
        Trigger::with_values(Values::default(), rate, max_frames)
    }

    /// One with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (TriggerController, TriggerProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let latencies = algorithm_latencies(rate, max_frames);
        let most = most_latency(rate, &latencies) as usize;
        let (tap, reader) = panel::tap(f64::from(rate.hz()));
        let shown = Reader(reader);
        Trigger::pair(
            (values, drum_trigger::parameters()),
            (rate, max_frames),
            returns,
            collector,
            Box::new(chain(&values, rate, max_frames)),
            (values, rate, max_frames),
            latencies,
            latencies,
            None,
            [vec![0.0; most], vec![0.0; most]],
            0,
            shown,
            tap,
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
            let at = held
                .1
                .iter()
                .position(|p| p.id == *id)
                .ok_or_else(|| TriggerError::NoSuchParameter { id: id.clone() })?;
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
        self.set(
            &id.ok_or(TriggerError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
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

    /// The latency the parameters as last set have ([`latency_of`]): what
    /// the graph is to compensate.
    #[must_use]
    pub fn latency(&self) -> u32 {
        let rate = self.format.lock().0;
        latency_of(&self.values(), rate, &self.control_latencies.lock())
    }

    /// The most latency the trigger can have ([`most_latency`]).
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        let rate = self.format.lock().0;
        most_latency(rate, &self.control_latencies.lock())
    }

    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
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
    /// How late the sound and the notes are played: the latency granted,
    /// or (run by hand) the values'. Never more than the lines hold.
    fn delay(&self) -> u32 {
        let (values, rate, _) = self.playing;
        let delay = self.granted.unwrap_or_else(|| latency_of(&values, rate, &self.latencies));
        delay.min(self.lines[0].len() as u32)
    }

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
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.chain.reset();
    }

    fn name(&self) -> &'static str {
        "drum-trigger"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// The latency it plays at: the granted one in a graph, its values' by hand.
    fn latency(&self) -> u32 {
        self.delay()
    }

    /// The graph compensates `frames` from this block: the sound and the
    /// notes move to it now.
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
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
        let (note, listen) = (values.note(), values.listen());
        // How late a hit is found, and how late it's played.
        let (found, delay) = (latency_of(&values, rate, &self.latencies), self.delay());

        // What was on its way: out now, or still later.
        for slot in &mut self.pending {
            match *slot {
                Some(event) if event.at < frames => {
                    if let Some(midi) = outputs.get_mut::<Midi>(1) {
                        let _ = midi.push(event.event(event.at));
                    }
                    *slot = None;
                }
                Some(event) => {
                    *slot = Some(Pending {
                        at: event.at - frames,
                        ..event
                    });
                }
                None => {}
            }
        }
        let Some(input) = inputs.get::<Audio>(0) else { return };
        if input.channels() == 0 {
            return;
        }
        let length = self.lines[0].len();
        let right_channel = 1.min(input.channels() - 1);
        // With no panel open neither is taken in.
        let watched = self.tap.is_watched();
        let (mut loudest, mut hardest) = (0.0_f64, 0_u8);
        for k in 0..(frames as usize).min(input.frames()) {
            let (left, right) = (input.channel(0)[k], input.channel(right_channel)[k]);
            let heard = self.chain.hears(f64::from(playable(left)), f64::from(playable(right)));
            if watched {
                loudest = loudest.max(heard.abs());
            }
            if let Some(hit) = self.chain.found(heard) {
                // Its onset was `found` frames ago: played `delay` late, it
                // lands here (or, while a longer latency waits for the
                // graph, as soon as it can).
                let at = (k as u32 + delay).saturating_sub(found);
                let velocity = velocity(hit);
                hardest = hardest.max(velocity);
                let on = Pending {
                    at,
                    note,
                    velocity: Some(velocity),
                };
                let off = Pending {
                    at: at + note_length,
                    velocity: None,
                    ..on
                };
                send(&mut self.pending, outputs.get_mut::<Midi>(1), on, frames);
                send(&mut self.pending, outputs.get_mut::<Midi>(1), off, frames);
                if listen {
                    self.click = Click {
                        left: click_length,
                        phase: 0.0,
                        gain: 0.25 + 0.5 * f32::from(velocity) / 127.0,
                    };
                }
            }
            // The sound, or with Listen on the click in its place from the
            // frame the hit was found, out as it was `delay` frames ago.
            let sound = if listen {
                let click = self.click.next(click_step);
                [click, click]
            } else {
                [left, right]
            };
            let played = if length == 0 {
                sound
            } else {
                let back = (self.at + length - delay as usize) % length;
                let old = [self.lines[0][back], self.lines[1][back]];
                self.lines[0][self.at] = sound[0];
                self.lines[1][self.at] = sound[1];
                self.at = (self.at + 1) % length;
                if delay == 0 { sound } else { old }
            };
            if let Some(out) = outputs.get_mut::<Audio>(0) {
                for channel in 0..out.channels() {
                    if let Some(sample) = out.channel_mut(channel).get_mut(k) {
                        *sample = played[channel.min(1)];
                    }
                }
            }
        }
        if watched {
            let input_db = panel::db(loudest as f32);
            let hit = hardest > 0;
            let point = Point {
                input_db,
                output_db: if hit { input_db } else { Point::default().output_db },
                // A trace's third is what is taken away, said the other way.
                reduction_db: -f32::from(hardest),
            };
            self.tap.play(input.frames().min(frames as usize), point);
        }
    }
}

#[cfg(test)]
mod tests;
