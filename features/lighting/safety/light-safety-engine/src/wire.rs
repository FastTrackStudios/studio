//! The strobe ceiling once more, on the bytes as they go out.
//!
//! What a show makes is under the ceiling already ([`crate::clamp_colours`]).
//! After it come a stop and what hands put over one, a panic and its release,
//! the grand master, a frozen stage and blind: each changes the light from
//! one frame to the next, and pressed again and again it's a strobe. So the
//! same rule, by the same code, is the last thing done to a frame
//! ([`Wire::clamp`]): each fixture's light is read back from its bytes, and a
//! flash too many is held back in them. A show's own frames, under the
//! ceiling, come through as they are.
//!
//! A show's rule counts a flash from under a quarter to half and over. Here
//! every pulse of a tenth or more counts ([`SWING`]), and each dimmer's and
//! emitter's own: a dim flicker is a strobe too, and so is red swapped with
//! blue, or white over a steady blue, where the brightest channel is still.
//!
//! Its memory belongs to whoever sends, so it outlives the show, the song and
//! the rig.

use crate::strobe::Shutter;
use crate::{Frame, SafetyState, clamp_colours};
use fixture::{Attribute, ChanId};
use light_arena::Alloc;
use light_safety::{DMX_MAX_FLASH_HZ, SafetyRules};

/// A change of light, up or down, that's half of a flash: a tenth of full
/// (WCAG 2.3.1, "three flashes or below threshold").
pub const SWING: f32 = 0.1;
/// Light that's never under this isn't flashing (the same rule).
const NEVER_DARK: f32 = 0.8;
/// With no flash allowed at all, how fast light still comes up, full a second.
const CREEP: f32 = 0.1;

/// One universe's bytes.
pub type Universe = [u8; 512];

/// A channel that's light: a dimmer's, or an emitter's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    /// From 0.
    pub channel: u16,
    /// The bytes it's dark and full at.
    pub dark: u8,
    pub full: u8,
}

impl Level {
    fn share(self, levels: &Universe) -> f32 {
        let byte = levels.get(usize::from(self.channel)).copied().unwrap_or(self.dark);
        let (dark, full) = (f32::from(self.dark), f32::from(self.full));
        if self.dark == self.full {
            return 0.0;
        }
        ((f32::from(byte) - dark) / (full - dark)).clamp(0.0, 1.0)
    }

    fn put(self, levels: &mut Universe, share: f32) {
        let (dark, full) = (f32::from(self.dark), f32::from(self.full));
        if let Some(byte) = levels.get_mut(usize::from(self.channel)) {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte between two bytes")]
            let at = (full - dark).mul_add(share.clamp(0.0, 1.0), dark).round() as u8;
            *byte = at;
        }
    }
}

/// A fixture's strobe channel, its [`Shutter`]'s values the bytes over 255.
#[derive(Debug, Clone, PartialEq)]
pub struct Strobe {
    /// From 0; each is sent the same.
    pub channels: Vec<u16>,
    /// The byte that closes it (or that asks for no strobe).
    pub closed: u8,
    pub shutter: Shutter,
}

impl Strobe {
    fn value(&self, byte: u8) -> f32 {
        if byte == self.closed && byte != byte_of(self.shutter.open) {
            return 0.0;
        }
        f32::from(byte) / 255.0
    }

    fn put(&self, levels: &mut Universe, byte: u8) {
        for channel in &self.channels {
            if let Some(at) = levels.get_mut(usize::from(*channel)) {
                *at = byte;
            }
        }
    }
}

/// A fixture at one of its addresses, all of its lamps together (they may
/// flash as one), or one of its lamps.
#[derive(Debug, Clone, PartialEq)]
pub struct Lamp {
    pub universe: u16,
    pub dimmers: Vec<Level>,
    pub emitters: Vec<Level>,
    pub strobe: Option<Strobe>,
    /// Never below this, whatever's asked (house lights): with no flash
    /// allowed at all it still comes on.
    pub least: f32,
    /// Its channels nobody can say the light of (a macro, a program, sound to
    /// light), from 0, and the byte each rests at: left there under a ceiling.
    pub rests: Vec<(u16, u8)>,
}

