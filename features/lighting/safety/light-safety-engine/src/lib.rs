//! The safety stage: one frame's values clamped to the `light-safety`
//! rules, last, before they're encoded. Pure and allocation-free per frame:
//! its memory ([`SafetyState`]) is made once on the control side.
//!
//! **The rule, in order, per fixture:**
//! 1. **Panic** beats everything: every dimmer and every additive colour to
//!    0, every shutter strobe closed, except a protected fixture that
//!    `survives_blackout`, which is held to its range. A fixture with no
//!    dimmer of its own in the frame is given one at 0: its colour may come
//!    from an intent, solved after this stage and scaled by the dimmer.
//! 2. **No strobes** (`strobe.enabled == false`): every shutter
//!    (`Attribute::Strobe`) that isn't closed open, and the light flashes no more
//!    than [`NO_STROBES_HZ`] by its dimmer or colour either. **Under a
//!    ceiling** (below what DMX can flash) a shutter that strobes
//!    ([`SafetyState::with_shutters`]) is slowed to it where its type says how
//!    fast it goes. Where nobody says, it's held open and the dimmer strobes
//!    the light instead, as fast as was asked or the ceiling; with nothing to
//!    dim, it's open ([`strobe`]).
//! 3. **Protected** fixtures: the dimmer held to `min_level..=max_level`.
//! 4. **Movement**: a head with limits is sent an aim it may have
//!    ([`movement`]), and is dark where its beam would light a keep-out zone
//!    on its way: above a protected level, which would hold it lit. While the
//!    outlet holds the frame of a stop it stays where that frame has it
//!    ([`SafetyState::hold`]).
//! 5. **The strobe ceiling**: a flash is the light (the dimmer, times the
//!    colour's brightest channel) coming up by [`FLASH`] or more after it
//!    went down by as much, or from dark: what an eye sees as one, however
//!    low the master is. A fade up is one flash, however far it goes. When a
//!    fixture's next flash would make more than `max_hz` (the show's or its
//!    venue's, whichever is lower: a paired venue's ceiling is laid over the
//!    show's own rule) in the last second, its light holds its previous level
//!    for the frame, by its dimmer (the flash is suppressed, or delayed until
//!    the second has room). A shutter's flashes count too: it has what the
//!    light's own leave. The second is a little longer than one
//!    ([`SLACK_FRAMES`]), so that no second of what's sent has one too many.
//!
//! A frame worked out ahead and never shown is taken back
//! ([`SafetyState::showing`]), or every change to a playing show would run
//! the clock on: heads faster than their speed, more flashes than allowed.
//!
//! A fixture the state wasn't made with isn't rate-limited (it has no
//! memory); in a panic its dimmer still goes to 0. Remake the state when
//! the rig or the protected list changes ([`SafetyState::new`]), and give
//! the new one what the old one remembers ([`SafetyState::carry_from`]), or
//! every edit would let a second's flashes through again.
//!
//! [`clamp_light_bytes`] is the strobe rule (and panic) over encoded DMX
//! bytes: what a dimmer shared by several fixtures makes of them together.
//! What goes on after it (black out, bytes held on the wire, the grand
//! master) isn't counted.

pub mod movement;
pub mod strobe;

use fixture::{Attribute, ChanId, ColorChannel};
use light_arena::Map;
use light_safety::{DMX_MAX_FLASH_HZ, SafetyRules};
use movement::{Darkens, Head, Mover};
use patch::Selection;
use strobe::{Asked, Beat, Flashes, Shutter};

/// How far a light goes down and up again for an eye to see a flash: a tenth
/// of full, the photosensitivity guidance's (WCAG 2.3.1).
pub const FLASH: f32 = 0.1;

/// What counts as one here: a dimmer and a colour are each rounded to a byte
/// on the wire, and could make a flash of a hair less.
const COUNTED: f32 = FLASH - 2.0 / 255.0;

/// The most a fixture flashes a second with strobes off, or under a ceiling
/// below it: a hit still lands.
pub const NO_STROBES_HZ: usize = 1;

/// How much longer than a second flashes are counted over, frames: the wire's
/// frames don't leave evenly, and a flash that's a frame early would be one
/// too many in the second before it.
const SLACK_FRAMES: f64 = 1.5;

/// How many flash times a fixture remembers: more than any ceiling allows
/// in a second (`light_safety::DMX_MAX_FLASH_HZ`).
pub const FLASH_MEMORY: usize = 24;

