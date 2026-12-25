//! The lighting outlet: where the graph's DMX leaves it.
//!
//! The **processor** ([`DmxOutlet`]) takes every lighting player's DMX on
//! its input (`in`, merged by the graph: latest takes precedence), applies
//! each block's events to the universes it holds, and, when they changed,
//! publishes them to the control side as one plain value (a `#[state]`:
//! copied, never allocated). At most [`MAX_UNIVERSES`]; an event on another
//! is counted and dropped.
//!
//! It also follows the transport (`timeline`), for the safety rules'
//! on-stop (#1159). From the block where the transport goes from playing
//! to stopped until it plays again, what it publishes (and so what every
//! output sends, whatever its kind) is the frame on the wire when it
//! stopped ([`OnStop::Hold`], whatever the players send after: a stop that
//! returns the playhead to where play started doesn't change the lights),
//! black ([`OnStop::Black`]), or that frame brought down to black over
//! [`OnStop::FadeToBlack`]'s seconds, counted in the blocks' frames (wall
//! time: blocks run while stopped). Play again, and the show's frame at
//! the playhead is back on that block. (Hold as the frame at the stop is
//! the default taken on #1159 until the owner says otherwise.) Every channel
//! is dimmed but the [`Steady`] ones (none, unless the safety rules'
//! `on_stop_keeps_heads` asks: where a head points, its wheels, its shutter),
//! which stay as they were at the stop. Scaled with the rest, a head swings
//! to the end of its travel and a shutter goes through its strobe range on
//! the way down, lit. An engine that never played has had no stop: its
//! lights (a cue taken by hand) are as they are.
//!
//! **A hand after a stop** ([`Hands`]) isn't kept waiting for Play: with a
//! hold over the show (BLACK OUT, Walk-in) on, or something pressed on the
//! desk that wasn't at the stop, what's lit is what the players send now. Let
//! go again, the stop's frame (or its dark) is back.
//!
//! **A panic** ([`Source::set_safety`]) is made dark here, on every frame as
//! it's read ([`Source::set_dark`]): from the next one offered, playing or
//! stopped, whatever the players are still making of it.
//!
//! The **control side** ([`Forwarding`]) is one thread that offers the
//! latest universes to the DMX output service (`dmx_out::DmxOut::send`)
//! `hz` times a second, stamped with the clock's time; each universe's
//! limiter there decides what goes on the wire (a changed frame at most
//! `max_hz`, an unchanged one at least `keepalive_hz`). Where it sends is
//! set at any time ([`Target`]): nothing, the in-memory fake in tests, or
//! Art-Net and sACN (`dmx-artnet`) when an output is configured.
//!
//! **Blind** ([`Target::blind`]): the room's lights parked on one frame
//! while everything else (the show, the desk, the visualizer, every read
//! of the lights) goes on with what *would* go out. Only what's offered to
//! the output service is parked, so the wire holds the parked frame and
//! [`Source::lights`] is the live one. Back to live, the wire crossfades
//! from the parked frame to the live one over [`BLIND_RETURN_SECONDS`]. A
//! panic (the safety rules) is never parked, nor is a black out (a hold over
//! the show with every light dark): it goes out at once. Never remembered: a
//! new engine is live.
//!
//! **Held bytes** ([`Source::hold`]): a fixture under test (`playback`'s
//! `Tests`) is a few channels held at bytes above everything, laid over
//! the universes each time the control side reads them
//! ([`Source::lights`]), so the wire, the stage's sACN and every read of
//! the lights agree, the transport playing or stopped. Nothing of it is on
//! the audio thread or the lighting tick.
//!
//! **The strobe ceiling** ([`Source::set_ceiling`]) is held last, on what goes
//! out ([`Target::kept`]): the show's frames are under it already, and nothing
//! above (a stop and a hand over it, a panic, the master, a frozen stage,
//! blind), pressed however fast, makes a strobe of them. A fixture under test
//! is left out.

pub mod heads;

use std::{
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use dmx::{CHANNELS, Dmx};
use dmx_out::{DmxOut, DmxOutRef, Frame};
use light_safety::OnStop;
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, Clock, ClockRef};
use transport::Timeline;

/// The most universes the outlet holds.
pub const MAX_UNIVERSES: usize = dmx::UNIVERSES;

/// Every universe the outlet holds, as the control side reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lights {
    /// Which universe each slot is; `0` is a free slot (universes count from 1).
    pub numbers: [u16; MAX_UNIVERSES],
    pub levels: [[u8; CHANNELS]; MAX_UNIVERSES],
}

impl Default for Lights {
    fn default() -> Self {
        Lights {
            numbers: [0; MAX_UNIVERSES],
            levels: [[0; CHANNELS]; MAX_UNIVERSES],
        }
    }
}

impl Lights {
    /// The universes held, as the output service takes them.
    #[must_use]
    pub fn frame(&self, at: f64) -> Frame {
        Frame {
            at,
            universes: self
                .numbers
                .iter()
                .zip(&self.levels)
                .filter(|(n, _)| **n != 0)
                .map(|(n, levels)| (*n, *levels))
                .collect(),
        }
    }

    /// Universe `number`'s levels, if it's held.
    #[must_use]
    pub fn universe(&self, number: u16) -> Option<&[u8; CHANNELS]> {
        self.numbers
            .iter()
            .position(|n| *n == number && number != 0)
            .map(|slot| &self.levels[slot])
    }
}

/// The channels an on-stop leaves as they are, by universe. None: every
/// channel is dimmed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Steady {
    /// Which universe each slot is; `0` is a free slot.
    numbers: [u16; MAX_UNIVERSES],
    /// A bit a channel.
    channels: [[u64; CHANNELS / 64]; MAX_UNIVERSES],
}

impl Steady {
    /// These channels (universe, channel from 0). One past the universe, or
    /// on a universe past [`MAX_UNIVERSES`], is left out: it isn't sent.
    #[must_use]
    pub fn new(channels: impl IntoIterator<Item = (u16, u16)>) -> Steady {
        let mut steady = Steady::default();
        for (universe, channel) in channels {
            let slot = steady.numbers.iter().position(|n| *n == universe).filter(|_| universe != 0);
            let Some(slot) = slot.or_else(|| steady.numbers.iter().position(|n| *n == 0).filter(|_| universe != 0)) else {
                continue;
            };
            steady.numbers[slot] = universe;
            if let Some(bits) = steady.channels[slot].get_mut(usize::from(channel) / 64) {
                *bits |= 1 << (channel % 64);
            }
        }
        steady
    }

