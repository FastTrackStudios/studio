//! Fixture state (attributes) to DMX bytes, through each fixture's mode.
//!
//! Moved as it was from old Studio's `ignition-viz` (`show.rs`,
//! `apply_output` and the functions it calls, 6985ad98f): the byte
//! encoding is the literal inverse of the visualizer's decoding for `Pan`
//! and `Tilt` (the only two attributes with an offset range, 540° and 270°
//! of travel, 16-bit where the mode has a fine channel); everything else
//! is the attribute's 0 to 1 value through its channel map's `Curve`.
//!
//! Colour is the one place a value is not written byte for byte: a
//! fixture whose frame carries a colour *intent* has it solved against its
//! own emitters, or snapped to its nearest wheel slot; a fixture with
//! emitters beyond red, green and blue has its RGB triple solved the same
//! way. What changed in the move: the bytes are returned (and applied to
//! [`Universes`]) instead of written into the visualizer's shared
//! `DmxUniverses`, and the wire log (`IGNITION_WIRE_LOG`) stays behind.

use std::collections::{BTreeMap, HashMap};

use fixture::{Attribute, ChanId, ChannelMap, ColorChannel};
use light_arena::{Alloc, List, Map};
use light_colour::color::{ColorPreference, DEFAULT_QUALITY, Intent, Rgb, nearest_wheel_slot_of};

use crate::profile::FixtureProfile;
use crate::table::{PatchTable, Patched};

/// Channels in a universe.
pub const CHANNELS: usize = 512;

/// The one place a float becomes a DMX byte, clamped so the cast is
/// total: NaN and anything at or below 0 land on 0, anything at or above
/// 255 lands on 255 (old `num::byte_of_f32`).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn byte_of_f32(value: f32) -> u8 {
    if value.is_nan() {
        return 0;
    }
    value.round().clamp(0.0, 255.0) as u8
}

/// A float clamped into `u16`'s range and truncated (old `num::u16_of_f32`).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn u16_of_f32(value: f32) -> u16 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    value.min(f32::from(u16::MAX)) as u16
}

/// `value`'s unit depends on `attr`: degrees for pan and tilt, 0 to 1
/// for everything else.
// r[impl playback.no-merge-at-dmx] - a pure function of one resolved value per attribute
// r[impl playback.clamp-at-output] - clamped here, after the stack is folded
// r[impl files.venue.dmx-curves] - the attribute's curve decides the wire byte
#[must_use]
pub fn encode_attribute_byte(map: &ChannelMap, attr: &Attribute, value: f32) -> u8 {
    match attr {
        Attribute::Pan => byte_of_f32(((value / 540.0) + 0.5) * 255.0),
        Attribute::Tilt => byte_of_f32(((value / 270.0) + 0.5) * 255.0),
        _ => map.curve_of(attr).apply(value),
    }
}

/// The value whose wire byte is `byte`: [`encode_attribute_byte`] read
/// backwards, for a fixture document that says where a channel rests as a
/// byte (a shutter open at 255) while the cue engine speaks in values.
///
/// Pan and tilt invert their degree formula; every other attribute is
/// searched over its own curve, so a range, a table or a linear curve all
/// land on the value that writes the nearest byte (an exact one wherever
/// the curve reaches it).
// r[impl playback.defaults] - a fixture document's rest byte as a value
#[must_use]
pub fn attribute_value_of_byte(map: &ChannelMap, attr: &Attribute, byte: u8) -> f32 {
    let fraction = f32::from(byte) / 255.0;
    match attr {
        Attribute::Pan => (fraction - 0.5) * 540.0,
        Attribute::Tilt => (fraction - 0.5) * 270.0,
        _ => {
            const STEPS: u16 = 1020;
            let curve = map.curve_of(attr);
            (0..=STEPS)
                .map(|i| f32::from(i) / f32::from(STEPS))
                .min_by_key(|v| (i16::from(curve.apply(*v)) - i16::from(byte)).unsigned_abs())
                .unwrap_or(fraction)
        }
    }
}