const _: () = assert!(DMX_MAX_FLASH_HZ as usize <= FLASH_MEMORY);

/// A protected fixture's range, resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guard {
    pub min_level: f32,
    pub max_level: f32,
    pub survives_blackout: bool,
}

/// One fixture's memory: its recent flashes and the level it was last sent.
#[derive(Debug, Clone)]
struct Memory {
    chan: ChanId,
    guard: Option<Guard>,
    /// Which way its light last went, and how far.
    swing: Swing,
    level: f32,
    /// This frame's colour: its brightest channel, when it has any.
    colour: Option<f32>,
    /// The brightest of those besides red, green and blue: added over a colour
    /// that's solved after this stage.
    beside: f32,
    /// This frame closes its shutter: it gives no light.
    shut: bool,
    shutter: Shutter,
    /// What this frame asks of it, under a ceiling.
    asked: Asked,
    /// Its movement limits keep it dark this frame.
    dark: bool,
    /// Its light waits for the second to have room for it.
    waits: bool,
    /// Its light's flashes.
    flashes: Flashes,
    /// Its shutter's, while it strobes.
    turns: Flashes,
    /// How far its shutter is to its next, 0 to 1; `None`: it doesn't strobe.
    turn: Option<f64>,
}

impl Memory {
    const fn new(chan: ChanId, guard: Option<Guard>) -> Memory {
        Memory {
            chan,
            guard,
            swing: Swing::DARK,
            level: 0.0,
            colour: None,
            beside: 0.0,
            shut: false,
            shutter: Shutter {
                open: 0.0,
                speeds: Vec::new(),
                dims: false,
            },
            asked: Asked::Still,
            dark: false,
            waits: false,
            flashes: Flashes::NONE,
            turns: Flashes::NONE,
            turn: None,
        }
    }

    /// Flashes in the last second, its light's and its shutter's.
    fn flashed(&self, frame: Frame) -> usize {
        self.flashes.since(frame.since, frame.now) + self.turns.since(frame.turned_since, frame.now)
    }

    /// What its shutter is sent for the strobe it's asked for, once its light
    /// is settled: as fast as the light's own flashes leave room for, else
    /// open. `limited`: the light wants to flash and has no room.
    fn turn(&mut self, limited: bool, frame: Frame) -> f32 {
        let lights = self.flashes.since(frame.since, frame.now);
        let room = if limited { 0 } else { frame.allowed.saturating_sub(lights) };
        // Its next flash is seen, and has to fit too.
        let sent = self.shutter.under(self.asked, room).and_then(|(value, hz)| {
            let turned = self.turn.map_or(1.0, |was| f64::from(hz).mul_add(frame.seconds, was));
            let seen = turned >= 1.0 && self.level >= FLASH;
            (!seen || self.flashed(frame) < frame.allowed).then_some((value, turned, seen))
        });
        let Some((value, turned, seen)) = sent else {
            self.turn = None;
            return self.shutter.open;
        };
        if seen {
            self.turns.add(frame.now);
        }
        self.turn = Some(turned.fract());
        value
    }

    /// What a frame taken back leaves to go on from.
    const fn went(&self) -> Went {
        Went {
            swing: self.swing,
            level: self.level,
            flashes: self.flashes.next,
            turns: self.turns.next,
            turn: self.turn,
        }
    }
}

/// Which way a light last went: up to the most it has been since, or down to
/// the least.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Swing {
    Up { most: f32 },
    Down { least: f32 },
}

impl Swing {
    const DARK: Swing = Swing::Down { least: 0.0 };

    /// Whether `light` now would be a flash.
    fn flashes(self, light: f32) -> bool {
        matches!(self, Swing::Down { least } if light - least >= COUNTED)
    }

    /// Once the light is `light`.
    fn to(self, light: f32) -> Swing {
        match self {
            Swing::Down { least } if light - least >= COUNTED => Swing::Up { most: light },
            Swing::Down { least } => Swing::Down { least: least.min(light) },
            Swing::Up { most } if most - light >= COUNTED => Swing::Down { least: light },
            Swing::Up { most } => Swing::Up { most: most.max(light) },
        }
    }
}

impl Default for Swing {
    fn default() -> Swing {
        Swing::DARK
    }
}

