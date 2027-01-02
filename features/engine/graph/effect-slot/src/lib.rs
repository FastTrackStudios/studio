//! An effect slot in the graph. The assembly makes the effect's own
//! processor (a built-in, a hosted plug-in's, a signal chain) and puts it in
//! an [`EffectSlot`], which the graph runs in its place: same name, same
//! ports, same latency. What the slot adds is what `fx_chain::Slot` says
//! beside the effect:
//!
//! - **Wet**: `out = wet × effect + (1 − wet) × dry`, the dry sound taken
//!   from the slot's `in` and **delayed by the effect's latency**, so the
//!   two are aligned (a 64-frame effect at half wet doesn't comb).
//! - **Bypass, without a click**: bypassing moves the effect's share to 0
//!   over [`FADE_SECONDS`] (10 ms), a straight line, frame by frame; turning
//!   it back on moves it back the same way. Wet changes move the same way,
//!   so nothing steps. Effects keep running through bypass unless they
//!   explicitly permit a restart. Reverb tails and instrument voices run on.
//! - **Bypassing during playback keeps the delay.** The dry signal stays
//!   aligned with its neighbours. At a stopped boundary the engine can
//!   withdraw the delay of a bypassed slot with no scheduled enable.
//! - **A latency that changes**: the slot is the processor the graph
//!   compensates, so it hears [`Processor::compensate`] and passes it to
//!   the effect; its dry line, made as long as the most latency the effect
//!   can have ([`EffectSlot::with_most_latency`]), is read at the latency
//!   granted.
//! - Exactly the effect at full share, exactly the dry sound at none: the
//!   mix is only worked out while the share is between.
//!
//! - **Automation**: the slot plays its effect's envelopes (an effect
//!   parameter's, by its number), sample-accurately. It has a `timeline`
//!   input (the effect's own if it reads the tempo, else one beside its
//!   inputs); on each frame where an envelope's value changes it tells the
//!   effect, [`Processor::automate`], before the effect runs the block: a
//!   hosted plug-in lands it on that frame, a built-in from where it can.
//!   Envelopes are made on the control side ([`EffectSlotController::play`])
//!   and handed over; the ones they replace go back to be freed there.
//!
//! - **Sleep** (old Studio's `plugin_sleep.rs`; [`processor::sleep`]): an
//!   effect that says it has nothing to do ([`Processor::status`]) once its
//!   input is silent and its output quiet is left asleep: not called, its
//!   output silence, until a non-zero input sample, an event (a note), its
//!   automation or a value set on it ([`EffectSlotController::touch`])
//!   wakes it. The dry sound and the mix go on as ever. One that never
//!   says so (every built-in today) runs every block. `FTS_PLUGIN_SLEEP=0`
//!   turns it off, for an A/B.
//!
//! - **Modulation** ([`Lanes::swung`]): what a route adds is summed onto
//!   what the parameter's envelope (or its control) plays, on each frame,
//!   before the effect is told. Its followers hear the effect's own input or
//!   its sidechain. [`EffectSlotController::rings`] says where each swung
//!   parameter is.
//!
//! - **A MIDI effect** (notes out, no sound either way) has nothing to mix:
//!   bypassing is told to the effect itself, on [`BYPASS_LANE`], which ends
//!   what it has sounding and passes notes through. It runs every block.
//!
//! - **Levels** ([`EffectSlotController::levels`]): the peaks into and out of
//!   the effect, measured while a window reads them, wherever the effect
//!   plays, with nothing added to the graph.
//!
//! An instrument takes no sound in, so its dry sound is silence: bypassed,
//! it fades out. [`Unavailable`] is the node for an effect the engine
//! couldn't make (not found, its host gone): it passes its sound through,
//! named "unavailable" in the meters, so a missing plug-in is heard as a
//! dry track and seen, never a silent drop.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

use architect::rt::{self, Collector, GiveBack};
use curve::Point;
use transport::{Follow, Run, Timeline};

use audio::Audio;
use dsp_core::levels::{Levels, Reader, Side};
use midi::Midi;
use modulation::{Rings, Swing};
use parameter_modulation::{Listen, Place};
use parts::{Due, Parts};
use processor::sleep::{Heard, SILENCE, SleepState};
use processor::{Automation, Direction, Inputs, Outputs, PART_STEP, Port, Processor};
use time::{Block, SampleRate};

/// How long bypassing (and a wet change) takes, in seconds.
pub const FADE_SECONDS: f64 = 0.01;

/// The lane that bypasses the slot itself, not one of its effect's
/// parameters (REAPER's `<n>:bypass` envelope): 1 (at least 0.5) bypassed,
/// 0 playing at its wet. While its envelope plays, it decides, whatever the
/// slot's own on says; the fade is the slot's, as a bypass is. A MIDI effect
/// is told on this lane, at a block's start, that it is bypassed or on.
pub const BYPASS_LANE: u32 = u32::MAX;

/// The output an [`EffectSlot`] over a wide chain says its share on (its
/// first channel).
pub const SHARE: Port = Port::output::<Audio>("share");

/// How long the dry line's move to another latency is crossfaded, frames
/// (the graph's lines', the old engine's: Ardour's `FADE_LEN`).
pub const FADE_FRAMES: usize = 128;

/// What the slot is told: how much of the effect is heard, 0 to 1 (its
/// wet, or 0 while bypassed).
#[derive(Clone)]
pub struct EffectSlotController {
    playback: Arc<AtomicBool>,
    share: Arc<AtomicU32>,
    needs_delay: Arc<AtomicBool>,
    /// Its wet, on or off: what a bypass envelope plays it at.
    wet: Arc<AtomicU32>,
    bypassed: Arc<AtomicBool>,
    /// Counts each time its values were set: what wakes it from sleep.
    touched: Arc<AtomicU64>,
    /// Blocks its effect slept through, all told.
    slept: Arc<AtomicU64>,
    levels: Arc<Reader>,
    /// What a MIDI effect has sounding.
    held: Option<Arc<held_notes::Shared>>,
    /// Where its swung parameters are.
    rings: Arc<Rings>,
    /// Envelopes on their way to the slot, and those coming back.
    lanes: Arc<Mutex<LanesOut>>,
    /// What the slot plays a block in parts with, until the first envelope
    /// goes: most slots never have one.
    parts: Arc<Mutex<Option<PartsOut>>>,
}

/// Where a slot's parts go to it, and what they're made for.
struct PartsOut {
    sender: rtrb::Producer<Box<Parts>>,
    ports: Vec<Port>,
    channels: u16,
}

/// Where envelopes go to the slot, where the ones it's done with come back,
/// and the ones there's no room for yet.
struct LanesOut {
    sender: rtrb::Producer<Box<Lanes>>,
    collector: Collector<Box<Lanes>>,
    waiting: Option<Box<Lanes>>,
}

