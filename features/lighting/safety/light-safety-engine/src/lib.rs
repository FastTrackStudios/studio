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
//! 2. **No strobes** (`strobe.enabled == false`): every shutter strobe
//!    channel (`Attribute::Strobe`) to 0.
//! 3. **Protected** fixtures: the dimmer held to `min_level..=max_level`.
//! 4. **Movement**: a head with limits is sent an aim it may have
//!    ([`movement`]), and is dark where its beam would light a keep-out zone
//!    on its way: above a protected level, which would hold it lit. While the
//!    outlet holds the frame of a stop it stays where that frame has it
//!    ([`SafetyState::hold`]).
//! 5. **The strobe ceiling**: a flash is the dimmer rising from below a
//!    quarter to half or more (`light_frames::flashing`'s hysteresis). When
//!    a fixture's next rise would make more than `max_hz` flashes (the
//!    show's or its venue's, whichever is lower: a paired venue's ceiling is
//!    laid over the show's own rule) in the last second, the dimmer holds its previous level for the frame (the
//!    flash is suppressed, or delayed until the second has room).
//!
//! A fixture the state wasn't made with isn't rate-limited (it has no
//! memory); in a panic its dimmer still goes to 0. Remake the state when
//! the rig or the protected list changes ([`SafetyState::new`]), and give
//! the new one what the old one remembers ([`SafetyState::carry_from`]), or
//! every edit would let a second's flashes through again.
//!
//! [`clamp_dimmer_bytes`] is the strobe rule (and panic) over encoded DMX
//! bytes, for proving it on recorded frames.

pub mod movement;

use fixture::{Attribute, ChanId};
use light_arena::Map;
use light_safety::{DMX_MAX_FLASH_HZ, SafetyRules};
use movement::{Darkens, Head, Mover};
use patch::Selection;

/// An intensity at or above this is lit: a flash is a rise to it.
pub const RISE: f32 = 0.5;
/// An intensity below this is dark again (the hysteresis).
pub const FALL: f32 = 0.25;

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
    lit: bool,
    level: f32,
    /// Its movement limits keep it dark this frame.
    dark: bool,
    /// When it last flashed, seconds on the state's clock (a ring).
    flashes: [f64; FLASH_MEMORY],
    next: usize,
}

impl Memory {
    const fn new(chan: ChanId, guard: Option<Guard>) -> Memory {
        Memory {
            chan,
            guard,
            lit: false,
            level: 0.0,
            dark: false,
            flashes: [f64::NEG_INFINITY; FLASH_MEMORY],
            next: 0,
        }
    }

    /// Flashes since `since` (exclusive).
    fn flashes_since(&self, since: f64) -> usize {
        self.flashes.iter().filter(|t| **t > since).count()
    }
}