    /// Universe `number`'s, a bit a channel.
    fn of(&self, number: u16) -> [u64; CHANNELS / 64] {
        self.numbers
            .iter()
            .position(|n| *n == number && number != 0)
            .map_or([0; CHANNELS / 64], |slot| self.channels[slot])
    }
}

/// The lighting outlet.
#[architect::processor(name = "lighting outlet")]
pub struct DmxOutlet {
    /// The universes as the last block left them.
    #[init(Box::default())]
    held: Box<Lights>,
    /// The frame on the wire when the transport stopped: what a fade
    /// brings down.
    #[init(Box::default())]
    at_stop: Box<Lights>,
    /// What wasn't to be dimmed then: that frame's channels, whatever is
    /// patched since.
    #[init(Steady::default())]
    steady_at_stop: Steady,
    /// What's published while an on-stop dims the show (scratch, kept so
    /// a block never allocates).
    #[init(Box::default())]
    shown: Box<Lights>,
    /// What the rig does when the transport stops: the project's rule,
    /// taken at a block's start.
    #[value]
    #[init(OnStop::Hold)]
    pub on_stop: OnStop,
    /// The transport stands still only to move (a seek's pre-roll) and plays
    /// on by itself: the frame is held meanwhile, no on-stop. Each such move
    /// has its own number, 0 none.
    #[value]
    #[init(0)]
    pub moving: u32,
    /// The last of them that played on: a stop since is a stop.
    #[init(0)]
    moved: u32,
    /// How many times the rig was patched another way: one while stopped, and
    /// the frame at the stop is of addresses that aren't its any more. What
    /// the players send for the rig as it is now is held in its place.
    #[value]
    #[init(0)]
    pub repatched: u32,
    #[init(0)]
    repatched_seen: u32,
    /// Frames since such a patch, while its frame is waited for.
    #[init(None)]
    retake: Option<u64>,
    /// What an on-stop doesn't dim, taken with the frame the wire has when
    /// the transport stops.
    #[value]
    #[init(Steady::default())]
    pub steady: Steady,
    /// What hands have on the lights now.
    #[value]
    #[init(Hands::default())]
    pub hands: Hands,
    /// What they had when the transport stopped.
    #[init(Hands::default())]
    hands_at_stop: Hands,
    /// Frames since a hand took the lights from the stop, while it has them.
    #[init(None)]
    in_hand: Option<u64>,
    /// The transport played on the last block that said.
    #[init(false)]
    was_playing: bool,
    /// Frames since the transport stopped, while it stays stopped.
    #[init(None)]
    stopped_for: Option<u64>,
    /// The share of the stopped frame last published, while dimming.
    #[init(None)]
    dimmed: Option<f32>,
    /// What the control side reads.
    #[state]
    #[init(Lights::default())]
    pub lights: Lights,
    #[init(0)]
    dropped_total: u64,
    /// Events on a universe past [`MAX_UNIVERSES`], ever.
    #[measure]
    pub dropped: u64,
}

const PORTS: &[Port] = &[Port::input::<Dmx>("in"), Port::input::<Timeline>("timeline")];

/// The share of the show `on_stop` leaves `frames` frames after a stop, at
/// `hz` frames a second.
#[must_use]
pub fn gain(on_stop: OnStop, frames: u64, hz: u32) -> f32 {
    match on_stop {
        OnStop::Hold => 1.0,
        OnStop::Black => 0.0,
        OnStop::FadeToBlack { seconds } => {
            #[expect(clippy::cast_precision_loss, reason = "seconds of frames, far inside an f64's integers")]
            let since = frames as f64 / f64::from(hz.max(1));
            #[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
            let left = (1.0 - since / f64::from(seconds.max(f32::EPSILON))).clamp(0.0, 1.0) as f32;
            left
        }
    }
}

/// What hands have on the lights: a value, given from the control side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hands {
    /// A hold over the show is on.
    pub over: bool,
    /// The safety rules' panic is on: the players send dark. The outlet's
    /// frames are dark in it anyway ([`Source::lights`]).
    pub panic: bool,
    /// What's pressed on the desk by hand, as one number; 0: nothing.
    pub pressed: u64,
}

impl Hands {
    /// Whether they have the lights while the transport is stopped, since it
    /// stopped with `at_stop`. A hold or a panic the transport stopped under
    /// is in the frame held, so under [`OnStop::Hold`] what plays now shows
    /// once it's let go; it lights nothing a stop made dark.
    fn take(self, at_stop: Hands, on_stop: OnStop) -> bool {
        let holds = on_stop == OnStop::Hold;
        self.over || (holds && (at_stop.over || at_stop.panic)) || (self.pressed != at_stop.pressed && (holds || self.pressed != 0))
    }
}

/// The part of a second a hand waits for the players, at most, when they send
/// nothing new (it's already what they sent).
const HAND_WAITS: u64 = 4;

/// How long after a patch, in seconds, what the players send is that patch's
/// show, built again.
const RETAKES: u64 = 3;