/// Where a frame left a fixture.
#[derive(Debug, Clone, Copy, Default)]
struct Went {
    swing: Swing,
    level: f32,
    flashes: usize,
    turns: usize,
    turn: Option<f64>,
}

/// How many frames can be taken back: more than are ever worked out and not
/// yet shown (`show_cook::tick::POOL`).
const TAKEN_BACK: usize = 18;

/// What a frame left, to go on from when those after it are taken back.
#[derive(Debug, Clone, Default)]
struct After {
    /// The engine sample the frame shows; none: no frame.
    shows: Option<u64>,
    now: f64,
    beat: Beat,
    fixtures: Vec<Went>,
    /// Each head's aim, how long it's still unsure, and whether it moves.
    movers: Vec<(Option<movement::Aim>, f32, bool)>,
}

/// The safety stage's memory, made on the control side with room for every
/// fixture; [`clamp`] never allocates.
#[derive(Debug, Clone, Default)]
pub struct SafetyState {
    /// Seconds of frames clamped.
    now: f64,
    /// By channel.
    fixtures: Vec<Memory>,
    /// What lights strobed by their dimmers flash on.
    beat: Beat,
    /// The moving heads, by channel.
    movers: Vec<Mover>,
    /// The wire holds the frame of a stop: no head turns.
    held: bool,
    /// What the last frames left, a ring: the next goes at `next`. Empty
    /// without [`taking_back`](Self::taking_back).
    past: Vec<After>,
    next: usize,
}

impl SafetyState {
    /// Memory for `chans`, with `guards` for the protected ones (a channel
    /// guarded twice keeps the first).
    #[must_use]
    pub fn new(chans: impl IntoIterator<Item = ChanId>, guards: impl IntoIterator<Item = (ChanId, Guard)>) -> SafetyState {
        let mut fixtures: Vec<Memory> = chans.into_iter().map(|chan| Memory::new(chan, None)).collect();
        fixtures.sort_by_key(|m| m.chan);
        fixtures.dedup_by_key(|m| m.chan);
        for (chan, guard) in guards {
            match fixtures.binary_search_by_key(&chan, |m| m.chan) {
                Ok(i) => {
                    fixtures[i].guard.get_or_insert(guard);
                }
                Err(i) => fixtures.insert(i, Memory::new(chan, Some(guard))),
            }
        }
        SafetyState {
            now: 0.0,
            fixtures,
            beat: Beat::default(),
            movers: Vec::new(),
            held: false,
            past: Vec::new(),
            next: 0,
        }
    }

    /// The shutters of the rig. A fixture not named has one that's open at 0,
    /// nobody knows how fast, and no dimmer to strobe instead.
    #[must_use]
    pub fn with_shutters(mut self, shutters: impl IntoIterator<Item = (ChanId, Shutter)>) -> SafetyState {
        for (chan, shutter) in shutters {
            if let Some(memory) = self.find(chan) {
                memory.shutter = shutter;
            }
        }
        self
    }

    /// Room to take frames back ([`showing`](Self::showing)): said last.
    #[must_use]
    pub fn taking_back(mut self) -> SafetyState {
        self.past = vec![
            After {
                fixtures: vec![Went::default(); self.fixtures.len()],
                movers: vec![(None, 0.0, false); self.movers.len()],
                ..After::default()
            };
            TAKEN_BACK
        ];
        self.next = 0;
        self
    }

