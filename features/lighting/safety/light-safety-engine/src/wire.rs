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
//! Its memory belongs to whoever sends, so it outlives the show, the song and
//! the rig.

use crate::strobe::Shutter;
use crate::{SafetyState, clamp_colours};
use fixture::{Attribute, ChanId};
use light_arena::Alloc;
use light_safety::SafetyRules;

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
}

impl Lamp {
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
        state.carry_from(&self.state, |chan| {
            let lamp = lamps.get(usize::try_from(chan).ok()?)?;
            self.lamps.iter().position(|was| was.is(lamp)).map(index)
        });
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
        for ((i, lamp), slot) in self.lamps.iter().enumerate().zip(&slots) {
            let Some(slot) = *slot else { continue };
            if tested
                .iter()
                .any(|(universe, channel)| *universe == lamp.universe && lamp.channels().any(|at| at == *channel))
            {
                continue;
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
    }
}