impl Processor for DmxOutletProcessor {
    fn name(&self) -> &'static str {
        "lighting outlet"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        // The transport first: a stop keeps the frame the wire had, before
        // this block's events (a stop that returns the playhead brings the
        // start's frame with it).
        let dimming = self.follow_transport(block, inputs);
        let changed = self.apply(inputs);
        self.retake(block, dimming.is_some(), changed);
        let in_hand = dimming.is_some() && self.hands.read().take(self.hands_at_stop, self.rule());
        if in_hand {
            // The stop's frame until the players send what was pressed: they
            // may have been sending another place's all along.
            let frames = self.in_hand.map_or(0, |frames| frames.saturating_add(u64::from(block.frames)));
            self.in_hand = Some(frames);
            if !changed && self.dimmed.is_some() && frames < u64::from(block.rate.hz()) / HAND_WAITS {
                return;
            }
        } else if self.in_hand.take().is_some() {
            self.dimmed = None;
        }
        let Some(gain) = dimming.filter(|_| !in_hand) else {
            if changed || self.dimmed.is_some() {
                self.lights.set(*self.held);
            }
            self.dimmed = None;
            return;
        };
        if self.dimmed.is_none_or(|was| (gain - was).abs() > f32::EPSILON) {
            let (at_stop, steady, shown) = (&*self.at_stop, &self.steady_at_stop, &mut *self.shown);
            shown.numbers = at_stop.numbers;
            for ((number, into), from) in at_stop.numbers.iter().zip(shown.levels.iter_mut()).zip(&at_stop.levels) {
                let steady = steady.of(*number);
                for (channel, (level, show)) in into.iter_mut().zip(from).enumerate() {
                    if steady[channel / 64] >> (channel % 64) & 1 == 1 {
                        *level = *show;
                        continue;
                    }
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a level scaled by a share from 0 to 1"
                    )]
                    let dimmed = (f32::from(*show) * gain) as u8;
                    *level = dimmed;
                }
            }
            self.lights.set(*self.shown);
            self.dimmed = Some(gain);
        }
    }
}

impl DmxOutletProcessor {
    /// The block's events applied to the universes held: whether any arrived.
    fn apply(&mut self, inputs: &Inputs<'_>) -> bool {
        let Some(events) = inputs.get::<Dmx>(0) else { return false };
        if events.is_empty() {
            return false;
        }
        let held = &mut *self.held;
        let mut dropped = 0;
        for event in events.iter().filter(|event| event.universe != 0) {
            let slot = match held.numbers.iter().position(|n| *n == event.universe) {
                Some(slot) => slot,
                None => match held.numbers.iter().position(|n| *n == 0) {
                    Some(free) => {
                        held.numbers[free] = event.universe;
                        free
                    }
                    None => {
                        dropped += 1;
                        continue;
                    }
                },
            };
            if let Some(level) = held.levels[slot].get_mut(usize::from(event.channel)) {
                *level = event.level;
            }
        }
        if dropped > 0 {
            self.dropped_total += dropped;
            self.dropped.set(self.dropped_total);
        }
        true
    }

    /// The rig patched another way while `stopped`: the frame held is the one
    /// the players send for it (`changed`: they sent something).
    fn retake(&mut self, block: &Block, stopped: bool, changed: bool) {
        let patched = *self.repatched.read();
        if std::mem::replace(&mut self.repatched_seen, patched) != patched {
            self.retake = Some(0);
        }
        let Some(frames) = self.retake.take().filter(|_| stopped) else {
            return;
        };
        if changed {
            *self.at_stop = *self.held;
            self.steady_at_stop = *self.steady.read();
            self.dimmed = None;
            // Taken under a hold, a panic or a press: it's in that frame, as one
            // the transport stopped under is.
            if self.rule() == OnStop::Hold {
                self.hands_at_stop = *self.hands.read();
            }
        }
        let frames = frames + u64::from(block.frames);
        self.retake = (frames < RETAKES * u64::from(block.rate.hz())).then_some(frames);
    }

    /// The transport this block (its last word on playing, if it said):
    /// while stopped after playing, the share of the stopped frame to show
    /// (1 for hold).
    fn follow_transport(&mut self, block: &Block, inputs: &Inputs<'_>) -> Option<f32> {
        let playing = inputs
            .get::<Timeline>(1)
            .and_then(|timeline| timeline.iter().last())
            .map(|event| event.playing);
        match (playing, self.stopped_for) {
            (Some(true), stopped) => {
                if stopped.is_some() {
                    self.moved = *self.moving.read();
                }
                self.stopped_for = None;
            }
            (Some(false), None) if self.was_playing => {
                self.stopped_for = Some(0);
                *self.at_stop = *self.held;
                self.steady_at_stop = *self.steady.read();
                self.hands_at_stop = *self.hands.read();
            }
            (Some(false) | None, Some(frames)) => self.stopped_for = Some(frames + u64::from(block.frames)),
            (Some(false) | None, None) => {}
        }
        if let Some(playing) = playing {
            self.was_playing = playing;
        }
        if self.on_its_way() {
            self.stopped_for = self.stopped_for.map(|_| 0);
        }
        let on_stop = self.rule();
        self.stopped_for.map(|frames| gain(on_stop, frames, block.rate.hz()))
    }

    /// What a stop does now.
    fn rule(&mut self) -> OnStop {
        if self.on_its_way() { OnStop::Hold } else { *self.on_stop.read() }
    }

    /// Whether the stop is a move's, still to play on.
    fn on_its_way(&mut self) -> bool {
        let moving = *self.moving.read();
        moving != 0 && moving != self.moved
    }
}

/// Where the outlet's DMX is sent, and whether the room is blind to it;
/// set at any time. Cheap to clone.
#[derive(Clone, Default)]
pub struct Target(
    Arc<RwLock<Option<DmxOutRef>>>,
    Arc<RwLock<Blinding>>,
    Arc<std::sync::Mutex<heads::Turning>>,
    Arc<std::sync::Mutex<Limit>>,
);

/// The strobe ceiling on what goes out, and when it last did.
#[derive(Debug, Default)]
struct Limit {
    wire: light_safety_engine::wire::Wire,
    last: f64,
}

/// How long the wire takes back from a blind's parked frame to the live
/// one, seconds.
pub const BLIND_RETURN_SECONDS: f64 = 0.5;

/// What the wire holds instead of the live frame.
#[derive(Debug, Default)]
struct Blinding {
    /// Blind: this goes out, whatever plays.
    parked: Option<Box<Lights>>,
    /// Back to live: from this frame, since the first offer after (its
    /// time, once known).
    returning: Option<(Box<Lights>, Option<f64>)>,
}

impl Target {
    /// Blind on `parked` (the room holds it, whatever plays), or back to
    /// live (`None`: a crossfade from what was parked). Blind again while
    /// blind keeps the first frame parked.
    pub fn blind(&self, parked: Option<Lights>) {
        let mut blinding = self.1.write().unwrap_or_else(PoisonError::into_inner);
        match (parked, blinding.parked.take()) {
            (Some(_), Some(was)) => blinding.parked = Some(was),
            (Some(parked), None) => {
                blinding.parked = Some(Box::new(parked));
                blinding.returning = None;
            }
            (None, Some(was)) => blinding.returning = Some((was, None)),
            (None, None) => {}
        }
    }