impl LanesOut {
    /// Send what waits, if there's room.
    fn send(&mut self) {
        if self.waiting.is_some()
            && self.collector.reserve().is_ok()
            && let Some(lanes) = self.waiting.take()
        {
            // `reserve` keeps the sets in flight within the queue's capacity.
            let _ = self.sender.push(lanes);
        }
    }
}

/// An effect's envelopes as its slot plays them: each parameter's place
/// and points, where it was last read, and what was last told.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lanes {
    lanes: Vec<Lane>,
    /// Envelopes on its routes' depths, before it has its routes.
    depths: Vec<(u32, Vec<Point>)>,
    /// What swings its lanes ([`Lanes::swung`]).
    swings: Vec<Swing>,
    /// Tell the effect only on frames that are a multiple of this (1: every
    /// frame the value changes). See [`Lanes::stepped`].
    step: u32,
}

#[derive(Debug, Clone, PartialEq)]
struct Lane {
    index: u32,
    points: Vec<Point>,
    cursor: curve::Cursor,
    /// The value last told.
    told: Option<f64>,
    /// The timeline frame it expects next, playing: any other (playing
    /// starting, a locate, a loop's wrap) is a jump, where its value is told
    /// on the frame, whatever the step.
    next: Option<i64>,
    /// Its first point not yet reached ([`Lane::corner_at`]).
    corner: usize,
    /// What swings it, by its place in [`Lanes::swings`].
    swings: Vec<usize>,
}

impl Lane {
    /// Whether one of its points falls on timeline frame `position` (the
    /// first frame at or after the point), at `rate` frames a second,
    /// played from `jumped` somewhere else or not. Points are passed in
    /// order as it plays; a jump looks again.
    fn corner_at(&mut self, position: i64, rate: f64, jumped: bool) -> bool {
        let frame_of = |point: &Point| (point.at * rate).ceil() as i64;
        let points = &self.points;
        if jumped
            || self
                .corner
                .checked_sub(1)
                .and_then(|before| points.get(before))
                .is_some_and(|point| frame_of(point) >= position)
        {
            self.corner = points.partition_point(|point| frame_of(point) < position);
        }
        while points.get(self.corner).is_some_and(|point| frame_of(point) < position) {
            self.corner += 1;
        }
        points.get(self.corner).is_some_and(|point| frame_of(point) == position)
    }
}

/// The step a hosted plug-in's envelopes are told in ([`Lanes::stepped`]).
pub const HOSTED_STEP: u32 = processor::HOSTED_STEP;

impl Lanes {
    /// Envelopes on parameters by number (normalized values, the effect's
    /// slot numbering), each in time order.
    #[must_use]
    pub fn new(lanes: impl IntoIterator<Item = (u32, Vec<Point>)>) -> Lanes {
        let playing = lanes.into_iter().filter(|(_, points)| !points.is_empty());
        let (depths, lanes): (Vec<_>, Vec<_>) = playing.partition(|(index, _)| modulation::is_depth(*index));
        Lanes {
            lanes: lanes
                .into_iter()
                .map(|(index, points)| Lane {
                    index,
                    points,
                    cursor: curve::Cursor::new(),
                    told: None,
                    next: None,
                    corner: 0,
                    swings: Vec::new(),
                })
                .collect(),
            depths,
            swings: Vec::new(),
            step: 1,
        }
    }

    /// Told in steps of `frames`, as REAPER automates a plug-in: on the
    /// first frame heard, then only on frames that are a multiple of
    /// `frames` (the slot's own count) and on each point's frame (the
    /// first at or after it), each the envelope's value on that frame, and
    /// nothing where the value holds. What a hosted plug-in is sent.
    #[must_use]
    pub fn stepped(self, frames: u32) -> Lanes {
        Lanes {
            step: frames.max(1),
            ..self
        }
    }

    /// Swung by `routes`, each around what its lane plays: a parameter with
    /// no envelope needs a lane of one point, at what it is set to. One
    /// whose lane isn't here does nothing.
    #[must_use]
    pub fn swung(mut self, routes: Vec<Routed>) -> Lanes {
        let (swings, on) = modulation::swings(routes, std::mem::take(&mut self.depths));
        self.swings = swings;
        for (n, index) in on.into_iter().enumerate() {
            if let Some(lane) = self
                .lanes
                .iter_mut()
                .find(|lane| Some(lane.index) == index && index != Some(BYPASS_LANE))
            {
                lane.swings.push(n);
            }
        }
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }
}

/// How many envelope sets may be on their way at once.
const IN_FLIGHT: usize = 4;
/// How many runs of a block are told apart (as many as a fader's).
const RUNS: usize = 512;

impl EffectSlotController {
    /// Only a playback insert learns from the transport. Monitored
    /// inputs keep their running detector even when stopped.
    pub fn playback_learning(&self, enabled: bool) {
        self.playback.store(enabled, Ordering::Relaxed);
    }

    /// Follow the slot: on and `wet`, or bypassed. Never waits.
    pub fn follow(&self, enabled: bool, wet: f64) {
        self.follow_compensated(enabled, wet, 0);
    }

    /// A retired lookahead returns only when the new schedule arrives.
    /// Until then the previous ahead pass must keep playing dry.
    pub fn follow_compensated(&self, enabled: bool, wet: f64, latency: u32) {
        self.needs_delay.store(latency != 0, Ordering::Relaxed);
        let share = if enabled { wet.clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.share.store(share.to_bits(), Ordering::Release);
        self.wet.store((wet.clamp(0.0, 1.0) as f32).to_bits(), Ordering::Relaxed);
        self.bypassed.store(!enabled, Ordering::Relaxed);
    }

    /// Play `lanes` from the next block on (made here: they allocate), and
    /// free what came back. With too many on their way already (a slot at
    /// rest takes none), these wait for [`collect`](Self::collect), in place
    /// of any that waited.
    pub fn play(&self, lanes: Lanes) {
        if !lanes.is_empty()
            && let Some(mut out) = self.parts.lock().unwrap_or_else(PoisonError::into_inner).take()
            && let Some(parts) = Parts::new(&out.ports, out.channels)
        {
            // Its first and only one: there's room.
            let _ = out.sender.push(Box::new(parts));
        }
        let mut held = self.lanes.lock().unwrap_or_else(PoisonError::into_inner);
        held.waiting = Some(Box::new(lanes));
        held.send();
    }

    /// Free the envelopes that have come back, and send the ones that
    /// waited for room. Returns how many came back.
    pub fn collect(&self) -> usize {
        let mut held = self.lanes.lock().unwrap_or_else(PoisonError::into_inner);
        let back = held.collector.collect();
        held.send();
        back
    }

    /// What its effect has sounding, if it's a MIDI effect: for whoever ends
    /// that once the slot has left the graph.
    #[must_use]
    pub fn holds(&self) -> Option<Arc<held_notes::Shared>> {
        self.held.clone()
    }

    /// Its effect's values were set: wake it if it sleeps.
    pub fn touch(&self) {
        self.touched.fetch_add(1, Ordering::Relaxed);
    }

    /// How many blocks its effect slept through, all told.
    #[must_use]
    pub fn slept(&self) -> u64 {
        self.slept.load(Ordering::Relaxed)
    }

    /// The peaks into and out of its effect as heard (its wet and its bypass
    /// in them), dB: in then out, left and right. Reading is what keeps the
    /// slot measuring.
    #[must_use]
    pub fn levels(&self) -> [[f32; 2]; 2] {
        self.levels.read()
    }

    /// Where each parameter its routes swing is, as last played.
    #[must_use]
    pub fn rings(&self) -> Vec<Ring> {
        self.rings.read()
    }
}

/// The transport of a playback-only detector. Carry the last event
/// over blocks without a new stamp. A stop or locate starts a fresh
/// observation period, including a jump back to the same opening.
#[derive(Default)]
struct Learning {
    follow: Follow,
    next: Option<f64>,
    ran: bool,
    quiet: usize,
}

impl Learning {
    // A wrap continues the same performance. Predict the next clock
    // even when a compensated insert sees only the original block start.
    fn advance(end: f64, looping: Option<transport::LoopRange>) -> f64 {
        if let Some(range) = looping
            && range.length() > 0
            && end >= range.end.0 as f64
        {
            return range.start.0 as f64 + (end - range.end.0 as f64) % range.length() as f64;
        }
        end
    }