    /// The next frame clamped shows engine sample `shows`: every frame that
    /// shows it or later is taken back (it wasn't, or won't be, shown), and
    /// how long after the one before it is comes back, seconds: no more than
    /// `frame_seconds`, which it is when nobody knows. A longer time (nothing
    /// was asked for with the transport stopped) is over for the flashes all
    /// the same. Then [`showed`](Self::showed). Allocates nothing.
    pub fn showing(&mut self, shows: u64, rate: u32, frame_seconds: f32) -> f32 {
        let newest = |past: &[After], before: u64| {
            past.iter()
                .enumerate()
                .filter_map(|(i, after)| after.shows.map(|shows| (shows, i)))
                .filter(|(shows, _)| *shows < before)
                .max()
        };
        let Some((_, last)) = newest(&self.past, u64::MAX) else {
            return frame_seconds;
        };
        let Some((was, at)) = newest(&self.past, shows) else {
            // The engine's clock began again: on from here.
            for after in &mut self.past {
                after.shows = None;
            }
            return frame_seconds;
        };
        if at != last {
            let SafetyState {
                now,
                beat,
                fixtures,
                movers,
                held,
                past,
                ..
            } = self;
            for after in past.iter_mut().filter(|after| after.shows.is_some_and(|s| s >= shows)) {
                after.shows = None;
            }
            let after = &past[at];
            (*now, *beat) = (after.now, after.beat);
            for (memory, was) in fixtures.iter_mut().zip(&after.fixtures) {
                (memory.swing, memory.level, memory.turn) = (was.swing, was.level, was.turn);
                memory.flashes.back_to(was.flashes, *now);
                memory.turns.back_to(was.turns, *now);
            }
            // Held, a head is where the wire has it.
            for (mover, was) in movers.iter_mut().zip(&after.movers).filter(|_| !*held) {
                (mover.sent, mover.unsure, mover.moving) = *was;
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "samples between two frames")]
        let since = (shows - was) as f64 / f64::from(rate.max(1));
        let step = f64::from(frame_seconds);
        self.now += (since - step).max(0.0);
        #[expect(clippy::cast_possible_truncation, reason = "at most a frame's")]
        let since = since.min(step) as f32;
        since
    }

    /// The frame just clamped shows engine sample `shows`. Allocates nothing.
    pub fn showed(&mut self, shows: u64) {
        let Some(after) = self.past.get_mut(self.next) else { return };
        (after.shows, after.now, after.beat) = (Some(shows), self.now, self.beat);
        for (was, memory) in after.fixtures.iter_mut().zip(&self.fixtures) {
            *was = memory.went();
        }
        for (was, mover) in after.movers.iter_mut().zip(&self.movers) {
            *was = (mover.sent, mover.unsure, mover.moving);
        }
        self.next = (self.next + 1) % self.past.len();
    }

    /// The rig's moving `heads`, held to `rules`' movement limits, each
    /// limit's target resolved by `resolve` (as [`for_rules`](Self::for_rules)
    /// does). A fixture that isn't one of them isn't limited.
    #[must_use]
    pub fn with_movement(
        mut self,
        rules: &SafetyRules,
        heads: impl IntoIterator<Item = (ChanId, Head)>,
        mut resolve: impl FnMut(&Selection) -> Vec<ChanId>,
    ) -> SafetyState {
        self.movers = heads.into_iter().map(|(chan, head)| Mover::new(chan, head)).collect();
        self.movers.sort_by_key(|m| m.chan);
        self.movers.dedup_by_key(|m| m.chan);
        for limit in &rules.movement {
            for chan in resolve(&limit.target) {
                let Ok(at) = self.movers.binary_search_by_key(&chan, |m| m.chan) else {
                    continue;
                };
                self.movers[at].hold_to(limit);
                if let Err(at) = self.fixtures.binary_search_by_key(&chan, |m| m.chan) {
                    self.fixtures.insert(at, Memory::new(chan, None));
                }
            }
        }
        self
    }

    /// The heads a movement limit names.
    pub fn limited(&self) -> impl Iterator<Item = ChanId> {
        self.movers.iter().filter(|m| m.limited).map(|m| m.chan)
    }

    /// A head is still on its way, a strobe is slowed or a light waits to come
    /// up: the next frame isn't this one, though nothing asks for anything new.
    #[must_use]
    pub fn moving(&self) -> bool {
        self.beat.at.is_some() || self.movers.iter().any(|m| m.moving) || self.fixtures.iter().any(|m| m.waits || m.turn.is_some())
    }

    /// Whether `chan`'s movement limits kept it dark in the last frame.
    #[must_use]
    pub fn is_dark(&self, chan: ChanId) -> bool {
        self.fixtures
            .binary_search_by_key(&chan, |m| m.chan)
            .is_ok_and(|i| self.fixtures[i].dark)
    }

    /// Memory for the rig's `chans`, its protected fixtures resolved by
    /// `resolve` (`light_patch::selection::resolve` against the venue).
    #[must_use]
    pub fn for_rules(
        rules: &SafetyRules,
        chans: impl IntoIterator<Item = ChanId>,
        mut resolve: impl FnMut(&Selection) -> Vec<ChanId>,
    ) -> SafetyState {
        let guards: Vec<(ChanId, Guard)> = rules
            .protected
            .iter()
            .flat_map(|p| {
                let guard = Guard {
                    min_level: p.min_level,
                    max_level: p.max_level,
                    survives_blackout: p.survives_blackout,
                };
                resolve(&p.target).into_iter().map(move |chan| (chan, guard))
            })
            .collect();
        SafetyState::new(chans, guards)
    }