    /// What the wire holds now for `live`, a crossfade back from blind part
    /// way included: what a blind parks.
    #[must_use]
    pub fn going_out(&self, live: Option<Lights>) -> Option<Lights> {
        let last = self.3.lock().unwrap_or_else(PoisonError::into_inner).last;
        self.wire(live, last, false)
    }

    /// The frame parked, while blind.
    #[must_use]
    pub fn blinded(&self) -> Option<Lights> {
        self.1.read().unwrap_or_else(PoisonError::into_inner).parked.as_deref().copied()
    }

    /// What goes on the wire at `at` for `live` (what plays): the parked
    /// frame while blind, a crossfade back from it, else `live`. One made
    /// dark at once (`through`: a panic, a black out) goes out as it is,
    /// never parked.
    #[must_use]
    pub fn wire(&self, live: Option<Lights>, at: f64, through: bool) -> Option<Lights> {
        if through {
            return live;
        }
        {
            let blinding = self.1.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(parked) = &blinding.parked {
                return Some(**parked);
            }
            if blinding.returning.is_none() {
                return live;
            }
        }
        let mut blinding = self.1.write().unwrap_or_else(PoisonError::into_inner);
        let Some((from, since)) = &mut blinding.returning else {
            return live;
        };
        let since = *since.get_or_insert(at);
        let share = ((at - since) / BLIND_RETURN_SECONDS).clamp(0.0, 1.0);
        if share >= 1.0 {
            blinding.returning = None;
            return live;
        }
        Some(between(from, &live.unwrap_or_default(), share))
    }

    /// [`wire`](Self::wire) for `live` of `source`, its moving heads kept
    /// ([`heads`]), no channel that steps swept, and under the strobe ceiling:
    /// what goes out.
    #[must_use]
    pub fn kept(&self, source: &Source, live: Option<Lights>, at: f64) -> Option<Lights> {
        let through = source.panicked() || live.as_ref().is_some_and(|live| source.blacked_out(live));
        let parked = !through && self.blinded().is_some();
        let mut lights = self.wire(live, at, through)?;
        // A universe that doesn't go out is dark there: what comes up when
        // it's on again is a flash as any is.
        if let Some(outputs) = self.get().map(|out| out.outputs()) {
            for number in &mut lights.numbers {
                if outputs.get(*number).is_none_or(|output| !output.enabled) {
                    *number = 0;
                }
            }
        }
        let held = source.1.read().unwrap_or_else(PoisonError::into_inner);
        // Before the heads: one crossing a keep-out may be dark by its shutter.
        if !held.steps.is_empty()
            && !parked
            && let Some(live) = &live
        {
            for (universe, channel) in &held.steps {
                let at = usize::from(*channel);
                if let (Some(slot), Some(byte)) = (
                    lights.numbers.iter().position(|n| n == universe && *n != 0),
                    live.universe(*universe).and_then(|levels| levels.get(at)),
                ) {
                    lights.levels[slot][at] = *byte;
                }
            }
        }
        if !held.heads.is_empty() {
            self.2.lock().unwrap_or_else(PoisonError::into_inner).keep(
                &held.heads,
                &mut lights,
                live.as_ref().filter(|_| !parked),
                &held.bytes,
                at,
            );
        }
        let mut limit = self.3.lock().unwrap_or_else(PoisonError::into_inner);
        let Limit { wire, last } = &mut *limit;
        #[expect(clippy::cast_possible_truncation, reason = "seconds between two frames")]
        let seconds = (at - *last).clamp(0.0, 1.0) as f32;
        *last = last.max(at);
        held.under_ceiling(wire);
        wire.clamp(&lights.numbers, &mut lights.levels, &held.tested, seconds);
        Some(lights)
    }

    /// Nothing goes out at `at`, output being off: a node told so is dark, so
    /// what comes up when it's on again is a flash as any is.
    pub fn off(&self, source: &Source, at: f64) {
        let held = source.1.read().unwrap_or_else(PoisonError::into_inner);
        let mut limit = self.3.lock().unwrap_or_else(PoisonError::into_inner);
        let Limit { wire, last } = &mut *limit;
        #[expect(clippy::cast_possible_truncation, reason = "seconds between two frames")]
        let seconds = (at - *last).clamp(0.0, 1.0) as f32;
        *last = last.max(at);
        held.under_ceiling(wire);
        wire.clamp(&[], &mut [], &[], seconds);
    }

    /// Send to `out` from now on; `None` sends nowhere.
    pub fn set(&self, out: Option<DmxOutRef>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = out;
    }