/// Pan or tilt at 16 bits — `[coarse, fine]`, the coarse byte being the
/// high one, which is how every fixture with a fine channel reads it.
/// Same formula as the 8-bit case over 65535 steps, so a fixture without
/// a fine channel and one with agree on where 0° is.
fn encode_wide(range_deg: f32, value: f32) -> [u8; 2] {
    // `u16_of_f32` clamps and truncates but does not round, so the
    // rounding this byte encoding relies on happens here first.
    let steps = u16_of_f32((((value / range_deg) + 0.5) * 65535.0).round());
    steps.to_be_bytes()
}

/// The bytes one resolved attribute writes at its fixture's offsets:
/// two for a pan or tilt whose personality has a fine channel, one
/// otherwise (on every channel the chart gives that attribute: a tower
/// of six warm whites patched as one fixture lights all six for "white").
#[must_use]
pub fn encode_attribute(map: &ChannelMap, attr: &Attribute, value: f32) -> Vec<(u16, u8)> {
    let mut out = Vec::new();
    each_byte(map, attr, value, |offset, byte| out.push((offset, byte)));
    out
}

/// [`encode_attribute`], each `(offset, byte)` handed to `put`: nothing
/// allocated.
pub fn each_byte(map: &ChannelMap, attr: &Attribute, value: f32, mut put: impl FnMut(u16, u8)) {
    let Some(offset) = map.offset_of(attr) else {
        return;
    };
    let wide = match attr {
        Attribute::Pan => map.offset_of(&Attribute::PanFine).map(|f| (540.0, f)),
        Attribute::Tilt => map.offset_of(&Attribute::TiltFine).map(|f| (270.0, f)),
        _ => None,
    };
    match wide {
        Some((range, fine)) => {
            let [coarse, low] = encode_wide(range, value);
            put(offset, coarse);
            put(fine, low);
        }
        None => {
            let byte = encode_attribute_byte(map, attr, value);
            for (o, _) in map.channels.iter().filter(|(_, a)| a == attr) {
                put(*o, byte);
            }
        }
    }
}

/// One resolved frame from the playback stack, everything the output
/// stage needs to put it on the wire.
#[derive(Debug, Clone, Copy)]
pub struct OutputFrame<'a> {
    /// One value per `(chan, attr)` — the folded stack.
    pub values: &'a HashMap<(ChanId, Attribute), f32>,
    /// The colour each fixture is meant to be, where a cue said so in
    /// something richer than a triple. Solved here against the fixture.
    // r[impl color.intent-to-output]
    pub intents: &'a HashMap<ChanId, Intent>,
    /// Raw parked DMX, `(universe, 1-based channel) -> byte`, written
    /// last over everything the frame encoded.
    // r[impl playback.park] - a parked DMX channel is the value on the wire
    pub parked_dmx: &'a BTreeMap<(u16, u16), u8>,
}

/// The bytes of a frame of attribute values only: no intents, nothing
/// parked (the old `apply_cue_output`).
#[must_use]
pub fn encode_values(patch: &PatchTable, values: &HashMap<(ChanId, Attribute), f32>) -> Vec<(u16, u16, u8)> {
    encode(
        patch,
        &OutputFrame {
            values,
            intents: &HashMap::new(),
            parked_dmx: &BTreeMap::new(),
        },
    )
}

/// The bytes a whole frame — values, colour intents and parked DMX —
/// puts on the wire against `patch`, every mirror of a multipatched
/// fixture included, as `(universe, 0-based channel, byte)` in the order
/// they're written (a later one on the same channel wins: of two lamps
/// of one fixture that disagree, the higher byte; a park over all).
///
/// Colour is the one place a value is not written byte for byte. Where
/// the frame carries an intent for a fixture, the intent (read in the
/// fixture type's declared colour space) is solved against that
/// fixture's emitters, or snapped to its nearest wheel slot, per the
/// type's preference — so "3200 K" lands on the white LED of a four-
/// emitter wash and on the amber gel of a wheel spot. Without an intent
/// the `ColorAdd{Red,Green,Blue}` triple every older cue carries is read
/// back as an RGB intent and solved the same way when the fixture has
/// emitters beyond those three; fixtures with only RGB, or with no
/// colour at all, take the plain path.
// r[impl playback.no-merge-at-dmx] - one resolved value per (chan, attr) in; no HTP/LTP on bytes
// r[impl color.space-independent] - emitter levels are computed here, at output, per fixture
// r[impl color.emitter-solve] - the colour reaching output is solved against the fixture's emitters
// r[impl color.intent-to-output] - the intent, not a re-derived triple, is what is solved
// r[impl color.mix-or-wheel] - mixing or the nearest slot, per the fixture type's preference
// r[impl files.venue.multipatch] - every mirror receives the same bytes
// r[impl playback.park] - parked DMX overlays the encoded frame
#[must_use]
pub fn encode(patch: &PatchTable, frame: &OutputFrame<'_>) -> Vec<(u16, u16, u8)> {
    let values = Alloc::Global.collect_map(frame.values.iter().map(|(k, v)| (k.clone(), *v)));
    let intents = Alloc::Global.collect_map(frame.intents.iter().map(|(k, v)| (*k, v.clone())));
    encode_in(patch, &values, &intents, frame.parked_dmx, Alloc::Global)
        .into_iter()
        .collect()
}

