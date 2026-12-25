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
//! Channels that come up together, none going down between, are one flash.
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
/// Under this below its most, a light hasn't begun to go down: a byte's
/// rounding.
const STILL: f32 = 0.006;
/// Another light up by this as one goes on down is the same change of colour.
const TOGETHER: f32 = 0.015;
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
    /// The most since the lamp last flashed, or since a change of colour that
    /// flash began went on.
    high: f32,
    /// The least since one of the lamp's lights began to go down.
    base: f32,
    /// Down by a [`SWING`] since the lamp last flashed.
    sunk: bool,
    /// Already on its way down when the lamp last flashed: that flash's.
    leaving: bool,
}

impl Pulse {
    /// `light` now would be a flash.
    fn flashes(self, light: f32) -> bool {
        !self.up && self.turned < NEVER_DARK && light - self.turned >= SWING
    }

    /// `light` now is a flash of its lamp's; `fallen`: one of its lights went
    /// down since the last.
    fn up_again(self, light: f32, fallen: bool) -> bool {
        (self.flashes(light) && (fallen || self.sunk)) || (fallen && self.rises(light))
    }

    fn falls(self, light: f32) -> bool {
        self.up && self.turned - light >= SWING
    }

    /// Down by a swing since the lamp last flashed, on from before it or not.
    fn sinks(self, light: f32) -> bool {
        self.high - light >= SWING
    }

    /// Up by a swing since one of the lamp's lights began to go down, though
    /// it hasn't been down itself.
    fn rises(self, light: f32) -> bool {
        self.base < NEVER_DARK && light - self.base >= SWING
    }

    /// `slack`: how far under where it was isn't darker.
    fn goes_to(&mut self, light: f32, slack: f32) {
        self.sunk |= self.sinks(light);
        self.high = self.high.max(light);
        if self.flashes(light) || self.falls(light) {
            (self.turned, self.up) = (light, !self.up);
        } else if self.up {
            self.turned = self.turned.max(light);
        } else if light < self.turned - slack {
            self.turned = light;
        }
    }
}

/// What a lamp's light last did.
#[derive(Debug, Clone)]
struct Shown {
    /// Each emitter's and each dimmer's.
    pulses: Vec<Pulse>,
    /// The bytes its emitters and dimmers were sent, and whether its shutter
    /// was closed.
    bytes: Vec<u8>,
    shut: bool,
    /// One of its lights went down since its last flash: up again is another.
    fallen: bool,
    /// Another lamp has one of its channels (it's one of a bar's, or the bar).
    shared: bool,
}

impl Shown {
    /// It would flash, its lights at `lights`.
    fn flashes(&self, lights: impl Iterator<Item = f32> + Clone) -> bool {
        let fallen = self.falls(lights.clone());
        self.pulses.iter().zip(lights).any(|(pulse, light)| pulse.up_again(light, fallen))
    }

    /// One of its lights went down since its last flash, `lights` with it. One
    /// that goes on down as another comes up is still that flash's change of
    /// colour; down by itself, it isn't.
    fn falls(&self, lights: impl Iterator<Item = f32> + Clone) -> bool {
        let each = || self.pulses.iter().zip(lights.clone());
        self.fallen
            || each().any(|(pulse, light)| pulse.falls(light) && !pulse.leaving)
            || (each().any(|(pulse, light)| pulse.sinks(light) || pulse.falls(light))
                && !each().any(|(pulse, light)| pulse.up && light - pulse.base >= TOGETHER))
    }
}

impl Lamp {
    /// Its light by each emitter, under its dimmers, then by each dimmer, in
    /// its colour; with neither, whether it's open. Dark behind a closed
    /// shutter.
    fn lights<'a>(&'a self, sent: &'a Universe) -> impl Iterator<Item = f32> + Clone + 'a {
        let open = if self.is_shut(sent) { 0.0 } else { 1.0 };
        let dimmer = brightest(&self.dimmers, sent).unwrap_or(1.0) * open;
        let colour = brightest(&self.emitters, sent).unwrap_or(1.0) * open;
        let emitters = self.emitters.iter().map(move |level| level.share(sent) * dimmer);
        let dimmers = self.dimmers.iter().map(move |level| level.share(sent) * colour);
        let bare = self.emitters.is_empty() && self.dimmers.is_empty();
        emitters.chain(dimmers).chain(bare.then_some(open))
    }