    #[must_use]
    pub fn get(&self) -> Option<DmxOutRef> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The outlet whose universes are forwarded; replaced when the graph makes
/// a new one, which is given the on-stop rule (and what it leaves alone) the
/// last one had. Cheap to clone.
#[derive(Clone, Default)]
pub struct Source(Arc<RwLock<Outlet>>, Arc<RwLock<Held>>);

/// The current outlet, and what a new one is told.
#[derive(Default)]
struct Outlet {
    current: Option<DmxOutletController>,
    /// What the last one had out when it went (a song with no lights came
    /// in), while there's none: the rig still has it, and is to go dark.
    left: Option<Box<Lights>>,
    /// The current one goes when the song coming in lands ([`Source::leave`]).
    leaving: bool,
    on_stop: OnStop,
    /// The move under way ([`DmxOutlet::moving`]), and the last one's number.
    moving: (u32, u32),
    repatched: u32,
    steady: Steady,
    hands: Hands,
}

impl Outlet {
    fn tell_hands(&self) {
        if let Some(outlet) = &self.current {
            outlet.set_hands(self.hands);
        }
    }
}

/// What's held over the show (a fixture under test), and what the safety
/// rules let through of it: panic lets none of it through, and with
/// strobes off its strobe channels are held closed.
#[derive(Debug)]
struct Held {
    /// (universe, channel from 0, byte).
    bytes: Vec<(u16, u16, u8)>,
    /// The held strobe channels' closed bytes, laid over `bytes` with
    /// strobes off.
    strobes: Vec<(u16, u16, u8)>,
    panic: bool,
    /// Another song is coming in: the rules it's told with keep the panic as
    /// it is ([`Source::song_coming`]).
    song_coming: bool,
    /// The stage frozen, under the grand master and what's in `bytes`.
    frozen: Vec<(u16, u16, u8)>,
    /// What a panic leaves the rig's lights at, over the show's frame.
    dark: Vec<(u16, u16, u8)>,
    /// The rig's universes, and those of rigs before it that it hasn't, dark
    /// ([`Source::set_universes`]).
    rig: Vec<u16>,
    behind: Option<Box<Lights>>,
    /// The show is its rig's song's: nothing it has out is the last one's.
    landed: bool,
    no_strobes: bool,
    /// The grand master, and the channels it scales (the rig's intensities),
    /// under what's held.
    master: f32,
    intensities: Vec<(u16, u16)>,
    /// Those of the song on its way, till it has landed.
    next_intensities: Option<Vec<(u16, u16)>>,
    /// The rig's moving heads.
    heads: Vec<heads::Head>,
    /// The rig's channels that step (shutters, wheels).
    steps: Vec<(u16, u16)>,
    /// What of `bytes` is a fixture under test.
    tested: Vec<(u16, u16)>,
    /// The rig's fixtures, and the flashes a second each may make.
    lamps: Vec<light_safety_engine::wire::Lamp>,
    ceiling: f32,
    /// Those of the song playing that the one on its way hasn't, under its
    /// ceiling too, till that one lands ([`Source::arriving`]).
    arriving: bool,
    /// It's this song's own rig that changes ([`Source::repatching`]).
    repatching: bool,
    leaving: Vec<light_safety_engine::wire::Lamp>,
    leaving_ceiling: f32,
}

impl Default for Held {
    fn default() -> Held {
        Held {
            bytes: Vec::new(),
            strobes: Vec::new(),
            panic: false,
            song_coming: false,
            frozen: Vec::new(),
            dark: Vec::new(),
            rig: Vec::new(),
            behind: None,
            landed: false,
            no_strobes: false,
            master: 1.0,
            intensities: Vec::new(),
            next_intensities: None,
            heads: Vec::new(),
            steps: Vec::new(),
            tested: Vec::new(),
            lamps: Vec::new(),
            ceiling: light_safety::DEFAULT_MAX_HZ,
            arriving: false,
            repatching: false,
            leaving: Vec::new(),
            leaving_ceiling: f32::INFINITY,
        }
    }
}

impl Held {
    /// The fixtures `wire` holds to the ceiling now.
    fn under_ceiling(&self, wire: &mut light_safety_engine::wire::Wire) {
        if self.leaving.is_empty() {
            wire.set(&self.lamps, self.ceiling.min(self.leaving_ceiling));
        } else {
            let all: Vec<_> = self.lamps.iter().chain(&self.leaving).cloned().collect();
            wire.set(&all, self.ceiling.min(self.leaving_ceiling));
        }
    }
}

impl Lights {
    /// `channels` (universe, channel from 0) scaled by `level`.
    pub fn scale(&mut self, channels: &[(u16, u16)], level: f32) {
        for (universe, channel) in channels {
            let Some(slot) = self.numbers.iter().position(|n| n == universe && *universe != 0) else {
                continue;
            };
            if let Some(byte) = self.levels[slot].get_mut(usize::from(*channel)) {
                *byte = (f32::from(*byte) * level).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    /// `held` (universe, channel from 0, byte) laid over these levels: a
    /// universe not here takes a free slot; one past [`MAX_UNIVERSES`], or
    /// a channel past 512, is left out.
    pub fn hold(&mut self, held: &[(u16, u16, u8)]) {
        for (universe, channel, byte) in held.iter().copied().filter(|(universe, _, _)| *universe != 0) {
            let slot = match self.numbers.iter().position(|n| *n == universe) {
                Some(slot) => slot,
                None => match self.numbers.iter().position(|n| *n == 0) {
                    Some(free) => {
                        self.numbers[free] = universe;
                        free
                    }
                    None => continue,
                },
            };
            if let Some(level) = self.levels[slot].get_mut(usize::from(channel)) {
                *level = byte;
            }
        }
    }
}

impl Source {
    pub fn set(&self, outlet: Option<DmxOutletController>) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(outlet) = &outlet {
            outlet.set_on_stop(source.on_stop);
            outlet.set_moving(source.moving.0);
            outlet.set_steady(source.steady);
            outlet.set_repatched(source.repatched);
        }
        source.left = match (&source.current, &outlet) {
            (Some(was), None) => Some(Box::new(was.lights())),
            // For the universes the next rig hasn't ([`Source::set_universes`]).
            (Some(was), Some(_)) if source.leaving => Some(Box::new(was.lights())),
            (Some(_), Some(_)) => None,
            (None, _) => source.left.take(),
        };
        source.current = outlet;
        source.leaving = false;
        source.tell_hands();
    }

    /// The outlet isn't in the graph of the song coming in: it's read till
    /// that song [`landed`](Self::landed), then none is.
    pub fn leave(&self) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).leaving = true;
    }