/// [`encode`], in a frame's working memory (`light-arena`): what the
/// real-time evaluator calls. Allocates nothing on an arena.
#[must_use]
pub fn encode_in<'a>(
    patch: &PatchTable,
    values: &Map<'_, (ChanId, Attribute), f32>,
    intents: &Map<'_, ChanId, Intent>,
    parked_dmx: &BTreeMap<(u16, u16), u8>,
    alloc: Alloc<'a>,
) -> List<'a, (u16, u16, u8)> {
    let frame = Frame {
        values,
        intents,
        parked_dmx,
    };
    let mut bytes = alloc.list_with_capacity(frame.values.len() * 2);
    let solved = solve_colors(patch, frame.values, frame.intents, alloc);
    let mut push = |fixture: &Patched, offset: u16, byte: u8| {
        // Every address this fixture drives, not just its first: four
        // house pars on one address are one fixture in the show and
        // four on the wire.
        // r[impl patch.multipatch] - the same bytes to each address
        for addr in fixture.addresses() {
            let channel0 = addr.start_channel.saturating_sub(1).saturating_add(offset);
            bytes.push((addr.universe, channel0, byte));
        }
    };
    // A fixture with no dimmer channel (a bare RGB bar) still has a
    // level in the show: the cue's Dimmer scales its emitters here, where
    // the bytes are made.
    //
    // A fixture patched lamp by lamp has one level byte for all of it,
    // and the show has a level per record: the fixture's own (its shared
    // colour) and one per lamp (its warm white). The byte goes to the
    // highest of them and every emitter is scaled by its own record's
    // level over that, so each is as bright as it was asked to be.
    // r[impl playback.clamp-at-output]
    let own = |chan: ChanId| -> f32 { frame.values.get(&(chan, Attribute::Dimmer)).map_or(0.0, |d| d.clamp(0.0, 1.0)) };
    let mut masters: Map<'_, (u16, u16), f32> = alloc.map();
    for (chan, attr) in frame.values.keys() {
        if *attr == Attribute::Dimmer
            && let Some(fixture) = patch.by_chan(*chan)
            && fixture.cell.is_some()
        {
            let master = masters
                .entry((fixture.address.universe, fixture.address.start_channel))
                .or_insert(0.0);
            *master = master.max(own(*chan));
        }
    }
    // Its one strobe byte the same way: the fastest any record asks for
    // (a strobe on a tower's lamps strobes the tower).
    let mut strobes: Map<'_, (u16, u16), f32> = alloc.map();
    for ((chan, attr), value) in frame.values {
        if *attr == Attribute::Strobe
            && let Some(fixture) = patch.by_chan(*chan)
            && fixture.cell.is_some()
        {
            let strobe = strobes
                .entry((fixture.address.universe, fixture.address.start_channel))
                .or_insert(0.0);
            *strobe = strobe.max(value.clamp(0.0, 1.0));
        }
    }
    let master_of = |fixture: &Patched| -> f32 {
        masters
            .get(&(fixture.address.universe, fixture.address.start_channel))
            .copied()
            .unwrap_or(0.0)
    };
    // What `attr` of `chan` is worth on the wire, or `None` where this
    // record is not the one that writes it.
    let scaled = |chan: ChanId, fixture: &Patched, attr: &Attribute, value: f32| -> Option<f32> {
        let emitter = matches!(attr, Attribute::ColorAdd { .. });
        // Hits summed past full are full, before a level scales them.
        let value = if emitter { value.clamp(0.0, 1.0) } else { value };
        let Some((cell, mine)) = &fixture.cell else {
            let no_dimmer = fixture.map.offset_of(&Attribute::Dimmer).is_none();
            let level = if emitter && no_dimmer {
                frame.values.get(&(chan, Attribute::Dimmer)).map_or(1.0, |d| d.clamp(0.0, 1.0))
            } else {
                1.0
            };
            return Some(value * level);
        };
        // A fixture patched section by section with no level byte at
        // all (a bar of red, green and blue triplets): each section's
        // level simply scales its own emitters.
        if fixture.map.offset_of(&Attribute::Dimmer).is_none() {
            return (*cell == 0 || mine.contains(attr)).then(|| if emitter { value * own(chan) } else { value });
        }
        let master = master_of(fixture);
        if *attr == Attribute::Dimmer {
            return Some(master);
        }
        if *attr == Attribute::Strobe && fixture.map.offset_of(&Attribute::Strobe).is_some() {
            return Some(
                strobes
                    .get(&(fixture.address.universe, fixture.address.start_channel))
                    .copied()
                    .unwrap_or(0.0),
            );
        }
        let writes = if *cell == 0 { !mine.contains(attr) } else { mine.contains(attr) };
        if !writes {
            return None;
        }
        if !emitter {
            return Some(value);
        }
        Some(if master > 0.0 { value * own(chan) / master } else { 0.0 })
    };
    for ((chan, attr), &value) in frame.values {
        let Some(fixture) = patch.by_chan(*chan) else {
            continue;
        };
        if let Some(color) = solved.get(chan) {
            let taken = match attr {
                Attribute::ColorAdd { .. } => color.emitters.is_some(),
                Attribute::ColorWheel { .. } => color.wheel.is_some(),
                _ => false,
            };
            if taken {
                continue; // written below, from the solve
            }
        }
        let Some(mut value) = scaled(*chan, fixture, attr, value) else {
            continue;
        };
        if *attr == Attribute::Dimmer
            && let Some(color) = solved.get(chan)
        {
            value *= color.lit;
        }
        each_byte(&fixture.map, attr, value, |offset, byte| push(fixture, offset, byte));
    }
    for (chan, color) in &solved {
        let Some(fixture) = patch.by_chan(*chan) else {
            continue;
        };
        for (channel, emitter) in color.emitters.iter().flatten() {
            let attr = Attribute::ColorAdd { channel: *channel };
            let Some(value) = scaled(*chan, fixture, &attr, *emitter) else {
                continue;
            };
            each_byte(&fixture.map, &attr, value, |offset, byte| push(fixture, offset, byte));
        }
        if let Some(slot) = color.wheel
            && let Some(offset) = wheel_offset(&fixture.map)
        {
            push(fixture, offset, slot);
        }
    }
    // A moving head nothing has aimed sits at its rest, straight out of
    // its base, rather than at the end of its travel where byte zero is.
    // r[impl playback.defaults]
    for (chan, fixture) in patch.iter() {
        for attr in [Attribute::Pan, Attribute::Tilt] {
            if !frame.values.contains_key(&(chan, attr.clone())) {
                each_byte(&fixture.map, &attr, 0.0, |offset, byte| push(fixture, offset, byte));
            }
        }
    }
    // Several lamps of one fixture share its level, strobe and colour
    // bytes. Where they disagree the highest wins, every frame the same
    // way, rather than whichever the map happened to walk last.
    bytes.sort_unstable();
    for ((universe, channel1), byte) in frame.parked_dmx {
        if let Some(channel0) = channel1.checked_sub(1) {
            bytes.push((*universe, channel0, *byte));
        }
    }
    bytes
}