    fn passage(&mut self, timeline: &processor::Events<transport::TimelineEvent>, frames: u32) -> (bool, bool) {
        // An insert may be thousands of frames downstream. Start its
        // detector on the same clock as an export filling those lines.
        if let Some(clock) = timeline.before_delay() {
            let restart = clock.playing && self.ran && self.next.is_none_or(|at| (at - clock.exact()).abs() > 0.5);
            self.next = clock
                .playing
                .then(|| Self::advance(clock.exact() + f64::from(frames) * clock.rate, clock.looping));
            return (clock.playing, restart);
        }
        let mut playing = false;
        let mut restart = false;
        self.follow.block(timeline, frames, |run| {
            if run.playing {
                if run.offset == 0 && self.ran && self.next.is_none_or(|at| (at - run.exact(0)).abs() > 0.5) {
                    restart = true;
                }
                playing = true;
                self.next = Some(Self::advance(run.exact(run.frames), run.looping));
            } else {
                self.next = None;
            }
        });
        (playing, restart)
    }
}

/// An effect in its slot.
pub struct EffectSlot {
    playback: Arc<AtomicBool>,
    learning: Learning,
    prepare_after: usize,
    motion: bool,
    effect: Box<dyn Processor>,
    share: Arc<AtomicU32>,
    needs_delay: Arc<AtomicBool>,
    wet: Arc<AtomicU32>,
    /// What its bypass envelope says now ([`BYPASS_LANE`]): bypassed or not;
    /// none while no such envelope plays.
    bypass_lane: Option<bool>,
    /// The share heard on the last frame.
    now: f32,
    started: bool,
    /// After a bypass rest, keep the aligned dry path until the insert
    /// has filled its delay again. Never advance the fade on skipped audio.
    priming: usize,
    resting: bool,
    /// How far the share moves in a frame.
    step: f32,
    /// Which input is the sound in, and which output the sound out.
    sound_in: Option<usize>,
    sound_out: Option<usize>,
    /// Additional stereo returns of an instrument.
    returns_out: Vec<usize>,
    /// Whether its effect is one of notes alone, and what that was last told
    /// of being bypassed.
    notes: Option<Notes>,
    /// Where it says its share, over a wide chain ([`over_a_wide_chain`](Self::over_a_wide_chain)).
    share_out: Option<usize>,
    /// The dry sound, one ring per channel, as long as the most latency
    /// the effect can have…
    lines: Vec<Vec<f32>>,
    /// Frames written since the last restart. An older tap reads silence
    /// without clearing every reserved lookahead buffer at Play.
    valid: usize,
    at: usize,
    /// …read this far back: the latency compensated now…
    delay: usize,
    /// …crossfaded from this far back over the frames left, after a move.
    was: usize,
    fading: usize,
    /// Its effect's ports, and a `timeline` input when the effect has none:
    /// where the timeline comes in.
    ports: Vec<Port>,
    timeline: usize,
    /// Where its sidechain comes in, its effect's or one put in for its
    /// followers ([`EffectSlot::with_a_key`]).
    key_in: Option<usize>,
    rings: Arc<Rings>,
    /// The envelopes it plays, those on their way, and those going back.
    playing: Box<Lanes>,
    arriving: rtrb::Consumer<Box<Lanes>>,
    returns: GiveBack<Box<Lanes>>,
    /// What a block is played in parts with, once an envelope has come.
    parts: Option<Box<Parts>>,
    parts_arriving: rtrb::Consumer<Box<Parts>>,
    follow: Follow,
    runs: Vec<Run>,
    rate: f64,
    /// Its effect's sleep, and whether it may sleep at all.
    sleep: SleepState,
    sleeps: bool,
    touched: Arc<AtomicU64>,
    slept: Arc<AtomicU64>,
    levels: Arc<Levels>,
}

/// Beside a MIDI effect: what it was last told of being bypassed, and what
/// it has sounding.
struct Notes {
    told: Option<bool>,
    out: usize,
    held: held_notes::Held,
    shared: Arc<held_notes::Shared>,
}

impl Notes {
    /// For an effect of `ports`: MIDI out, and sound neither way.
    fn of(ports: &[Port]) -> Option<Notes> {
        if ports.iter().any(|port| port.kind.is::<Audio>()) {
            return None;
        }
        let mut outputs = ports.iter().filter(|port| port.direction == Direction::Output);
        Some(Notes {
            told: None,
            out: outputs.position(|port| port.kind.is::<Midi>())?,
            held: held_notes::Held::default(),
            shared: Arc::default(),
        })
    }
}

/// Test a vector at a time through long stretches of silence. Keep the
/// same floating-point comparisons for signed zero, subnormals and NaNs.
#[inline]
fn all_samples(samples: &[f32], test: impl Fn(f32) -> bool) -> bool {
    let (chunks, tail) = samples.as_chunks::<16>();
    chunks.iter().all(|chunk| chunk.iter().fold(true, |ok, &x| ok & test(x))) && tail.iter().all(|&x| test(x))
}

/// Whether effects may sleep in this process (`FTS_PLUGIN_SLEEP=0`: no):
/// read where a slot is made, on the control side.
fn sleep_allowed() -> bool {
    !std::env::var("FTS_PLUGIN_SLEEP").is_ok_and(|value| value.trim() == "0")
}

/// Where the port called `name`, of sound, sits among the ports facing
/// `direction`.
fn sound_port(ports: &[Port], direction: Direction, name: &str) -> Option<usize> {
    let mut facing = ports.iter().filter(|port| port.direction == direction);
    facing.position(|port| port.name == name && port.kind.is::<Audio>())
}

impl EffectSlot {
    /// Spread stopped playback inserts over the first 2,048 quiet frames.
    /// The slot number selects a time, never a different reset or sample.
    pub fn prepare_after_stop(&mut self, id: &str) {
        let phase = id.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
        self.prepare_after = phase.wrapping_mul(997) % 2048;
    }