/// One light's pulses: whether it has come up by a [`SWING`] since it went
/// down by one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Pulse {
    /// The most since it came up, or the least since it went down.
    turned: f32,
    up: bool,
}

impl Pulse {
    /// `light` now would be a flash.
    fn flashes(self, light: f32) -> bool {
        !self.up && self.turned < NEVER_DARK && light - self.turned >= SWING
    }

    fn goes_to(&mut self, light: f32) {
        if self.flashes(light) || (self.up && self.turned - light >= SWING) {
            *self = Pulse {
                turned: light,
                up: !self.up,
            };
        } else if self.up {
            self.turned = self.turned.max(light);
        } else if light < self.turned - CREEP / 10.0 {
            // A byte's rounding under where it crept to isn't darker.
            self.turned = light;
        }
    }
}

/// What a lamp's light last did.
#[derive(Debug, Clone, Default)]
struct Shown {
    /// Each emitter's and each dimmer's.
    pulses: Vec<Pulse>,
    /// The bytes its dimmers and emitters were sent.
    bytes: Vec<u8>,
    /// Another lamp has one of its channels (it's one of a bar's, or the bar).
    shared: bool,
}

impl Lamp {
    /// Its light by each emitter, under its dimmers, then by each dimmer, in
    /// its colour.
    fn lights<'a>(&'a self, sent: &'a Universe) -> impl Iterator<Item = f32> + 'a {
        let dimmer = brightest(&self.dimmers, sent).unwrap_or(1.0);
        let colour = brightest(&self.emitters, sent).unwrap_or(1.0);
        let emitters = self.emitters.iter().map(move |level| level.share(sent) * dimmer);
        emitters.chain(self.dimmers.iter().map(move |level| level.share(sent) * colour))
    }

    fn light_channels(&self) -> impl Iterator<Item = u16> {
        self.dimmers.iter().chain(&self.emitters).map(|level| level.channel)
    }

    fn channels(&self) -> impl Iterator<Item = u16> {
        let strobe = self.strobe.iter().flat_map(|strobe| strobe.channels.iter().copied());
        self.dimmers.iter().chain(&self.emitters).map(|level| level.channel).chain(strobe)
    }

    /// The same fixture, as far as its bytes say.
    fn is(&self, other: &Lamp) -> bool {
        self.universe == other.universe && self.channels().eq(other.channels())
    }

    /// Its light brought to `share` of what `levels` has.
    fn scale(&self, levels: &mut Universe, share: f32) {
        let light = if self.dimmers.is_empty() { &self.emitters } else { &self.dimmers };
        for level in light {
            level.put(levels, level.share(levels) * share);
        }
        if let Some(strobe) = self.strobe.as_ref().filter(|_| light.is_empty() && share < crate::RISE) {
            strobe.put(levels, strobe.closed);
        }
    }
}