/// One frame's inputs, borrowed.
struct Frame<'f, 'm> {
    values: &'f Map<'m, (ChanId, Attribute), f32>,
    intents: &'f Map<'m, ChanId, Intent>,
    parked_dmx: &'f BTreeMap<(u16, u16), u8>,
}

/// The offset of a map's colour wheel channel, whatever slot index the
/// map spelled it with.
fn wheel_offset(map: &ChannelMap) -> Option<u16> {
    map.channels
        .iter()
        .find(|(_, a)| matches!(a, Attribute::ColorWheel { .. }))
        .map(|(o, _)| *o)
}

/// What one fixture's colour resolved to: emitter levels to write over
/// its `ColorAdd` channels, and/or a wheel byte. `None` in a field means
/// that channel group is not the solve's to write.
#[derive(Debug, PartialEq)]
pub struct SolvedColor<'a> {
    pub emitters: Option<List<'a, (ColorChannel, f32)>>,
    pub wheel: Option<u8>,
    /// How much of its level it's lit at, 0 to 1: a gel can't be dark, so a
    /// colour that's black, or all but ([`GEL_DARK`]), on a wheel is dimmed.
    pub lit: f32,
}

/// A colour's brightest channel under which a wheel's gel dims to it: above it
/// the gel is what's seen, at the level asked for.
const GEL_DARK: f32 = 0.1;