    /// A song is on its way while another plays: what's told next is its rig,
    /// and the fixtures of the one playing are under the strobe ceiling
    /// ([`set_ceiling`](Self::set_ceiling)) till it has
    /// [`landed`](Self::landed).
    pub fn arriving(&self) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).arriving = true;
    }

    /// The song playing is patched another way: as [`arriving`](Self::arriving),
    /// and the grand master scales where its lights were and where they'll be
    /// till a frame of the new rig has [`landed`](Self::landed). Nobody knows
    /// to the frame when that is, and a rig dimmed doesn't flash.
    pub fn repatching(&self) {
        let mut held = self.1.write().unwrap_or_else(PoisonError::into_inner);
        (held.arriving, held.repatching) = (true, true);
    }

    /// The song coming in has landed: an outlet [`leave`](Self::leave) named
    /// is gone, and what the show still has out on a universe its rig hasn't
    /// is the last song's.
    pub fn landed(&self) {
        if self.0.read().unwrap_or_else(PoisonError::into_inner).leaving {
            self.set(None);
        }
        let settled = {
            let held = self.1.read().unwrap_or_else(PoisonError::into_inner);
            held.landed && !held.arriving
        };
        if !settled {
            let mut held = self.1.write().unwrap_or_else(PoisonError::into_inner);
            (held.landed, held.arriving, held.repatching) = (true, false, false);
            (held.leaving, held.leaving_ceiling) = (Vec::new(), f32::INFINITY);
            if let Some(next) = held.next_intensities.take() {
                held.intensities = next;
            }
        }
    }

    /// The rig's universes from now on, told before its lights are
    /// ([`set_dark`](Self::set_dark)). One the last rig lit and this one
    /// hasn't is sent dark once the song has [`landed`](Self::landed) (or the
    /// show stops sending it): a node keeps the last frame it was sent.
    pub fn set_universes(&self, rig: Vec<u16>) {
        if self.1.read().unwrap_or_else(PoisonError::into_inner).rig == rig {
            return;
        }
        let sent = self.lit();
        let left = self.0.read().unwrap_or_else(PoisonError::into_inner).left.clone();
        let mut held = self.1.write().unwrap_or_else(PoisonError::into_inner);
        let was = held.behind.take();
        let mut behind = Lights::default();
        for number in was.iter().flat_map(|was| was.numbers).chain(held.rig.iter().copied()) {
            if number == 0 || rig.contains(&number) || behind.numbers.contains(&number) {
                continue;
            }
            // Dark already if it was behind before; else its lights dark, its
            // heads left where they are.
            let dark: Vec<_> = held.dark.iter().copied().filter(|(universe, ..)| *universe == number).collect();
            let levels = match was.as_ref().and_then(|was| was.universe(number)) {
                Some(levels) => *levels,
                None if dark.is_empty() => [0; CHANNELS],
                None => {
                    let of = |lights: Option<&Lights>| lights.and_then(|lights| lights.universe(number)).copied();
                    // Never sent: nothing to put out.
                    let Some(levels) = of(sent.as_ref()).or_else(|| of(left.as_deref())) else {
                        continue;
                    };
                    levels
                }
            };
            behind.hold(&[(number, 0, 0)]);
            if let Some(slot) = behind.numbers.iter().position(|n| *n == number) {
                behind.levels[slot] = levels;
                behind.hold(&dark);
            }
        }
        held.behind = (behind.numbers != [0; MAX_UNIVERSES]).then(|| Box::new(behind));
        held.rig = rig;
        held.landed = false;
    }

    /// What hands have on the desk now: a hold `over` the show, and what's
    /// `pressed` ([`Hands`]). From the next block, for a transport that has
    /// stopped.
    pub fn set_hands(&self, over: bool, pressed: u64) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        source.hands = Hands {
            over,
            pressed,
            ..source.hands
        };
        source.tell_hands();
    }

    /// What a stop does ([`Self::set_on_stop`]).
    #[must_use]
    pub fn on_stop(&self) -> OnStop {
        self.0.read().unwrap_or_else(PoisonError::into_inner).on_stop
    }

    /// What the rig does when the transport stops, from the next block on
    /// (the project's safety rules' on-stop).
    pub fn set_on_stop(&self, on_stop: OnStop) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        source.on_stop = on_stop;
        if let Some(outlet) = &source.current {
            outlet.set_on_stop(on_stop);
        }
    }

    /// Whether the transport, stopped, is only on its way somewhere and
    /// plays on by itself (a seek's pre-roll): told before it stops.
    pub fn set_moving(&self, moving: bool) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let last = source.moving.1;
        let next = if moving { last.wrapping_add(1).max(1) } else { last };
        source.moving = (if moving { next } else { 0 }, next);
        if let Some(outlet) = &source.current {
            outlet.set_moving(source.moving.0);
        }
    }

    /// The channels (universe, channel from 0) an on-stop leaves where they
    /// are, from the next stop on; none: it dims every one.
    pub fn set_steady(&self, channels: impl IntoIterator<Item = (u16, u16)>) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let steady = Steady::new(channels);
        if source.steady == steady {
            return;
        }
        source.steady = steady;
        if let Some(outlet) = &source.current {
            outlet.set_steady(source.steady);
        }
    }

    /// The rig is patched another way from the next build on: a frame held
    /// from a stop is taken again ([`DmxOutlet::repatched`]).
    pub fn repatched(&self) {
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        source.repatched = source.repatched.wrapping_add(1);
        if let Some(outlet) = &source.current {
            outlet.set_repatched(source.repatched);
        }
    }

    /// What the players have, before the grand master and anything held: what
    /// a freeze keeps.
    #[must_use]
    pub fn published(&self) -> Option<Lights> {
        let source = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let (playing, left) = (source.current.as_ref().map(DmxOutletController::lights), source.left.clone());
        drop(source);
        let held = self.1.read().unwrap_or_else(PoisonError::into_inner);
        playing.or_else(|| {
            let mut left = *left?;
            if held.dark.is_empty() {
                left.levels = [[0; CHANNELS]; MAX_UNIVERSES];
            }
            left.hold(
                &held
                    .dark
                    .iter()
                    .copied()
                    .filter(|(n, ..)| left.numbers.contains(n))
                    .collect::<Vec<_>>(),
            );
            Some(left)
        })
    }

    /// From now on `frozen` (universe, channel from 0, byte) is the show, the
    /// grand master over it; empty: not frozen.
    pub fn freeze(&self, frozen: Vec<(u16, u16, u8)>) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).frozen = frozen;
    }

    /// Another song is about to be opened over this one: a panic lasts till
    /// it's cleared, so the rules told next (the song's own) leave it as it is.
    pub fn song_coming(&self, coming: bool) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).song_coming = coming;
    }

    /// The universes the current outlet last published, with the held
    /// bytes over them. With no outlet, the last one's with the rig's lights
    /// dark ([`Source::set_dark`]; every channel at 0 when nobody said which
    /// they are).
    #[must_use]
    pub fn lights(&self) -> Option<Lights> {
        let lights = self.lit();
        let held = self.1.read().unwrap_or_else(PoisonError::into_inner);
        let Some(behind) = &held.behind else { return lights };
        let mut lights = lights.unwrap_or_default();
        for (number, levels) in behind.numbers.iter().zip(&behind.levels).filter(|(n, _)| **n != 0) {
            let slot = lights.numbers.iter().position(|n| n == number);
            if slot.is_some() && !held.landed {
                continue;
            }
            if let Some(free) = slot.or_else(|| lights.numbers.iter().position(|n| *n == 0)) {
                lights.numbers[free] = *number;
                lights.levels[free] = *levels;
            }
        }
        Some(lights)
    }

    /// [`lights`](Self::lights) of the rig's own universes.
    fn lit(&self) -> Option<Lights> {
        let published = self.published();
        let held = self.1.read().unwrap_or_else(PoisonError::into_inner);
        let published = if held.frozen.is_empty() || held.panic {
            published
        } else {
            let mut lights = published.unwrap_or_default();
            lights.hold(&held.frozen);
            Some(lights)
        };
        let published = published.map(|mut lights| {
            if held.master < 1.0 {
                lights.scale(&held.intensities, held.master);
            }
            lights
        });
        if held.panic {
            let mut lights = published?;
            // Not a universe the show doesn't send: it would be all zeroes.
            let mut dark = held.dark.clone();
            dark.retain(|(universe, _, _)| lights.numbers.contains(universe));
            lights.hold(&dark);
            return Some(lights);
        }
        if held.bytes.is_empty() {
            return published;
        }
        let mut lights = published.unwrap_or_default();
        lights.hold(&held.bytes);
        if held.no_strobes {
            lights.hold(&held.strobes);
        }
        Some(lights)
    }

    /// From now on `held` (universe, channel from 0, byte) is laid over
    /// what the outlet publishes, above every player; empty: nothing held.
    /// `strobes` are its strobe channels closed, laid over it while the
    /// safety rules have strobes off.
    pub fn hold(&self, held: Vec<(u16, u16, u8)>, strobes: Vec<(u16, u16, u8)>) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        now.bytes = held;
        now.strobes = strobes;
        now.tested.clear();
    }

    /// [`hold`](Self::hold), of which the channels `tested` (universe, channel
    /// from 0) are fixtures under test: above the strobe ceiling.
    pub fn hold_tested(&self, held: Vec<(u16, u16, u8)>, strobes: Vec<(u16, u16, u8)>, tested: Vec<(u16, u16)>) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        (now.bytes, now.strobes, now.tested) = (held, strobes, tested);
    }

    /// The rig's fixtures and the flashes a second each may make, whatever
    /// makes them, from the next frame offered; and its channels that step (a
    /// shutter, a wheel), never swept on the way back from blind.
    pub fn set_ceiling(&self, lamps: Vec<light_safety_engine::wire::Lamp>, ceiling: f32, steps: Vec<(u16, u16)>) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        if now.arriving {
            // A fixture the next song's rig has all of is counted there.
            let next: std::collections::BTreeSet<(u16, u16)> = lamps
                .iter()
                .flat_map(|lamp| lamp.channels().map(|channel| (lamp.universe, channel)))
                .collect();
            let was = std::mem::take(&mut now.lamps);
            now.leaving.extend(was);
            now.leaving.retain(|lamp| {
                let mut channels = lamp.channels().peekable();
                channels.peek().is_none() || !channels.all(|channel| next.contains(&(lamp.universe, channel)))
            });
            now.leaving_ceiling = now.leaving_ceiling.min(now.ceiling);
        }
        (now.lamps, now.ceiling, now.steps) = (lamps, ceiling, steps);
    }

    /// The channels the grand master scales, from the next frame: the rig
    /// changed under it. Those of a song on its way
    /// ([`arriving`](Self::arriving)) once it has landed: till then the lights
    /// going out are the last one's.
    pub fn set_intensities(&self, channels: Vec<(u16, u16)>) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        if now.arriving {
            if now.repatching {
                let new: Vec<_> = channels
                    .iter()
                    .filter(|channel| !now.intensities.contains(channel))
                    .copied()
                    .collect();
                now.intensities.extend(new);
            }
            now.next_intensities = Some(channels);
        } else {
            now.intensities = channels;
        }
    }

    /// The grand master at `level`, over the channels it scales already
    /// ([`set_intensities`](Self::set_intensities)).
    pub fn set_level(&self, level: f32) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).master = level.clamp(0.0, 1.0);
    }

    /// From the next frame, `channels` (universe, channel from 0: the
    /// rig's intensities) scaled by `level` on every frame the outlet
    /// publishes, before what's held; a level of 1 (or none) scales
    /// nothing.
    pub fn set_master(&self, level: f32, channels: Vec<(u16, u16)>) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        now.master = level.clamp(0.0, 1.0);
        now.intensities = channels;
    }

    /// The rig's moving heads, from the next frame offered ([`heads`]).
    pub fn set_heads(&self, heads: Vec<heads::Head>) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).heads = heads;
    }

    /// The rig's lights dark (universe, channel from 0, byte), all but those
    /// the safety rules keep lit in a panic, from the next frame.
    pub fn set_dark(&self, dark: Vec<(u16, u16, u8)>) {
        self.1.write().unwrap_or_else(PoisonError::into_inner).dark = dark;
    }

    /// Whether the safety rules' panic is on.
    #[must_use]
    pub fn panicked(&self) -> bool {
        self.1.read().unwrap_or_else(PoisonError::into_inner).panic
    }

    /// Whether a hold over the show has every light of `lights` dark.
    fn blacked_out(&self, lights: &Lights) -> bool {
        if !self.0.read().unwrap_or_else(PoisonError::into_inner).hands.over {
            return false;
        }
        let held = self.1.read().unwrap_or_else(PoisonError::into_inner);
        let dark = |(universe, channel, byte): &(u16, u16, u8)| {
            let sent = lights.universe(*universe).and_then(|levels| levels.get(usize::from(*channel)));
            sent.is_none_or(|sent| sent == byte)
        };
        !held.dark.is_empty() && held.dark.iter().all(dark)
    }

    /// The safety rules, from the next frame: `panic` lets nothing held
    /// through and has the show's lights dark ([`Source::set_dark`]), and with
    /// `strobes` off what's held has its strobe channels closed.
    pub fn set_safety(&self, panic: bool, strobes: bool) {
        let mut now = self.1.write().unwrap_or_else(PoisonError::into_inner);
        let panic = if std::mem::take(&mut now.song_coming) { now.panic } else { panic };
        now.panic = panic;
        now.no_strobes = !strobes;
        drop(now);
        let mut source = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut source.hands.panic, panic) != panic {
            source.tell_hands();
        }
    }
}