    /// Memory for `count` channels by index, `0..count`: what
    /// [`clamp_dimmer_bytes`] takes.
    #[must_use]
    pub fn for_channels(count: usize) -> SafetyState {
        SafetyState::new((0..count).map(|i| ChanId::try_from(i).unwrap_or(ChanId::MAX)), [])
    }

    /// The wire holds the frame clamped `ago` frames before the last (0: the
    /// last; `None`: nobody knows which) until [`release`](Self::release):
    /// every head is where that frame has it, and one with limits is sent
    /// nowhere else, so it goes on from there. Held already: nothing changes.
    /// Allocates nothing.
    pub fn hold(&mut self, ago: Option<usize>) {
        if std::mem::replace(&mut self.held, true) {
            return;
        }
        if let Some(ago) = ago {
            for mover in &mut self.movers {
                mover.back_to(ago);
            }
        }
    }

    /// The wire follows the frames again.
    pub fn release(&mut self) {
        self.held = false;
    }

    /// Remember what `older` (which this replaces) does: its clock, each
    /// fixture's flashes and level, and where each head was sent. `was` is
    /// what a channel here was there. The guards and limits stay this one's,
    /// and so does what they keep dark. Allocates nothing.
    pub fn carry_from(&mut self, older: &SafetyState, was: impl Fn(ChanId) -> Option<ChanId>) {
        (self.now, self.beat) = (older.now, older.beat);
        self.held = older.held;
        let taken = self.past.len() == older.past.len();
        if taken {
            self.next = older.next;
        }
        for (after, old) in self.past.iter_mut().zip(&older.past).filter(|_| taken) {
            (after.shows, after.now, after.beat) = (old.shows, old.now, old.beat);
        }
        for (i, memory) in self.fixtures.iter_mut().enumerate() {
            let Some(old) = was(memory.chan).and_then(|chan| older.fixtures.binary_search_by_key(&chan, |m| m.chan).ok()) else {
                continue;
            };
            let Memory {
                chan: _,
                guard: _,
                swing,
                level,
                colour: _,
                beside: _,
                shut: _,
                shutter: _,
                asked: _,
                dark: _,
                waits: _,
                flashes,
                turns,
                turn,
            } = &older.fixtures[old];
            (memory.swing, memory.level, memory.turn) = (*swing, *level, *turn);
            memory.flashes.clone_from(flashes);
            memory.turns.clone_from(turns);
            for (after, was) in self.past.iter_mut().zip(&older.past).filter(|_| taken) {
                after.fixtures[i] = was.fixtures[old];
            }
        }
        for (i, mover) in self.movers.iter_mut().enumerate() {
            let Some(old) = was(mover.chan).and_then(|chan| older.movers.binary_search_by_key(&chan, |m| m.chan).ok()) else {
                continue;
            };
            mover.carry_from(&older.movers[old]);
            for (after, was) in self.past.iter_mut().zip(&older.past).filter(|_| taken) {
                after.movers[i] = was.movers[old];
            }
        }
    }

    fn find(&mut self, chan: ChanId) -> Option<&mut Memory> {
        let i = self.fixtures.binary_search_by_key(&chan, |m| m.chan).ok()?;
        self.fixtures.get_mut(i)
    }

    fn guard(&self, chan: ChanId) -> Option<Guard> {
        let i = self.fixtures.binary_search_by_key(&chan, |m| m.chan).ok()?;
        self.fixtures[i].guard
    }
}

/// What a frame's clamp did: for a status strip and telemetry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SafetyReading {
    /// Fixtures whose flash was held back this frame, or strobe slowed.
    pub strobe_limited: u32,
    /// Flashes a second a strobe that asked for more was slowed to this
    /// frame; 0: held open. `None`: none was.
    pub slowed_to: Option<u32>,
    /// Fixtures a protected range moved this frame.
    pub clamped: u32,
    /// Heads asked for an aim they may not have, sent the nearest they may.
    pub stopped: u32,
    /// Heads kept dark: on their way through a keep-out zone, or with no aim
    /// they may have.
    pub darkened: u32,
    /// Heads that should be dark and can't be: no dimmer, and no shutter
    /// known to close.
    pub lit: u32,
    pub panic: bool,
}