/// The rig's fixtures, and what each last did on the wire.
#[derive(Debug, Clone, Default)]
pub struct Wire {
    lamps: Vec<Lamp>,
    /// By lamp.
    shown: Vec<Shown>,
    state: SafetyState,
    rules: SafetyRules,
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 1 as a byte")]
fn byte_of(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn index(i: usize) -> ChanId {
    ChanId::try_from(i).unwrap_or(ChanId::MAX)
}

fn brightest(levels: &[Level], sent: &Universe) -> Option<f32> {
    levels.iter().map(|level| level.share(sent)).reduce(f32::max)
}

impl Wire {
    /// The rig from the next frame, under `ceiling` flashes a second. A
    /// fixture there was before goes on from what it did.
    pub fn set(&mut self, lamps: &[Lamp], ceiling: f32) {
        self.rules.venue_ceiling_hz = ceiling;
        if self.lamps == lamps {
            return;
        }
        let shutters = lamps
            .iter()
            .enumerate()
            .filter_map(|(i, lamp)| Some((index(i), lamp.strobe.as_ref()?.shutter.clone())));
        let mut state = SafetyState::for_channels(lamps.len()).with_shutters(shutters);
        // The same fixture; else (its mode or its address changed) one that
        // had one of its channels: it has flashed as often.
        let was = |lamp: &Lamp| {
            let same = self.lamps.iter().position(|was| was.is(lamp));
            same.or_else(|| {
                let on = |was: &Lamp| was.universe == lamp.universe && was.channels().any(|at| lamp.channels().any(|its| its == at));
                self.lamps.iter().position(on)
            })
        };
        let before: Vec<Option<usize>> = lamps.iter().map(was).collect();
        state.carry_from(&self.state, |chan| before.get(usize::try_from(chan).ok()?).copied().flatten().map(index));
        let shown = |(i, lamp): (usize, &Lamp)| {
            let same = before[i].filter(|was| self.lamps[*was].is(lamp));
            let mut shown = same.and_then(|was| self.shown.get(was).cloned()).unwrap_or_default();
            let others = lamps.iter().enumerate().filter(|(other, _)| *other != i).map(|(_, other)| other);
            shown.shared = others
                .filter(|other| other.universe == lamp.universe)
                .any(|other| other.light_channels().any(|at| lamp.light_channels().any(|its| its == at)));
            shown.pulses.resize(lamp.light_channels().count(), Pulse::default());
            shown
        };
        self.shown = lamps.iter().enumerate().map(shown).collect();
        self.state = state;
        self.lamps = lamps.to_vec();
    }

    /// The frame about to go out, `seconds` after the one before it: its
    /// universes by `numbers` (0: none) in `levels`. A fixture with a channel
    /// in `tested` (universe, channel from 0) is left as it is.
    pub fn clamp(&mut self, numbers: &[u16], levels: &mut [Universe], tested: &[(u16, u16)], seconds: f32) {
        let slot = |lamp: &Lamp| {
            numbers
                .iter()
                .position(|n| *n == lamp.universe && *n != 0)
                .filter(|slot| *slot < levels.len())
        };
        let slots: Vec<Option<usize>> = self.lamps.iter().map(slot).collect();
        let mut values = Alloc::Global.map();
        let mut colours = vec![None; self.lamps.len()];
        for ((i, lamp), slot) in self.lamps.iter().enumerate().zip(&slots) {
            // A universe not sent is dark.
            let sent = slot.map_or(&[0; 512], |slot| &levels[slot]);
            if let Some(dimmer) = brightest(&lamp.dimmers, sent) {
                values.insert((index(i), Attribute::Dimmer), if slot.is_some() { dimmer } else { 0.0 });
            }
            colours[i] = brightest(&lamp.emitters, sent).or(lamp.dimmers.is_empty().then_some(1.0));
            if let Some(strobe) = &lamp.strobe
                && let Some(byte) = strobe.channels.first().and_then(|channel| sent.get(usize::from(*channel)))
            {
                values.insert((index(i), Attribute::Strobe), strobe.value(*byte));
            }
        }
        let asked = values.clone();
        let colour = |chan: ChanId| colours.get(usize::try_from(chan).ok()?).copied().flatten();
        clamp_colours(&mut values, colour, &self.rules, &mut self.state, seconds);
        let under_test = |lamp: &Lamp| {
            tested
                .iter()
                .any(|(universe, channel)| *universe == lamp.universe && lamp.channels().any(|at| at == *channel))
        };
        for ((i, lamp), slot) in self.lamps.iter().enumerate().zip(&slots) {
            let Some(slot) = *slot else { continue };
            if under_test(lamp) {
                continue;
            }
            if self.rules.venue_ceiling_hz < DMX_MAX_FLASH_HZ {
                for (channel, rest) in &lamp.rests {
                    if let Some(byte) = levels[slot].get_mut(usize::from(*channel)) {
                        *byte = *rest;
                    }
                }
            }
            let (dimmer, strobe) = ((index(i), Attribute::Dimmer), (index(i), Attribute::Strobe));
            let was = asked.get(&dimmer).copied().unwrap_or(1.0);
            let mut now = values.get(&dimmer).copied().unwrap_or(1.0);
            if self.rules.venue_ceiling_hz < 1.0 {
                now = now.max(was.min(lamp.least));
            }
            if now < was {
                lamp.scale(&mut levels[slot], now / was);
                // Its shutter is all its light: closed is what holds it.
                if lamp.dimmers.is_empty() && lamp.emitters.is_empty() {
                    continue;
                }
            }
            if let (Some(was), Some(now), Some(on)) = (asked.get(&strobe), values.get(&strobe), &lamp.strobe)
                && was.to_bits() != now.to_bits()
            {
                on.put(&mut levels[slot], byte_of(*now));
            }
        }
        for (i, slot) in slots.iter().enumerate() {
            if let Some(slot) = slot.filter(|_| !under_test(&self.lamps[i])) {
                self.hold_pulse(i, &mut levels[slot], seconds);
            }
        }
        // As they go out: one's channels may be another's.
        for (((lamp, slot), shown), memory) in self.lamps.iter().zip(&slots).zip(&mut self.shown).zip(&mut self.state.fixtures) {
            let sent = slot.map_or(&[0; 512], |slot| &levels[slot]);
            let mut flashed = false;
            // A universe not sent is dark, whichever way its dimmers run.
            let lights = lamp.lights(sent).map(|light| if slot.is_some() { light } else { 0.0 });
            for (pulse, light) in shown.pulses.iter_mut().zip(lights) {
                flashed |= pulse.flashes(light);
                pulse.goes_to(light);
            }
            if flashed && !memory.flashes.has(self.state.now) {
                memory.flashes.add(self.state.now);
            }
            shown.bytes.clear();
            if slot.is_some() {
                let byte = |channel: u16| sent.get(usize::from(channel)).copied().unwrap_or(0);
                shown.bytes.extend(lamp.light_channels().map(byte));
            }
        }
    }

    /// Lamp `i`'s light held where it was when it would flash once too often.
    fn hold_pulse(&mut self, i: usize, levels: &mut Universe, seconds: f32) {
        let (lamp, shown, memory) = (&self.lamps[i], &mut self.shown[i], &self.state.fixtures[i]);
        let frame = Frame::at(&self.rules, self.state.now, f64::from(seconds.max(0.0)));
        let flashes = lamp.lights(levels).zip(&shown.pulses).any(|(light, pulse)| pulse.flashes(light));
        // One counted in this frame already is this one.
        if !flashes || memory.flashes.has(frame.now) || memory.flashed(frame) < frame.allowed {
            return;
        }
        let asked = lamp.lights(levels).fold(0.0, f32::max);
        if frame.allowed > 0 && !shown.shared && shown.bytes.len() == shown.pulses.len() {
            // As it was, colour and all, and no brighter than it's asked for.
            for (channel, byte) in lamp.light_channels().zip(&shown.bytes) {
                if let Some(at) = levels.get_mut(usize::from(channel)) {
                    *at = *byte;
                }
            }
            let held = lamp.lights(levels).fold(0.0, f32::max);
            if held > asked {
                lamp.scale(levels, asked / held);
            }
            return;
        }
        // Down to what isn't a flash: its dimmers if they do, else each emitter
        // that does (one lit steadily beside it is left alone). With none
        // allowed, ever, that comes up slowly, or a stage once dark would stay
        // so.
        let least = if frame.allowed == 0 { lamp.least / asked.max(f32::EPSILON) } else { 0.0 };
        let lights: Vec<f32> = lamp.lights(levels).collect();
        let mut shares = vec![1.0f32; lights.len()];
        for ((share, light), pulse) in shares.iter_mut().zip(lights).zip(&mut shown.pulses) {
            if pulse.flashes(light) {
                let mut to = pulse.turned;
                if frame.allowed == 0 {
                    pulse.turned = CREEP.mul_add(seconds.clamp(0.0, 1.0), pulse.turned);
                    to = SWING.mul_add(0.9, pulse.turned);
                }
                *share = (to / light).max(least).min(1.0);
            }
        }
        let (emitters, dimmers) = shares.split_at(lamp.emitters.len());
        if dimmers.iter().any(|share| *share < 1.0) {
            lamp.scale(levels, shares.iter().copied().fold(1.0, f32::min));
            return;
        }
        for (level, share) in lamp.emitters.iter().zip(emitters).filter(|(_, share)| **share < 1.0) {
            level.put(levels, level.share(levels) * share);
        }
    }
}