/// `from` brought `share` of the way to `to`, universe by universe (one
/// only in `from` goes to dark, one only in `to` comes up from dark).
fn between(from: &Lights, to: &Lights, share: f64) -> Lights {
    let mut mixed = *to;
    for number in from.numbers.iter().filter(|n| **n != 0) {
        if to.universe(*number).is_none() {
            mixed.hold(&[(*number, 0, 0)]);
        }
    }
    for (slot, number) in mixed.numbers.into_iter().enumerate().filter(|(_, n)| *n != 0) {
        let was = from.universe(number).copied().unwrap_or([0; CHANNELS]);
        let now = to.universe(number).copied().unwrap_or([0; CHANNELS]);
        for (channel, byte) in mixed.levels[slot].iter_mut().enumerate() {
            let (a, b) = (f64::from(was[channel]), f64::from(now[channel]));
            *byte = (a + (b - a) * share).round().clamp(0.0, 255.0) as u8;
        }
    }
    mixed
}

/// Offer `source`'s universes to `target` once (parked while blind): what
/// the forwarding thread does each tick, for a test to call by hand.
pub fn forward_once(source: &Source, target: &Target, at: f64) {
    let Some(out) = target.get() else { return };
    if !out.outputs().enabled {
        target.off(source, at);
    } else if let Some(lights) = target.kept(source, source.lights(), at) {
        out.send(lights.frame(at));
    }
}