/// What the strobe rule needs of the rules and the clock, for one frame.
#[derive(Clone, Copy)]
struct Frame {
    now: f64,
    /// A light's flashes before this time don't count.
    since: f64,
    /// Nor a shutter's before this: it times its own, evenly.
    turned_since: f64,
    /// Since the last frame.
    seconds: f64,
    allowed: usize,
    panic: bool,
}

impl Frame {
    fn advance(rules: &SafetyRules, state: &mut SafetyState, frame_seconds: f32) -> Frame {
        let step = f64::from(frame_seconds.max(0.0));
        state.now += step;
        // A shutter's flash exactly a second ago is out (half a frame for the
        // clock's rounding).
        let turned = step.mul_add(-0.5, 1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a ceiling of 0 to 22 flashes, floored"
        )]
        let ceiling = (rules.strobe.max_hz.min(rules.venue_ceiling_hz).max(0.0).floor() as usize).min(FLASH_MEMORY);
        // Under one a second no light could ever come up.
        let ceiling = ceiling.max(NO_STROBES_HZ);
        let allowed = if rules.strobe.enabled { ceiling } else { NO_STROBES_HZ };
        // At what DMX can carry there's no ceiling to keep: a second is one.
        let window = if allowed < DMX_MAX_FLASH_HZ as usize {
            step.mul_add(SLACK_FRAMES, 1.0)
        } else {
            turned
        };
        Frame {
            now: state.now,
            since: state.now - window,
            turned_since: state.now - turned,
            seconds: step,
            allowed,
            panic: rules.panic,
        }
    }
}

/// What the rule did to one intensity.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Passed,
    Limited,
    Clamped,
}

/// One fixture's intensity through panic, its guard and the strobe ceiling.
/// What flashes is its light: `level` in its colour.
fn intensity(memory: &mut Memory, level: f32, frame: Frame) -> (f32, Outcome) {
    let mut outcome = Outcome::Passed;
    // What was asked for is a sum (a stutter's drop-out, a hit over a light
    // that's full): its light is what it can be.
    let level = level.clamp(0.0, 1.0);
    let mut out = level;
    let colour = memory.colour.unwrap_or(1.0).clamp(0.0, 1.0);
    if memory.dark || (frame.panic && !memory.guard.is_some_and(|g| g.survives_blackout)) {
        out = 0.0;
    } else {
        if let Some(guard) = memory.guard {
            out = out.clamp(guard.min_level, guard.max_level);
            if out != level {
                outcome = Outcome::Clamped;
            }
        }
        if memory.swing.flashes(out * colour) {
            if memory.flashed(frame) >= frame.allowed {
                // The light it had, in this colour. A protected range still
                // holds over a held level.
                out = out.min(memory.level / colour);
                out = memory.guard.map_or(out, |g| out.clamp(g.min_level, g.max_level));
                outcome = Outcome::Limited;
            } else {
                memory.flashes.add(frame.now);
            }
        }
    }
    let light = out * colour;
    memory.swing = memory.swing.to(light);
    memory.level = light;
    (out, outcome)
}

/// Every head with limits sent where it may point.
fn turn_heads(values: &mut Map<'_, (ChanId, Attribute), f32>, state: &mut SafetyState, seconds: f32, reading: &mut SafetyReading) {
    let SafetyState {
        movers, fixtures, held, ..
    } = state;
    for mover in movers {
        let (pan, tilt) = ((mover.chan, Attribute::Pan), (mover.chan, Attribute::Tilt));
        let asked = (values.get(&pan).copied().unwrap_or(0.0), values.get(&tilt).copied().unwrap_or(0.0));
        let turned = mover.turn(asked, seconds, *held);
        if !mover.limited {
            continue;
        }
        for (key, deg) in [(pan, turned.aim.0), (tilt, turned.aim.1)] {
            if let Some(value) = values.get_mut(&key) {
                *value = deg;
            }
        }
        reading.stopped += u32::from(turned.stopped);
        reading.darkened += u32::from(turned.dark);
        reading.lit += u32::from(turned.lit);
        if let Ok(i) = fixtures.binary_search_by_key(&mover.chan, |m| m.chan) {
            fixtures[i].dark = turned.dark;
        }
        // Dark, with no dimmer in the frame: given one, as in a panic.
        let dimmer = (mover.chan, Attribute::Dimmer);
        if turned.dark && !values.contains_key(&dimmer) {
            values.insert(dimmer, 0.0);
        }
        if turned.dark && mover.darkens() == Darkens::ByShutter {
            values.insert((mover.chan, Attribute::Strobe), 0.0);
        }
    }
}