/// The colour of every fixture the frame says something about, solved
/// against that fixture's profile: an intent where the frame carries
/// one, else the fixture's full RGB triple where it has emitters beyond
/// RGB. A fixture with a partial triple and no intent (a cue touching
/// only Red) is left alone: there is no colour to solve, only a channel
/// to write.
// r[impl color.emitter-solve]
// r[impl color.intent-to-output]
// r[impl color.mix-or-wheel]
// r[impl color.spaces] - an RGB intent is read in the fixture's declared space first
// r[impl color.quality] - no preset reaches this point, so the fixture picks the default
fn solve_colors<'a>(
    patch: &PatchTable,
    values: &Map<'_, (ChanId, Attribute), f32>,
    intents: &Map<'_, ChanId, Intent>,
    alloc: Alloc<'a>,
) -> Map<'a, ChanId, SolvedColor<'a>> {
    let mut out = alloc.map();
    for (chan, intent) in intents {
        let Some(fixture) = patch.by_chan(*chan) else {
            continue;
        };
        // Against the record's own emitters: a tower's master mixes its
        // bar-wide red, green and blue alone, not its lamps' warm whites
        // (#1149: a white hit on the towers put the lamps' small trim of
        // RGB on the bar, the master a dim cyan).
        let own = patch.emitters_of(*chan).or(fixture.profile.emitters.as_ref());
        if let Some(color) = solve_intent_with(&fixture.profile, own, intent, alloc) {
            out.insert(*chan, color);
        }
    }
    let mut triples: Map<'_, ChanId, [Option<f32>; 3]> = alloc.map();
    for ((chan, attr), &value) in values {
        if out.contains_key(chan) {
            continue;
        }
        let Attribute::ColorAdd { channel } = attr else {
            continue;
        };
        let slot = match channel {
            ColorChannel::Red => 0,
            ColorChannel::Green => 1,
            ColorChannel::Blue => 2,
            _ => continue,
        };
        // Clamped here, as every byte is at output: a hit's deltas sum
        // past the ends (a red base plus red +1 is 2, green -1 is -1),
        // and the solver reads such a triple as some other colour.
        if let Some(cell) = triples.entry(*chan).or_default().get_mut(slot) {
            *cell = Some(value.clamp(0.0, 1.0));
        }
    }
    for (chan, rgb) in triples {
        let [Some(r), Some(g), Some(b)] = rgb else {
            continue;
        };
        if patch.by_chan(chan).is_none() {
            continue;
        }
        // The emitters of the fixture's own (lamp-narrowed) map, made with
        // the table.
        let Some(emitters) = patch.emitters_of(chan) else {
            continue;
        };
        if !emitters.beyond_rgb() {
            continue;
        }
        let intent = Intent::Rgb(Rgb::new(r, g, b));
        out.insert(
            chan,
            SolvedColor {
                emitters: Some(emitters.solve_in(&intent, DEFAULT_QUALITY, alloc)),
                wheel: None,
                lit: 1.0,
            },
        );
    }
    // A colour (an intent or the triple) only ever says red, green and
    // blue; a raw value on any other emitter (a hit's `ColorAdd White`)
    // is light added on top of whatever the solve made of that colour.
    // The solve owns every `ColorAdd` channel of the fixture, so a raw
    // white left out of it would never reach the wire.
    for (chan, color) in &mut out {
        for (channel, level) in color.emitters.iter_mut().flatten() {
            if matches!(channel, ColorChannel::Red | ColorChannel::Green | ColorChannel::Blue) {
                continue;
            }
            if let Some(&value) = values.get(&(*chan, Attribute::ColorAdd { channel: *channel })) {
                *level = (*level + value).clamp(0.0, 1.0);
            }
        }
    }
    out
}