/// The forwarding's period at `hz` offers a second (at most
/// [`dmx_out::MAX_HZ`]): a microsecond over `1/hz`, so rounding never puts
/// two offers closer than an output at `hz` takes.
#[must_use]
pub fn period(hz: f32) -> f64 {
    1.0 / f64::from(hz.clamp(1.0, dmx_out::MAX_HZ)) + 1e-6
}

/// The deadline after `due`, an offer made at `now`: a period on, or `now`
/// when that is already past by more than a period (the thread was held up).
#[must_use]
pub fn next_due(due: f64, now: f64, period: f64) -> f64 {
    let next = due + period;
    if now - next > period { now } else { next }
}

/// When an offer due at `due` and made at `now` goes out: at its deadline, or
/// `now` when that is more than a period past (the thread was held up). What
/// plays now goes out then: stamped long before, a flash in it would be
/// forgotten by the strobe ceiling before its time.
#[must_use]
pub fn stamp(due: f64, now: f64, period: f64) -> f64 {
    if now - due > period { now } else { due }
}

/// The thread that offers the outlet's universes to the output service.
/// Stops when dropped.
pub struct Forwarding {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Forwarding {
    /// Offer `source`'s universes to `target` `hz` times a second, at
    /// `clock`'s time: on deadlines a period apart, each offer stamped with
    /// its deadline. (Sleeping a period after each offer made it slower
    /// than `hz` by the time the offer and the wake-up took, about 34 a
    /// second for 40, and every few frames one never reached the wire;
    /// stamped with the time it woke, two offers could land closer than
    /// the output's `max_hz` allows and the second wait a period.) Fallen
    /// more than a period behind, it skips to now.
    #[must_use]
    pub fn start(source: Source, target: Target, clock: ClockRef, hz: f32) -> Forwarding {
        let stop = Arc::new(AtomicBool::new(false));
        let period = period(hz);
        let stopping = stop.clone();
        let thread = thread::Builder::new()
            .name("dmx forwarding".into())
            .spawn(move || {
                let mut due = clock.elapsed().0;
                while !stopping.load(Ordering::Relaxed) {
                    let now = clock.elapsed().0;
                    if now < due {
                        thread::park_timeout(Duration::from_secs_f64(due - now));
                        continue;
                    }
                    due = stamp(due, now, period);
                    forward_once(&source, &target, due);
                    due = next_due(due, now, period);
                }
            })
            .ok();
        Forwarding { stop, thread }
    }
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod master {
    use super::Lights;

    #[test]
    fn the_grand_master_scales_only_the_channels_it_names() {
        let mut lights = Lights::default();
        lights.hold(&[(1, 0, 200), (1, 1, 100)]);
        lights.scale(&[(1, 0), (7, 3)], 0.5);
        assert_eq!(
            (lights.universe(1).unwrap()[0], lights.universe(1).unwrap()[1]),
            (100, 100),
            "the dimmer halved, the pan as it was"
        );
    }
}

#[cfg(test)]
mod blind {
    use super::{BLIND_RETURN_SECONDS, Lights, Target};

    fn lit(byte: u8) -> Lights {
        let mut lights = Lights::default();
        lights.hold(&[(1, 0, byte), (1, 1, byte)]);
        lights
    }

    #[test]
    fn blind_parks_the_wire_and_live_comes_back_over_a_crossfade() {
        let target = Target::default();
        assert_eq!(target.wire(Some(lit(10)), 0.0, false), Some(lit(10)), "live by default");
        target.blind(Some(lit(200)));
        for (at, live) in [(1.0, 0), (2.0, 90), (3.0, 255)] {
            assert_eq!(target.wire(Some(lit(live)), at, false), Some(lit(200)), "parked whatever plays");
        }
        target.blind(Some(lit(5)));
        assert_eq!(target.blinded(), Some(lit(200)), "blind again keeps the first parked");
        assert_eq!(target.wire(Some(lit(100)), 4.0, true), Some(lit(100)), "a panic is never parked");
        target.blind(None);
        assert_eq!(target.blinded(), None);
        assert_eq!(
            target.wire(Some(lit(100)), 10.0, false),
            Some(lit(200)),
            "the return starts from the parked frame"
        );
        assert_eq!(
            target.wire(Some(lit(100)), 10.0 + BLIND_RETURN_SECONDS / 2.0, false),
            Some(lit(150)),
            "halfway"
        );
        assert_eq!(
            target.wire(Some(lit(100)), 10.0 + BLIND_RETURN_SECONDS, false),
            Some(lit(100)),
            "live again"
        );
        assert_eq!(target.wire(Some(lit(40)), 20.0, false), Some(lit(40)));
    }
}

#[cfg(test)]
mod tests;