    /// `effect` in a slot at `rate`, for up to `channels` channels, its
    /// share starting at `enabled` and `wet` (no fade at the start).
    pub fn new(effect: Box<dyn Processor>, rate: SampleRate, channels: u16, enabled: bool, wet: f64) -> (EffectSlotController, EffectSlot) {
        let most = effect.latency();
        EffectSlot::with_most_latency(effect, rate, channels, enabled, wet, most)
    }

    /// As [`new`](Self::new), for an effect whose latency can change while it
    /// plays, up to `most` frames: the dry line is made that long, so a
    /// change never allocates.
    pub fn with_most_latency(
        effect: Box<dyn Processor>,
        rate: SampleRate,
        channels: u16,
        enabled: bool,
        wet: f64,
        most: u32,
    ) -> (EffectSlotController, EffectSlot) {
        let (sender, arriving) = rtrb::RingBuffer::new(IN_FLIGHT);
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let (parts_sender, parts_arriving) = rtrb::RingBuffer::new(1);
        let levels = Arc::new(Levels::default());
        let notes = Notes::of(effect.ports());
        let controller = EffectSlotController {
            playback: Arc::new(AtomicBool::new(false)),
            share: Arc::new(AtomicU32::new(0)),
            needs_delay: Arc::new(AtomicBool::new(false)),
            wet: Arc::new(AtomicU32::new(0)),
            bypassed: Arc::new(AtomicBool::new(!enabled)),
            touched: Arc::new(AtomicU64::new(0)),
            slept: Arc::new(AtomicU64::new(0)),
            levels: Arc::new(Reader::new(levels.clone())),
            held: notes.as_ref().map(|notes| notes.shared.clone()),
            rings: Arc::new(Rings::default()),
            lanes: Arc::new(Mutex::new(LanesOut {
                sender,
                collector,
                waiting: None,
            })),
            parts: Arc::new(Mutex::new(Some(PartsOut {
                sender: parts_sender,
                ports: effect.ports().to_vec(),
                channels,
            }))),
        };
        controller.follow(enabled, wet);
        let latency = (most as usize).max(effect.latency() as usize);
        // Bypassed, it starts adding none.
        let delay = effect.latency() as usize;
        let ports = effect.ports();
        let mut all: Vec<Port> = ports.to_vec();
        let inputs = ports.iter().filter(|port| port.direction == Direction::Input).count();
        let timeline = match ports
            .iter()
            .filter(|port| port.direction == Direction::Input)
            .position(|port| port.name == "timeline")
        {
            Some(own) => own,
            None => {
                all.push(Port::input::<Timeline>("timeline"));
                inputs
            }
        };
        let slot = EffectSlot {
            playback: controller.playback.clone(),
            learning: Learning::default(),
            prepare_after: 0,
            motion: matches!(effect.name(), "pitch" | "reverb"),
            sound_in: sound_port(ports, Direction::Input, "in"),
            key_in: sound_port(ports, Direction::Input, "key"),
            rings: controller.rings.clone(),
            sound_out: sound_port(ports, Direction::Output, "out"),
            returns_out: ports
                .iter()
                .filter(|port| port.direction == Direction::Output)
                .enumerate()
                .filter_map(|(i, port)| (port.kind.is::<Audio>() && wide::main_pair(port.name).is_some()).then_some(i))
                .collect(),
            notes,
            share_out: None,
            now: f32::from_bits(controller.share.load(Ordering::Relaxed)),
            started: false,
            priming: 0,
            resting: false,
            step: (1.0 / (FADE_SECONDS * f64::from(rate.hz()))).min(1.0) as f32,
            lines: (0..channels).map(|_| vec![0.0; latency]).collect(),
            at: 0,
            valid: 0,
            delay,
            was: delay,
            fading: 0,
            share: controller.share.clone(),
            needs_delay: controller.needs_delay.clone(),
            wet: controller.wet.clone(),
            bypass_lane: None,
            sleep: SleepState::default(),
            sleeps: sleep_allowed(),
            touched: controller.touched.clone(),
            slept: controller.slept.clone(),
            levels,
            ports: all,
            timeline,
            playing: Box::new(Lanes::default()),
            arriving,
            returns,
            follow: Follow::default(),
            parts: None,
            parts_arriving,
            runs: Vec::with_capacity(RUNS),
            rate: f64::from(rate.hz()),
            effect,
        };
        (controller, slot)
    }

    /// For a [`WideSlot`]: its outputs are its effect's alone, and
    /// [`SHARE`] says, frame by frame, how much of it is heard. The dry
    /// sound is what each of the chain's channels carried, which is the
    /// wide slot's to know: its pins may write another pair than it reads.
    #[must_use]
    pub fn over_a_wide_chain(mut self) -> EffectSlot {
        self.share_out = Some(self.ports.iter().filter(|port| port.direction == Direction::Output).count());
        self.ports.push(SHARE);
        self
    }

    /// With a sidechain (`key`) for its followers to listen to, where its
    /// effect has none of its own: the effect never hears it. Before
    /// [`over_a_wide_chain`](Self::over_a_wide_chain).
    #[must_use]
    pub fn with_a_key(mut self) -> EffectSlot {
        if self.key_in.is_none() {
            self.key_in = Some(self.ports.iter().filter(|port| port.direction == Direction::Input).count());
            self.ports.push(KEY);
        }
        self
    }

    /// The share heard on the next frame, on its way to `target`.
    fn moved(&mut self, target: f32) -> f32 {
        if self.priming != 0 {
            self.priming -= 1;
            return 0.0;
        }
        if self.now < target {
            self.now = (self.now + self.step).min(target);
        } else if self.now > target {
            self.now = (self.now - self.step).max(target);
        }
        self.now
    }
}

fn aligned_dry(line: &[f32], at: usize, delay: usize, source: &[f32], output: &mut [f32]) {
    let past = delay.min(source.len());
    if past > 0 {
        let start = (at + line.len() - delay) % line.len();
        let first = past.min(line.len() - start);
        output[..first].copy_from_slice(&line[start..start + first]);
        output[first..past].copy_from_slice(&line[..past - first]);
    }
    output[past..].copy_from_slice(&source[..source.len() - past]);
}

fn remember_dry(line: &mut [f32], at: usize, source: &[f32]) {
    if line.is_empty() {
        return;
    }
    let skip = source.len().saturating_sub(line.len());
    let start = (at + skip) % line.len();
    let last = &source[skip..];
    let first = last.len().min(line.len() - start);
    line[start..start + first].copy_from_slice(&last[..first]);
    line[..last.len() - first].copy_from_slice(&last[first..]);
}

impl Processor for EffectSlot {
    fn batch(&self) -> Option<processor::Batch> {
        // A dry slot would make every other member fall back. If it
        // wakes later, it runs normally until the next schedule rebuild.
        if self.now != 1.0 || f32::from_bits(self.share.load(Ordering::Relaxed)) != 1.0 || self.share_out.is_some() {
            return None;
        }
        self.effect.batch()
    }

    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        if self.now != 1.0
            || f32::from_bits(self.share.load(Ordering::Relaxed)) != 1.0
            || self.share_out.is_some()
            || self.sound_in.is_none()
            || self.sound_out.is_none()
            || self.bypass_lane.is_some()
            || self.priming != 0
            || self.resting
            || self.fading != 0
            || !self.playing.is_empty()
            || !self.arriving.is_empty()
            || self.sleep.asleep()
            || self.effect.status() != processor::sleep::Status::Continue
            // Its output is only here to measure in `process`.
            || self.levels.watched()
        {
            return None;
        }
        self.effect.batch_state()
    }