/// One intent against one fixture type. Mixing where the type prefers
/// it and can; otherwise the nearest wheel slot, with any mixing held
/// at white so the gel is what colours the beam. `None` for a type with
/// no colour system at all.
// r[impl color.intent-to-output]
// r[impl color.mix-or-wheel]
#[must_use]
pub fn solve_intent(profile: &FixtureProfile, intent: &Intent) -> Option<SolvedColor<'static>> {
    solve_intent_in(profile, intent, Alloc::Global)
}

/// [`solve_intent`] in a frame's working memory.
#[must_use]
pub fn solve_intent_in<'a>(profile: &FixtureProfile, intent: &Intent, alloc: Alloc<'a>) -> Option<SolvedColor<'a>> {
    solve_intent_with(profile, profile.emitters.as_ref(), intent, alloc)
}

/// [`solve_intent_in`] mixing with `mix` (a lamp-narrowed record's own
/// emitters) in place of the type's.
fn solve_intent_with<'a>(
    profile: &FixtureProfile,
    mix: Option<&crate::profile::FixtureEmitters>,
    intent: &Intent,
    alloc: Alloc<'a>,
) -> Option<SolvedColor<'a>> {
    let intent = profile.color_space.interpret(intent);
    let wheel = !profile.wheel.is_empty();
    match (profile.color_preference, mix, wheel) {
        (ColorPreference::Mix, Some(emitters), _) | (ColorPreference::Wheel, Some(emitters), false) => Some(SolvedColor {
            emitters: Some(emitters.solve_in(&intent, DEFAULT_QUALITY, alloc)),
            wheel: None,
            lit: 1.0,
        }),
        (_, mix, true) => {
            let slot = nearest_wheel_slot_of(&intent, profile.wheel.iter().map(|s| (s.byte, &s.color)))?;
            let white = Intent::Rgb(Rgb::WHITE);
            let bright = intent.rgb().map_or(1.0, |rgb| rgb.red.max(rgb.green).max(rgb.blue));
            Some(SolvedColor {
                lit: (bright / GEL_DARK).clamp(0.0, 1.0),
                emitters: mix.map(|e| e.solve_in(&white, DEFAULT_QUALITY, alloc)),
                wheel: Some(slot),
            })
        }
        (_, None, false) => None,
    }
}

/// Every universe's 512 channels, as the bytes of a frame leave them:
/// what an output sends and the stage reads back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Universes {
    universes: BTreeMap<u16, [u8; CHANNELS]>,
}

impl Universes {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Write `(universe, 0-based channel, byte)`s in order: a later one on
    /// the same channel wins. A channel past the universe is dropped.
    pub fn set_channels(&mut self, bytes: impl IntoIterator<Item = (u16, u16, u8)>) {
        for (universe, channel, byte) in bytes {
            if let Some(slot) = self
                .universes
                .entry(universe)
                .or_insert([0; CHANNELS])
                .get_mut(usize::from(channel))
            {
                *slot = byte;
            }
        }
    }

    /// One universe's channels, if anything was ever written to it.
    #[must_use]
    pub fn universe(&self, universe: u16) -> Option<&[u8; CHANNELS]> {
        self.universes.get(&universe)
    }

    /// The byte on `(universe, 1-based channel)`: 0 where nothing was written.
    #[must_use]
    pub fn byte(&self, universe: u16, channel1: u16) -> u8 {
        let index = usize::from(channel1.saturating_sub(1));
        self.universes.get(&universe).and_then(|u| u.get(index)).copied().unwrap_or(0)
    }

    /// Every universe written, by number.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &[u8; CHANNELS])> {
        self.universes.iter().map(|(n, levels)| (*n, levels))
    }
}