    fn is_shut(&self, sent: &Universe) -> bool {
        self.strobe.as_ref().is_some_and(|strobe| {
            let byte = strobe.channels.first().and_then(|at| sent.get(usize::from(*at)));
            strobe.closed != byte_of(strobe.shutter.open) && byte == Some(&strobe.closed)
        })
    }

    fn light_channels(&self) -> impl Iterator<Item = u16> {
        self.emitters.iter().chain(&self.dimmers).map(|level| level.channel)
    }

    /// Every channel of its light.
    pub fn channels(&self) -> impl Iterator<Item = u16> {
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
    /// The rig's, then those that left it in the last second, each dark: back
    /// again, one has flashed as often.
    lamps: Vec<Lamp>,
    /// How many are the rig's.
    rig: usize,
    /// When each of the others left, on the state's clock.
    left: Vec<f64>,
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
        if self.lamps[..self.rig] == *lamps {
            return;
        }
        let now = self.state.now;
        let rig = lamps.len();
        let gone = self.lamps.iter().enumerate().filter_map(|(i, was)| {
            let left = i.checked_sub(self.rig).map_or(now, |i| self.left[i]);
            // One still there by a channel goes on as that one.
            let there = |lamp: &Lamp| was.universe == lamp.universe && was.channels().any(|at| lamp.channels().any(|its| its == at));
            (now - left < 1.0 && !lamps.iter().any(there)).then(|| (was.clone(), left))
        });
        let (gone, left): (Vec<Lamp>, Vec<f64>) = gone.unzip();
        let lamps: &[Lamp] = &lamps.iter().cloned().chain(gone).collect::<Vec<_>>();
        let shutters = lamps
            .iter()
            .enumerate()
            .filter_map(|(i, lamp)| Some((index(i), lamp.strobe.as_ref()?.shutter.clone())));
        let mut state = SafetyState::for_channels(lamps.len()).with_shutters(shutters);
        state.on_wire = true;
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
        state.carry_from(&self.state, |chan| {
            before.get(usize::try_from(chan).ok()?).copied().flatten().map(index)
        });
        let shown = |(i, lamp): (usize, &Lamp)| {
            // What each of its channels last did, wherever in it that is now.
            let old = before[i].map(|was| (&self.lamps[was], &self.shown[was]));
            let at = |channel: u16| old.and_then(|(was, _)| was.light_channels().position(|its| its == channel));
            let bytes = lamp.light_channels().map(|channel| old?.1.bytes.get(at(channel)?).copied());
            let pulse = |channel: u16| old.and_then(|(_, shown)| shown.pulses.get(at(channel)?).copied());
            let mut pulses: Vec<Pulse> = lamp.light_channels().map(|channel| pulse(channel).unwrap_or_default()).collect();
            if pulses.is_empty() {
                let bare = old.filter(|(was, _)| was.light_channels().next().is_none());
                pulses.push(bare.and_then(|(_, shown)| shown.pulses.first().copied()).unwrap_or_default());
            }
            let mut shown = Shown {
                pulses,
                bytes: bytes.collect::<Option<Vec<u8>>>().unwrap_or_default(),
                shut: old.is_some_and(|(_, shown)| shown.shut),
                fallen: old.is_none_or(|(_, shown)| shown.fallen),
                shared: false,
            };
            let others = lamps.iter().enumerate().filter(|(other, _)| *other != i).map(|(_, other)| other);
            shown.shared = others
                .filter(|other| other.universe == lamp.universe)
                .any(|other| other.light_channels().any(|at| lamp.light_channels().any(|its| its == at)));
            shown
        };
        self.shown = lamps.iter().enumerate().map(shown).collect();
        self.state = state;
        self.lamps = lamps.to_vec();
        (self.rig, self.left) = (rig, left);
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
        // One that left the rig is dark, whatever has its channels.
        let slots: Vec<Option<usize>> = self
            .lamps
            .iter()
            .enumerate()
            .map(|(i, lamp)| slot(lamp).filter(|_| i < self.rig))
            .collect();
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
        let none = self.rules.venue_ceiling_hz < 1.0;
        let since = Frame::at(&self.rules, self.state.now, f64::from(seconds.max(0.0))).since;
        // As they go out: one's channels may be another's.
        for (((lamp, slot), shown), memory) in self.lamps.iter().zip(&slots).zip(&mut self.shown).zip(&mut self.state.fixtures) {
            let sent = slot.map_or(&[0; 512], |slot| &levels[slot]);
            // A universe not sent is dark, whichever way its dimmers run.
            let lights = lamp.lights(sent).map(|light| if slot.is_some() { light } else { 0.0 });
            let flashed = shown.flashes(lights.clone());
            // Another of its lights up, none down since the last flash: the
            // same flash, seen till now, or its next pulse would be one more.
            let goes_on = !flashed && shown.pulses.iter().zip(lights.clone()).any(|(pulse, light)| pulse.flashes(light));
            // Where it crept to, less a byte's rounding, isn't darker.
            let slack = if none { CREEP / 10.0 } else { 0.0 };
            let sinks = shown
                .pulses
                .iter()
                .zip(lights.clone())
                .any(|(pulse, light)| pulse.sinks(light) || pulse.falls(light));
            shown.fallen = shown.falls(lights.clone());
            let afresh = flashed || (sinks && !shown.fallen);
            for (pulse, light) in shown.pulses.iter_mut().zip(lights.clone()) {
                pulse.goes_to(light, slack);
            }
            let going_down = shown
                .pulses
                .iter()
                .zip(lights.clone())
                .any(|(pulse, light)| pulse.high - light > STILL);
            for (pulse, light) in shown.pulses.iter_mut().zip(lights) {
                if afresh {
                    (pulse.high, pulse.base) = (light, light);
                } else if !going_down || light < pulse.base - slack {
                    pulse.base = light;
                }
                pulse.sunk &= !flashed;
                let down = pulse.up && pulse.turned - light > STILL;
                pulse.leaving = down && (afresh || pulse.leaving);
            }
            if flashed {
                shown.fallen = false;
                memory.flashes.add(self.state.now);
            } else if goes_on {
                memory.flashes.goes_on(since, self.state.now);
            }
            shown.bytes.clear();
            shown.shut = lamp.is_shut(sent);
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
        if self.rules.venue_ceiling_hz >= DMX_MAX_FLASH_HZ || !shown.flashes(lamp.lights(levels)) || memory.flashed(frame) < frame.allowed {
            return;
        }
        let asked = lamp.lights(levels).fold(0.0, f32::max);
        if frame.allowed > 0 && !shown.shared && shown.bytes.len() == shown.pulses.len() && lamp.light_channels().next().is_some() {
            // As it was, colour and all, and no brighter than it's asked for.
            for (channel, byte) in lamp.light_channels().zip(&shown.bytes) {
                if let Some(at) = levels.get_mut(usize::from(channel)) {
                    *at = *byte;
                }
            }
            if let Some(strobe) = lamp.strobe.as_ref().filter(|_| shown.shut) {
                strobe.put(levels, strobe.closed);
            }
            let held = lamp.lights(levels).fold(0.0, f32::max);
            if held > asked {
                lamp.scale(levels, asked / held);
            }
            return;
        }
        // Down to what isn't a flash: its dimmers if they flash, else each emitter
        // that does (one lit steadily beside it is left alone). With none
        // allowed, ever, that comes up slowly, or a stage once dark would stay
        // so.
        // House lights come on at once, but not twice in a second.
        let least = if frame.allowed == 0 && memory.flashed(frame) == 0 {
            lamp.least / asked.max(f32::EPSILON)
        } else {
            0.0
        };
        let lights: Vec<f32> = lamp.lights(levels).collect();
        let mut shares = vec![1.0f32; lights.len()];
        let fallen = shown.falls(lights.iter().copied());
        for ((share, light), pulse) in shares.iter_mut().zip(lights).zip(&mut shown.pulses) {
            if pulse.up_again(light, fallen) {
                let from = if pulse.flashes(light) { &mut pulse.turned } else { &mut pulse.base };
                let mut to = *from;
                if frame.allowed == 0 {
                    *from = CREEP.mul_add(seconds.clamp(0.0, 1.0), *from);
                    to = SWING.mul_add(0.9, *from);
                }
                *share = (to / light).max(least).min(1.0);
            }
        }
        let (emitters, dimmers) = shares.split_at(lamp.emitters.len());
        // A dimmer that's another lamp's too is left to it.
        if dimmers.iter().any(|share| *share < 1.0) && !(shown.shared && !emitters.is_empty()) {
            lamp.scale(levels, shares.iter().copied().fold(1.0, f32::min));
            return;
        }
        for (level, share) in lamp.emitters.iter().zip(emitters).filter(|(_, share)| **share < 1.0) {
            level.put(levels, level.share(levels) * share);
        }
    }
}