/// The safety stage's memory, made on the control side with room for every
/// fixture; [`clamp`] never allocates.
#[derive(Debug, Clone, Default)]
pub struct SafetyState {
    /// Seconds of frames clamped.
    now: f64,
    /// By channel.
    fixtures: Vec<Memory>,
    /// The moving heads, by channel.
    movers: Vec<Mover>,
    /// The wire holds the frame of a stop: no head turns.
    held: bool,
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
            movers: Vec::new(),
            held: false,
        }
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

    /// A head is still on its way: its next frame isn't this one, though
    /// nothing asks for anything new.
    #[must_use]
    pub fn moving(&self) -> bool {
        self.movers.iter().any(|m| m.moving)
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
        self.now = older.now;
        self.held = older.held;
        for memory in &mut self.fixtures {
            let Some(old) = was(memory.chan).and_then(|chan| older.fixtures.binary_search_by_key(&chan, |m| m.chan).ok()) else {
                continue;
            };
            let Memory {
                chan: _,
                guard: _,
                lit,
                level,
                dark: _,
                flashes,
                next,
            } = &older.fixtures[old];
            (memory.lit, memory.level, memory.flashes, memory.next) = (*lit, *level, *flashes, *next);
        }
        for mover in &mut self.movers {
            let Some(old) = was(mover.chan).and_then(|chan| older.movers.binary_search_by_key(&chan, |m| m.chan).ok()) else {
                continue;
            };
            mover.carry_from(&older.movers[old]);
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
    /// Fixtures whose flash was held back this frame.
    pub strobe_limited: u32,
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
    /// Flashes before this time don't count.
    since: f64,
    allowed: usize,
    panic: bool,
}

impl Frame {
    fn advance(rules: &SafetyRules, state: &mut SafetyState, frame_seconds: f32) -> Frame {
        let step = f64::from(frame_seconds.max(0.0));
        state.now += step;
        // A second's frames back, as `light_frames::flashing` counts them:
        // a flash exactly a second ago is out (half a frame of slack for
        // the clock's rounding).
        let window = step.mul_add(-0.5, 1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a ceiling of 0 to 22 flashes, floored"
        )]
        let allowed = (rules.strobe.max_hz.min(rules.venue_ceiling_hz).max(0.0).floor() as usize).min(FLASH_MEMORY);
        Frame {
            now: state.now,
            since: state.now - window,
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
fn intensity(memory: &mut Memory, level: f32, frame: Frame) -> (f32, Outcome) {
    let mut outcome = Outcome::Passed;
    let mut out = level;
    if memory.dark || (frame.panic && !memory.guard.is_some_and(|g| g.survives_blackout)) {
        out = 0.0;
    } else {
        if let Some(guard) = memory.guard {
            out = out.clamp(guard.min_level, guard.max_level);
            if out != level {
                outcome = Outcome::Clamped;
            }
        }
        if !memory.lit && out >= RISE {
            if memory.flashes_since(frame.since) >= frame.allowed {
                // A protected range still holds over a held level.
                out = memory.guard.map_or(memory.level, |g| memory.level.clamp(g.min_level, g.max_level));
                outcome = Outcome::Limited;
            } else {
                memory.flashes[memory.next] = frame.now;
                memory.next = (memory.next + 1) % FLASH_MEMORY;
            }
        }
    }
    if out >= RISE {
        memory.lit = true;
    } else if out < FALL {
        memory.lit = false;
    }
    memory.level = out;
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
    let frame = Frame::advance(rules, state, frame_seconds);
    let mut reading = SafetyReading {
        panic: rules.panic,
        ..SafetyReading::default()
    };
    turn_heads(values, state, frame_seconds, &mut reading);
    for ((chan, attribute), value) in values.iter_mut() {
        match attribute {
            Attribute::Strobe => {
                if rules.panic || !rules.strobe.enabled {
                    *value = 0.0;
                }
            }
            Attribute::Dimmer => match state.find(*chan) {
                Some(memory) => {
                    let (out, outcome) = intensity(memory, *value, frame);
                    *value = out;
                    reading.strobe_limited += u32::from(outcome == Outcome::Limited);
                    reading.clamped += u32::from(outcome == Outcome::Clamped);
                }
                None if rules.panic => *value = 0.0,
                None => {}
            },
            Attribute::ColorAdd { .. } if rules.panic && !state.guard(*chan).is_some_and(|g| g.survives_blackout) => *value = 0.0,
            _ => {}
        }
    }
    if rules.panic {
        for memory in state.fixtures.iter_mut().filter(|m| !m.guard.is_some_and(|g| g.survives_blackout)) {
            let dimmer = (memory.chan, Attribute::Dimmer);
            if !values.contains_key(&dimmer) {
                // Remembered as dark, so lit again after the panic is a flash.
                let (dark, _) = intensity(memory, 0.0, frame);
                values.insert(dimmer, dark);
            }
        }
    }
    reading
}

/// The strobe ceiling and panic over encoded bytes: `dimmers` are the
/// offsets of dimmer channels in `levels`, and memory `i` of `state`
/// ([`SafetyState::for_channels`]) is `dimmers[i]`'s. Allocates nothing.
pub fn clamp_dimmer_bytes(
    levels: &mut [u8],
    dimmers: &[usize],
    rules: &SafetyRules,
    state: &mut SafetyState,
    frame_seconds: f32,
) -> SafetyReading {
    let frame = Frame::advance(rules, state, frame_seconds);
    let mut reading = SafetyReading {
        panic: rules.panic,
        ..SafetyReading::default()
    };
    for (memory, at) in state.fixtures.iter_mut().zip(dimmers) {
        let Some(byte) = levels.get_mut(*at) else { continue };
        let (out, outcome) = intensity(memory, f32::from(*byte) / 255.0, frame);
        // Held or passed levels are bytes already; a clamp rounds.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 1 scaled to a byte")]
        let out = (out * 255.0).round() as u8;
        *byte = out;
        reading.strobe_limited += u32::from(outcome == Outcome::Limited);
        reading.clamped += u32::from(outcome == Outcome::Clamped);
    }
    reading
}

#[cfg(test)]
mod tests;