    fn batch_finished(&mut self, block: &Block, inputs: &Inputs<'_>) {
        self.started |= block.frames != 0;
        self.effect.batch_finished(block, inputs);
        let length = self.lines.first().map_or(0, Vec::len);
        if length == 0 {
            return;
        }
        let Some(dry) = self.sound_in.and_then(|n| inputs.get::<Audio>(n)) else {
            return;
        };
        let frames = block.frames as usize;
        if dry.channels() == 0 || dry.frames() < frames {
            return;
        }
        for (ch, line) in self.lines.iter_mut().enumerate() {
            remember_dry(line, self.at, &dry.channel(ch.min(dry.channels() - 1))[..frames]);
        }
        self.valid = self.valid.saturating_add(frames).min(length);
        self.at = (self.at + frames) % length;
    }

    fn name(&self) -> &'static str {
        self.effect.name()
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    /// Its effect's: a slot is where its effect runs.
    fn never_ahead(&self) -> bool {
        self.effect.never_ahead()
    }

    // The stopped graph must wait through gaps in a declared tail.
    fn status(&self) -> processor::sleep::Status {
        if self.resting || self.sleep.asleep() {
            processor::sleep::Status::Sleep
        } else {
            self.effect.status()
        }
    }

    /// The latency compensated for it: its effect's, bypassed or not.
    fn latency(&self) -> u32 {
        self.delay as u32
    }

    /// The graph compensates `frames` from this block: the dry sound moves
    /// to it (crossfaded), and the effect with it.
    fn compensate(&mut self, frames: u32) {
        self.effect.compensate(frames);
        let delay = (frames as usize).min(self.lines.first().map_or(0, Vec::len));
        // No old dry path to fade from when a bypassed slot starts
        // with its delay retired. Keep the first sample intact.
        if delay == 0 && self.share.load(Ordering::Relaxed) == 0 && self.now == 0.0 {
            self.delay = 0;
            self.fading = 0;
        } else if delay != self.delay {
            // A retired lookahead may have kept processing with zero
            // delay. Its first wet sample is still a whole lookahead away.
            if self.delay == 0 && self.now == 0.0 {
                self.priming = delay;
            }
            self.was = self.delay;
            self.delay = delay;
            self.fading = FADE_FRAMES;
        }
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.play(block, inputs, outputs);
        if self.levels.watched() {
            self.measure(block.frames as usize, inputs, outputs);
        }
    }
}

impl EffectSlot {
    /// Its levels this block, for whoever reads them. Real-time safe.
    fn measure(&self, frames: usize, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let hear = |side: Side, sound: &audio::AudioBuffer| {
            let frames = frames.min(sound.frames());
            for channel in 0..2.min(sound.channels() * 2) {
                self.levels
                    .hear(side, channel, &sound.channel(channel.min(sound.channels() - 1))[..frames]);
            }
        };
        let sound_in = self.sound_in.and_then(|n| inputs.get::<Audio>(n));
        if let Some(sound) = sound_in {
            hear(Side::In, sound);
        }
        // Over a wide chain it's the wide slot that passes the dry sound.
        if self.share_out.is_some() && self.now == 0.0 {
            if let Some(sound) = sound_in {
                hear(Side::Out, sound);
            }
        } else if let Some(sound) = self.sound_out.and_then(|n| outputs.get_mut::<Audio>(n)) {
            hear(Side::Out, sound);
        }
        self.levels.passed(frames);
    }