/// Clamp one frame's values (by fixture and attribute, 0 to 1) to `rules`,
/// `frame_seconds` after the last frame. Allocates nothing but room in
/// `values` for the dimmers a dark fixture is given (a frame's arena).
pub fn clamp(
    values: &mut Map<'_, (ChanId, Attribute), f32>,
    rules: &SafetyRules,
    state: &mut SafetyState,
    frame_seconds: f32,
) -> SafetyReading {
    clamp_colours(values, |_| None, rules, state, frame_seconds)
}

/// [`clamp`], where a fixture's colour may be solved after it: `colour` says
/// how bright a colour's brightest channel is asked for (0 to 1), in place of
/// the values its emitters have; white and the like are light over it.
pub fn clamp_colours(
    values: &mut Map<'_, (ChanId, Attribute), f32>,
    colour: impl Fn(ChanId) -> Option<f32>,
    rules: &SafetyRules,
    state: &mut SafetyState,
    frame_seconds: f32,
) -> SafetyReading {
    let frame = Frame::advance(rules, state, frame_seconds);
    let mut reading = SafetyReading {
        panic: rules.panic,
        ..SafetyReading::default()
    };
    let ceiling = rules.strobe.max_hz.min(rules.venue_ceiling_hz) < DMX_MAX_FLASH_HZ;
    turn_heads(values, state, frame_seconds, &mut reading);
    for memory in &mut state.fixtures {
        (memory.colour, memory.beside, memory.shut, memory.asked) = (None, 0.0, false, Asked::Still);
    }
    for ((chan, attribute), value) in values.iter_mut() {
        match attribute {
            Attribute::Strobe => {
                let memory = state.find(*chan);
                if rules.panic {
                    *value = 0.0;
                } else if let Some(memory) = memory {
                    let asked = memory.shutter.asked(*value);
                    memory.shut = *value == 0.0 && memory.shutter.open > 0.0;
                    if ceiling && rules.strobe.enabled {
                        memory.asked = asked;
                    } else if !rules.strobe.enabled && asked != Asked::Still {
                        *value = memory.shutter.open;
                    }
                } else if ceiling || !rules.strobe.enabled {
                    *value = 0.0;
                }
            }
            Attribute::Dimmer if rules.panic && state.find(*chan).is_none() => *value = 0.0,
            Attribute::ColorAdd { channel } => {
                if let Some(memory) = state.find(*chan) {
                    memory.colour = Some(memory.colour.unwrap_or(0.0).max(*value));
                    if !matches!(channel, ColorChannel::Red | ColorChannel::Green | ColorChannel::Blue) {
                        memory.beside = memory.beside.max(*value);
                    }
                }
                if rules.panic && !state.guard(*chan).is_some_and(|g| g.survives_blackout) {
                    *value = 0.0;
                }
            }
            _ => {}
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "a few flashes a second")]
    let most = frame.allowed as f32;
    // As fast as the light's own count lets every one of them through.
    #[expect(clippy::cast_possible_truncation, reason = "about a second")]
    let beat_most = most / (frame.now - frame.since) as f32;
    // Strobed by the dimmer: a shutter that can't be told to go this slow.
    let by_dimmer = |memory: &Memory| match memory.asked {
        Asked::Strobe { hz, .. } if memory.shutter.under(memory.asked, frame.allowed).is_none() => Some(hz.min(beat_most)),
        _ => None,
    };
    let dimmed = state.fixtures.iter().filter(|memory| memory.shutter.dims).filter_map(by_dimmer);
    state.beat.go_on(dimmed.fold(0.0, f32::max), frame_seconds);
    let beat = state.beat;
    for memory in &mut state.fixtures {
        if let Some(asked) = colour(memory.chan) {
            memory.colour = Some(asked + memory.beside);
        }
        if memory.shut {
            memory.colour = Some(0.0);
        }
        let dimmer = (memory.chan, Attribute::Dimmer);
        let asked = values.get(&dimmer).copied();
        // With no dimmer its colour is its light; one with neither has none
        // to hold, and is only made dark.
        let blacked = rules.panic && !memory.guard.is_some_and(|g| g.survives_blackout);
        let lit = asked.is_some() || memory.colour.is_some() || blacked;
        let mut outcome = Outcome::Passed;
        if lit {
            let mut level = asked.unwrap_or(1.0);
            if memory.shutter.dims && by_dimmer(memory).is_some_and(|hz| !beat.lit(hz)) {
                level = 0.0;
            }
            let out;
            (out, outcome) = intensity(memory, level, frame);
            // Given a dimmer when it isn't left as it is.
            #[expect(clippy::float_cmp, reason = "passed through untouched")]
            if asked.is_some() || out != 1.0 {
                values.insert(dimmer, out);
            }
        }
        reading.clamped += u32::from(outcome == Outcome::Clamped);
        let mut limited = outcome == Outcome::Limited;
        memory.waits = limited;
        if memory.asked == Asked::Still {
            memory.turn = None;
        } else {
            values.insert((memory.chan, Attribute::Strobe), memory.turn(limited, frame));
            if let Asked::Strobe { hz, .. } = memory.asked
                && (hz > most || (by_dimmer(memory).is_some() && !memory.shutter.dims))
            {
                limited = true;
                let made = memory.shutter.dims || by_dimmer(memory).is_none();
                #[expect(clippy::cast_possible_truncation, reason = "at most FLASH_MEMORY")]
                let to = if made { frame.allowed as u32 } else { 0 };
                reading.slowed_to = reading.slowed_to.max(Some(to));
            }
        }
        reading.strobe_limited += u32::from(limited);
    }
    reading
}