    /// The effect run and mixed with its dry sound.
    fn play(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        // Decide once per block. An enable racing a skipped block is
        // heard next block, never as a fade towards an empty buffer.
        let share = f32::from_bits(self.share.load(Ordering::Acquire));
        let share = if self.delay == 0 && self.needs_delay.load(Ordering::Relaxed) {
            0.0
        } else {
            share
        };
        if self.notes.is_some() {
            self.play_notes(share, block, inputs, outputs);
            return;
        }
        let idle = self.hold_detector(block, inputs);
        let skip = self.sleeps
            && share == 0.0
            && self.now == 0.0
            && self.sound_in.is_some()
            && self.sound_out.is_some()
            && self.playing.is_empty()
            && self.arriving.is_empty()
            && !self
                .ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .enumerate()
                .any(|(n, port)| port.kind.is::<Midi>() && inputs.get::<Midi>(n).is_some_and(|events| !events.is_empty()))
            && self.effect.skip_bypassed(!self.resting);
        if idle {
            self.automate(block, inputs);
            self.tell();
        } else if skip {
            self.resting = true;
            self.slept.fetch_add(1, Ordering::Relaxed);
        } else {
            if self.resting {
                self.priming = self.delay;
                self.resting = false;
            }
            self.run_effect(block, inputs, outputs);
            if self.playback.load(Ordering::Relaxed) {
                self.learning.ran = true;
                if self.learning.quiet > 0
                    && let Some(audio) = self.sound_out.and_then(|n| outputs.get_mut::<Audio>(n))
                    && (0..audio.channels()).any(|ch| audio.channel(ch).iter().take(block.frames as usize).any(|x| *x != 0.))
                {
                    self.learning.quiet = 0;
                }
            }
        }
        let target = match self.bypass_lane {
            Some(true) => 0.0,
            Some(false) => f32::from_bits(self.wet.load(Ordering::Relaxed)),
            None => share,
        };
        // The first automation value and any controls sent before
        // processing define the opening mix. Only later edits fade.
        if !self.started && block.frames != 0 {
            self.now = target;
            self.started = true;
        }
        if let Some(out) = self.share_out {
            if let Some(share) = outputs.get_mut::<Audio>(out) {
                let frames = (block.frames as usize).min(share.frames());
                let samples = &mut share.channel_mut(0)[..frames];
                if self.priming == 0 && self.now == target {
                    samples.fill(self.now);
                } else {
                    for sample in samples {
                        *sample = self.moved(target);
                    }
                }
            }
            return;
        }
        // Instruments have no dry signal. Every additional return follows
        // exactly the same bypass ramp as out, advancing it only once.
        if self.sound_in.is_none() && (self.now != 1.0 || target != 1.0) {
            let start = self.now;
            for i in 0..self.returns_out.len() {
                if let Some(out) = outputs.get_mut::<Audio>(self.returns_out[i]) {
                    for channel in out.channels_mut() {
                        self.now = start;
                        for sample in channel.iter_mut().take(block.frames as usize) {
                            *sample *= self.moved(target);
                        }
                    }
                }
            }
            self.now = start;
        }
        let dry = self.sound_in.and_then(|n| inputs.get::<Audio>(n));
        let Some(out) = self.sound_out.and_then(|n| outputs.get_mut::<Audio>(n)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        let length = self.lines.first().map_or(0, Vec::len);
        if self.now == target
            && self.fading == 0
            && self.priming == 0
            && (target == 0.0 || target == 1.0)
            && let Some(input) = dry
            && input.channels() > 0
            && input.frames() >= frames
        {
            // Fully wet still records the last dry samples for a later
            // bypass. Fully dry needs only the first delay frames from
            // the ring. Everything later already lies in this input.
            for (ch, line) in self.lines.iter_mut().enumerate().take(out.channels()) {
                let source = &input.channel(ch.min(input.channels() - 1))[..frames];
                if target == 0.0 {
                    let output = &mut out.channel_mut(ch)[..frames];
                    aligned_dry(line, self.at, self.delay, source, output);
                    output[..self.delay.saturating_sub(self.valid).min(frames)].fill(0.);
                }
                remember_dry(line, self.at, source);
            }
            if length > 0 {
                self.valid = self.valid.saturating_add(frames).min(length);
                self.at = (self.at + frames) % length;
            }
            return;
        }
        let settled = self.now == target && target == 1.0;
        for k in 0..frames {
            // A Guard edit may have rewound into a new edition. The
            // history from before the grant belongs to the old edition.
            // Stay on the direct tap until the new read is continuous.
            let filling = self.priming != 0 && self.was == 0 && self.fading != 0;
            let share = self.moved(target);
            for (channel, line) in self.lines.iter_mut().enumerate().take(out.channels()) {
                let input = dry.map_or(0.0, |dry| {
                    dry.channel(channel.min(dry.channels().saturating_sub(1)))
                        .get(k)
                        .copied()
                        .unwrap_or(0.0)
                });
                // The dry sound as it was the effect's latency ago.
                let delayed = if length == 0 {
                    input
                } else {
                    let read = |delay: usize| {
                        if delay == 0 {
                            input
                        } else if delay > self.valid {
                            0.
                        } else {
                            line[(self.at + length - delay) % length]
                        }
                    };
                    let (now, then) = (read(self.delay), read(self.was));
                    line[self.at] = input;
                    if filling {
                        input
                    } else if self.fading > 0 {
                        // From the old read position to the new, a straight line.
                        let g = (FADE_FRAMES - self.fading + 1) as f32 / (FADE_FRAMES + 1) as f32;
                        then + (now - then) * g
                    } else {
                        now
                    }
                };
                if settled || share == 1.0 {
                    continue;
                }
                let Some(sample) = out.channel_mut(channel).get_mut(k) else {
                    continue;
                };
                *sample = if share == 0.0 {
                    delayed
                } else {
                    *sample * share + delayed * (1.0 - share)
                };
            }
            if length > 0 {
                self.valid = self.valid.saturating_add(1).min(length);
                self.at = (self.at + 1) % length;
            }
            if !filling {
                self.fading = self.fading.saturating_sub(1);
            }
        }
    }
}

impl EffectSlot {
    /// A MIDI effect's block: told first whether it's bypassed, by its
    /// envelope if that plays, else by its slot.
    fn play_notes(&mut self, share: f32, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.automate(block, inputs);
        let bypassed = self.bypass_lane.unwrap_or(share == 0.0);
        if let Some(notes) = &mut self.notes
            && notes.told.replace(bypassed) != Some(bypassed)
        {
            self.effect.automate(block.start, BYPASS_LANE, f64::from(u8::from(bypassed)));
        }
        self.process_effect(block, inputs, outputs);
        if let Some(notes) = &mut self.notes
            && let Some(out) = outputs.get_mut::<Midi>(notes.out)
            && !out.is_empty()
        {
            // Notes only: a pedal that passed through is still its source's.
            let ends_notes = |event: &&midi::MidiEvent| match event.bytes[0] & 0xf0 {
                0x80 | 0x90 => true,
                0xb0 => matches!(event.bytes[1], 120 | 123),
                _ => false,
            };
            out.iter().filter(ends_notes).for_each(|event| notes.held.heard(event));
            notes.shared.store(&notes.held);
        }
    }

    fn restart(&mut self, rolling: bool) {
        self.effect.restart_dynamics(rolling);
        self.valid = 0;
        self.sleep = SleepState::default();
    }

    /// Drain a previous passage before parking. Never swallow a sidechain,
    /// a live signal, a note or a delayed output during the stopped interval.
    fn hold_detector(&mut self, block: &Block, inputs: &Inputs<'_>) -> bool {
        if !self.playback.load(Ordering::Relaxed) || block.frames == 0 {
            return false;
        }
        let Some(events) = inputs.get::<Timeline>(self.timeline) else {
            return false;
        };
        let rolling = self.learning.next.is_some();
        let (playing, restart) = self.learning.passage(events, block.frames);
        // Bypassed inserts can carry delayed dry audio even if their
        // detector never ran. A fresh performance must not replay it.
        if playing && !rolling {
            self.valid = 0;
        }
        // A rolling locate keeps the overlap and tail, including
        // the delayed dry path. A new Play starts a new performance.
        if restart && !(rolling && self.motion) {
            self.restart(rolling);
        }
        // A silent block can be a gap in a predelay or an FFT
        // window. After Stop let the normal graph tail policy decide
        // when to sleep. Before the first Play there is no such tail.
        if playing
            || (self.motion && self.learning.ran)
            || self
                .ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .enumerate()
                .any(|(n, _)| {
                    inputs
                        .get::<Audio>(n)
                        .is_some_and(|a| (0..a.channels()).any(|ch| a.channel(ch).iter().take(block.frames as usize).any(|x| *x != 0.)))
                        || inputs.get::<Midi>(n).is_some_and(|m| !m.is_empty())
                })
        {
            self.learning.quiet = 0;
            return false;
        }
        let drained = !self.learning.ran || self.learning.quiet > self.delay;
        // Only prepare a slot the stopped graph would already park.
        // A new input makes it run again and re-arms the Play fallback.
        if drained && self.learning.ran && self.learning.quiet >= self.prepare_after {
            self.restart(false);
            self.learning.ran = false;
        }
        self.learning.quiet = self.learning.quiet.saturating_add(block.frames as usize);
        drained
    }

    /// Run the effect on `block`, or leave it asleep (its outputs as they
    /// came: empty), and say after whether it sleeps from here.
    fn run_effect(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if !self.sleeps {
            self.automate(block, inputs);
            self.process_effect(block, inputs, outputs);
            return;
        }
        let frames = block.frames as usize;
        let (mut input_silent, mut events) = (true, false);
        let ins = self.ports.iter().filter(|port| port.direction == Direction::Input).count();
        for n in 0..ins {
            if !input_silent || events {
                break;
            }
            if let Some(sound) = inputs.get::<Audio>(n) {
                for channel in 0..sound.channels() {
                    let samples = sound.channel(channel);
                    if !all_samples(&samples[..frames.min(samples.len())], |x| x == 0.) {
                        input_silent = false;
                        break;
                    }
                }
            } else if let Some(midi) = inputs.get::<Midi>(n) {
                events |= !midi.is_empty();
            }
        }
        // Envelopes still arriving or playing keep it awake (they move it).
        self.take_arrivals();
        let key = self.touched.load(Ordering::Relaxed);
        let automated = !self.playing.is_empty();
        if !automated && self.sleep.skip(input_silent, events, key) {
            self.slept.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.automate(block, inputs);
        self.process_effect(block, inputs, outputs);
        // SleepState clears both counters on any event or non-silent
        // input. In those blocks it never needs to read the output.
        let mut output_quiet = !automated && input_silent && !events;
        for (n, port) in self.ports.iter().filter(|port| port.direction == Direction::Output).enumerate() {
            if !output_quiet {
                break;
            }
            if port.kind.is::<Audio>() {
                if let Some(sound) = outputs.get_mut::<Audio>(n) {
                    for channel in 0..sound.channels() {
                        let samples = sound.channel(channel);
                        if !all_samples(&samples[..frames.min(samples.len())], |x| x.abs() <= SILENCE) {
                            output_quiet = false;
                            break;
                        }
                    }
                }
            } else if port.kind.is::<Midi>()
                && let Some(midi) = outputs.get_mut::<Midi>(n)
            {
                output_quiet &= midi.is_empty();
            }
        }
        let heard = Heard {
            input_silent,
            events,
            output_quiet,
            frames: block.frames,
        };
        self.sleep.ran(self.effect.status(), heard, self.effect.latency(), key);
    }

    /// Tell the effect what's due.
    fn tell(&mut self) {
        if let Some(parts) = &mut self.parts {
            parts.tell(&mut *self.effect);
        }
    }

    /// The effect run on `block`, each value that's due heard on its frame.
    fn process_effect(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        match &mut self.parts {
            Some(parts) => parts.process(&mut *self.effect, block, inputs, outputs),
            None => self.effect.process(block, inputs, outputs),
        }
    }

    /// Play the envelopes and routes that have come, if any have.
    fn take_arrivals(&mut self) {
        while let Ok(mut lanes) = self.arriving.pop() {
            for swing in &mut lanes.swings {
                swing.take_over(&self.playing.swings, self.rate);
            }
            let replaced = core::mem::replace(&mut self.playing, lanes);
            self.returns.give(replaced);
            // Its new envelopes say again what they hold, if they do.
            self.bypass_lane = None;
            self.rings.clear_from(0);
            self.effect.release_automation();
        }
    }

    /// What the effect is to be told in `block`: each envelope's value on
    /// each frame it changes (at the transport's place on that frame;
    /// stopped, at the playhead), swung by its routes, as often as the
    /// effect takes it ([`Automation`]), in time order.
    fn automate(&mut self, block: &Block, inputs: &Inputs<'_>) {
        self.take_arrivals();
        if self.playing.is_empty() {
            return;
        }
        if let Ok(parts) = self.parts_arriving.pop() {
            self.parts = Some(parts);
        }
        self.runs.clear();
        let Some(timeline) = inputs.get::<Timeline>(self.timeline) else {
            return;
        };
        let runs = &mut self.runs;
        self.follow.block(timeline, block.frames, |run| {
            if runs.len() < runs.capacity() {
                runs.push(run);
            }
        });
        if self.runs.is_empty() {
            return;
        }
        let (rate, effect, runs) = (self.rate, &mut self.effect, &self.runs);
        // One that takes every value on its frame is told at once.
        let at_a_start = |lane: &Lane| effect.automation(lane.index) == Automation::BlockStart;
        let mut parts = self.parts.as_deref_mut().filter(|_| self.playing.lanes.iter().any(at_a_start));
        let mut bypass_lane = self.bypass_lane;
        let sound = |port: Option<usize>| port.and_then(|port| inputs.get::<Audio>(port));
        let (own, key) = (sound(self.sound_in), sound(self.key_in));
        let Lanes { lanes, swings, step, .. } = &mut *self.playing;
        let mut rings = 0;
        for lane in lanes {
            let takes = effect.automation(lane.index);
            let step = u64::from((*step).max(match takes {
                Automation::EveryFrame => 1,
                Automation::Steps(frames) => frames,
                Automation::BlockStart => PART_STEP,
            }));
            let mut ring = None::<Ring>;
            let mut run = 0;
            for k in 0..block.frames as usize {
                while run + 1 < runs.len() && runs[run + 1].offset as usize <= k {
                    run += 1;
                }
                let at = runs[run];
                let into = (k as i64 - i64::from(at.offset)).max(0);
                let position = if at.playing { at.position.0 + into } else { at.position.0 };
                let seconds = position as f64 / rate;
                let Some(mut value) = lane.cursor.value(&lane.points, seconds) else {
                    continue;
                };
                let frame = block.start + k as u64;
                if !lane.swings.is_empty() {
                    let place = if at.playing {
                        Place {
                            seconds,
                            quarters: at.quarters_at(position as f64, rate),
                        }
                    } else {
                        let seconds = frame as f64 / rate;
                        Place {
                            seconds,
                            quarters: seconds * at.bpm / 60.0,
                        }
                    };
                    let now = modulation::Frame {
                        place,
                        at: seconds,
                        peak: |of| {
                            peak_at(
                                match of {
                                    Listen::Input => own,
                                    Listen::Key => key,
                                },
                                k,
                            )
                        },
                    };
                    let mut moved = 0.0;
                    for &n in &lane.swings {
                        moved += modulation::offset(swings, n, &now);
                    }
                    let base = value.clamp(0.0, 1.0) as f32;
                    value = parameter_modulation::heard(value, moved);
                    let heard = value as f32;
                    ring = Some(ring.map_or(
                        Ring {
                            place: lane.index,
                            base,
                            low: heard,
                            high: heard,
                        },
                        |ring| Ring {
                            base,
                            low: ring.low.min(heard),
                            high: ring.high.max(heard),
                            ..ring
                        },
                    ));
                }
                // Playing from somewhere it wasn't heading: a value told while
                // stopped (or before the jump) may never have reached what the
                // plug-in plays, so it's told again on this frame.
                let jumped = at.playing && lane.next != Some(position);
                lane.next = at.playing.then_some(position + 1);
                // Stepped, each point is told on its frame too, as REAPER
                // sends a VST3 one where an envelope turns.
                let corner = step > 1 && at.playing && lane.corner_at(position, rate, jumped);
                match lane.told {
                    Some(told) if told == value && !jumped => continue,
                    // Stepped: wait for the next step.
                    Some(_) if !frame.is_multiple_of(step) && !jumped && !corner => continue,
                    _ => {}
                }
                if lane.index == BYPASS_LANE {
                    // The slot's own: bypassed from the block it changes in.
                    bypass_lane = Some(value >= 0.5);
                } else if let Some(parts) = &mut parts {
                    let starts = takes == Automation::BlockStart;
                    let (at, index) = (frame, lane.index);
                    if !parts.is_due(Due { at, index, value, starts }) {
                        // No room: told on the next frame there is. Its
                        // routes go on.
                        continue;
                    }
                } else {
                    effect.automate(frame, lane.index, value);
                }
                lane.told = Some(value);
            }
            if ring.is_some() {
                self.rings.say(rings, ring);
                rings += 1;
            }
        }
        self.bypass_lane = bypass_lane;
        if let Some(parts) = parts {
            parts.in_order();
        }
    }
}

/// How loud `sound` is on frame `k`: the louder of its first two channels.
fn peak_at(sound: Option<&audio::AudioBuffer>, k: usize) -> f64 {
    let Some(sound) = sound else { return 0.0 };
    let of = |channel: usize| sound.channel(channel).get(k).map_or(0.0, |sample| f64::from(sample.abs()));
    (0..sound.channels().min(2)).map(of).fold(0.0, f64::max)
}

/// In place of a two-capsule microphone whose models are missing.
/// The rear capsule is a second measurement, not the right of a stereo pair.
pub struct FrontCapsule;

impl Processor for FrontCapsule {
    fn name(&self) -> &'static str {
        "front capsule"
    }

    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        if input.channels() == 0 {
            return;
        }
        let frames = (block.frames as usize).min(input.frames()).min(out.frames());
        let front = &input.channel(0)[..frames];
        for channel in 0..out.channels().min(2) {
            out.channel_mut(channel)[..frames].copy_from_slice(front);
        }
    }
}