/// [`clamp_light_bytes`] of dimmers with nothing under them.
pub fn clamp_dimmer_bytes(
    levels: &mut [u8],
    dimmers: &[usize],
    rules: &SafetyRules,
    state: &mut SafetyState,
    frame_seconds: f32,
) -> SafetyReading {
    clamp_light_bytes(levels, dimmers.iter().map(|at| (*at, [].as_slice())), rules, state, frame_seconds)
}

/// The strobe ceiling and panic over encoded bytes: `lights` are the offsets
/// in `levels` of each dimmer channel and of the emitters of every lamp it
/// dims (what flashes is the brightest of them, dimmed; of none, the dimmer),
/// and memory `i` of `state` ([`SafetyState::for_channels`]) is the `i`th's.
/// Allocates nothing.
pub fn clamp_light_bytes<'a>(
    levels: &mut [u8],
    lights: impl IntoIterator<Item = (usize, &'a [Vec<usize>])>,
    rules: &SafetyRules,
    state: &mut SafetyState,
    frame_seconds: f32,
) -> SafetyReading {
    let frame = Frame::advance(rules, state, frame_seconds);
    let mut reading = SafetyReading {
        panic: rules.panic,
        ..SafetyReading::default()
    };
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 1 scaled to a byte")]
    let byte = |value: f32| (value * 255.0).round() as u8;
    let brightest = |levels: &[u8], lamp: &[usize]| {
        lamp.iter()
            .filter_map(|at| levels.get(*at))
            .max()
            .map(|byte| f32::from(*byte) / 255.0)
    };
    for (memory, (at, lamps)) in state.fixtures.iter_mut().zip(lights) {
        memory.colour = lamps.iter().filter_map(|lamp| brightest(levels, lamp)).reduce(f32::max);
        let Some(dimmer) = levels.get(at).map(|byte| f32::from(*byte) / 255.0) else {
            continue;
        };
        let (out, outcome) = intensity(memory, dimmer, frame);
        memory.waits = outcome == Outcome::Limited;
        if memory.waits && lamps.len() > 1 {
            // Several lamps on one dimmer: those brighter than the light they
            // may give together come down to it, and the others stay.
            for lamp in lamps {
                let light = dimmer * brightest(levels, lamp).unwrap_or(0.0);
                let down = memory.level / light.max(memory.level).max(f32::EPSILON);
                for at in lamp {
                    if let Some(level) = levels.get_mut(*at) {
                        *level = byte(f32::from(*level) / 255.0 * down);
                    }
                }
            }
        } else {
            // Held or passed levels are bytes already; a clamp rounds.
            levels[at] = byte(out);
        }
        reading.strobe_limited += u32::from(outcome == Outcome::Limited);
        reading.clamped += u32::from(outcome == Outcome::Clamped);
    }
    reading
}

#[cfg(test)]
mod tests;