/// The node for an effect that couldn't be made: whatever sound comes in
/// passes through, and it has the ports the slot was wired for (an
/// instrument's `midi`, with no sound in, plays silence).
pub struct Unavailable {
    waiting: Option<Arc<AtomicBool>>,
    ports: &'static [Port],
}

// Each with a `timeline` input, as every slot has (heard by nothing here).
const TIMELINE: Port = Port::input::<Timeline>("timeline");
const THROUGH: &[Port] = &[Port::input::<Audio>("in"), TIMELINE, Port::output::<Audio>("out")];
// Keep instrument return sends connected when its library is missing.
const INSTRUMENT: &[Port] = &[
    Port::input::<Midi>("midi"),
    TIMELINE,
    Port::output::<Audio>("out"),
    Port::output::<Audio>("main2"),
    Port::output::<Audio>("main3"),
    Port::output::<Audio>("main4"),
    Port::output::<Audio>("main5"),
    Port::output::<Audio>("main6"),
    Port::output::<Audio>("main7"),
    Port::output::<Audio>("main8"),
    Port::output::<Audio>("main9"),
    Port::output::<Audio>("main10"),
    Port::output::<Audio>("main11"),
    Port::output::<Audio>("main12"),
    Port::output::<Audio>("main13"),
    Port::output::<Audio>("main14"),
    Port::output::<Audio>("main15"),
    Port::output::<Audio>("main16"),
];
const NOTES: &[Port] = &[Port::input::<Midi>("midi"), TIMELINE, Port::output::<Midi>("midi")];
const BOTH: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    TIMELINE,
    Port::output::<Audio>("out"),
];

// A keyed one's: the sidechain `key` a send into its channels 3 and 4 is
// wired to, heard by nothing.
const KEY: Port = Port::input::<Audio>("key");
const THROUGH_KEYED: &[Port] = &[Port::input::<Audio>("in"), KEY, TIMELINE, Port::output::<Audio>("out")];
const BOTH_KEYED: &[Port] = &[
    Port::input::<Audio>("in"),
    KEY,
    Port::input::<Midi>("midi"),
    TIMELINE,
    Port::output::<Audio>("out"),
];

impl Unavailable {
    /// A pending insert is silent until made, unless bypassed. Keep the
    /// same ports so its sidechains stay wired throughout the scan.
    pub fn waiting(mut self, enabled: Arc<AtomicBool>) -> Self {
        self.waiting = Some(enabled);
        self
    }

    /// In place of an effect with a sidechain a send keys (it takes
    /// sound, and MIDI too when `midi_in`): its `key` input there for the
    /// send, which it doesn't hear. Without it the graph can't wire the
    /// send, and a whole project fails to build for one missing plug-in.
    pub const fn keyed(midi_in: bool) -> Unavailable {
        Unavailable {
            waiting: None,
            ports: if midi_in { BOTH_KEYED } else { THROUGH_KEYED },
        }
    }

    /// In place of a MIDI effect: its notes pass through.
    pub const fn notes() -> Unavailable {
        Unavailable {
            waiting: None,
            ports: NOTES,
        }
    }

    /// In place of an effect taking sound, MIDI, or both.
    pub const fn new(sound_in: bool, midi_in: bool) -> Unavailable {
        Unavailable {
            waiting: None,
            ports: match (sound_in, midi_in) {
                (true, true) => BOTH,
                (false, true) => INSTRUMENT,
                (_, false) => THROUGH,
            },
        }
    }
}

impl Default for Unavailable {
    /// In place of an effect.
    fn default() -> Unavailable {
        Unavailable::new(true, false)
    }
}

impl Processor for Unavailable {
    fn name(&self) -> &'static str {
        "unavailable"
    }

    fn ports(&self) -> &[Port] {
        self.ports
    }

    /// One block: a copy unless waiting for an enabled insert.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.waiting.as_ref().is_some_and(|enabled| enabled.load(Ordering::Relaxed)) {
            return;
        }
        if let (Some(input), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Midi>(0)) {
            <Midi as processor::Media>::merge(out, input, block.frames);
        }
        let sound_in = sound_port(self.ports, Direction::Input, "in");
        if let (Some(input), Some(out)) = (sound_in.and_then(|n| inputs.get::<Audio>(n)), outputs.get_mut::<Audio>(0)) {
            <Audio as processor::Media>::merge(out, input, block.frames);
        }
    }
}

pub mod mastering;
mod modulation;
mod parts;
pub mod phase;
mod wide;
pub use modulation::{DEPTH_LANES, Ring, Routed, depth_lane};
pub use wide::{PinMap, WideSlot};

#[cfg(test)]
mod tests;
