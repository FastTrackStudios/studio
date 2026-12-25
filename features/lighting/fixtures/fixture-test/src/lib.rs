//! **One fixture under test**, channel by channel, so the light in the room
//! and the stage drawn from the same bytes can be compared (the owner:
//! "test each channel and gobo and mover and everything, so we can make
//! sure the visualizer and the actual light do the same thing").
//!
//! - [`TestedFixture`]: a fixture of the rig (the paired venue's, else the
//!   session's), read for testing: its mode's channels, the slots of its
//!   colour wheel (its type's chart) and its gobo wheel (the venue's beam
//!   palettes that set one, over the stage's own uncharted wheel), where it
//!   hangs, and its lamps when the venue patched it lamp by lamp (one test
//!   holds the whole fixture; each lamp's own channels are set apart).
//! - [`TestedFixture::controls`]: one control per channel, grouped by what
//!   it drives ([`Group`]); pan and tilt are one pad.
//! - [`Tester`]: what each channel is held at, from [`Tester::home`] (open
//!   white, full, pan and tilt in the middle), changed by attribute or by a
//!   raw byte, and the press that holds it ([`Tester::action`]).
//! - [`bytes`]: what a held test puts on the wire at each offset, through
//!   the mode's curves and 16-bit pan and tilt as the show's output does:
//!   the engine and the raw view both read it, so they never disagree.

use std::collections::BTreeMap;

use fixture::{Attribute, ChanId, ChannelMap, ColorChannel, FixtureLibrary};
use palette::{Body, Palette};
use patch::Patch;
use playback::{FixtureTest, PlaybackAction};

/// Pan's travel either side of the middle, degrees (the encoder's 540°).
pub const PAN_HALF: f32 = 270.0;
/// Tilt's travel either side of the middle, degrees (the encoder's 270°).
pub const TILT_HALF: f32 = 135.0;
/// How many slots a wheel with no chart is shown as, evenly spaced.
pub const UNCHARTED_SLOTS: u16 = 8;
/// A gobo wheel with no chart: open, then seven gobos, a slot every
/// [`GOBO_STEP`] bytes from 0. The stage draws an uncharted wheel this way
/// (`stage_3d::gobo::WheelSpec::builtin_default`), and so do the cheap
/// movers that ship no chart ("open + 7 gobos, ~8-value steps"), so the
/// tester's slot is the slot both show.
pub const GOBO_SLOTS: u8 = 8;
pub const GOBO_STEP: u8 = 8;

/// One slot of a wheel: its name, the value that selects it (0 to 1 of the
/// channel) and its colour's name where it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub name: String,
    pub value: f32,
    pub colour: String,
}

/// A fixture of the rig, read for testing.
#[derive(Debug, Clone, PartialEq)]
pub struct TestedFixture {
    pub chan: ChanId,
    pub name: String,
    /// Its type and mode, in words.
    pub kind: String,
    /// Its first address: universe and first channel (1 to 512).
    pub address: Option<(u16, u16)>,
    pub map: ChannelMap,
    /// Where each channel rests when nothing drives it, as a byte.
    pub rest: Vec<(u16, u8)>,
    /// Its colour wheel's slots, from its type's chart.
    pub colour_wheel: Vec<Slot>,
    /// Its gobo wheel's slots: the beam palettes that name one, over the
    /// uncharted wheel ([`GOBO_SLOTS`]). Empty for a mode with no gobo wheel.
    pub gobos: Vec<Slot>,
    /// Where it hangs, metres (x across, y towards the stage, z up).
    pub place: Option<[f64; 3]>,
    /// Its lamps, for a mode that repeats channels per lamp (a bar's six
    /// cells): the fixture's shared copy first (cell 0), then each lamp.
    /// Empty for a fixture with one of everything.
    pub lamps: Vec<Lamp>,
}

/// One lamp of a several-lamp fixture: its cell (0 is the fixture's shared
/// copy of a per-lamp channel), its name, and its own channels.
#[derive(Debug, Clone, PartialEq)]
pub struct Lamp {
    pub cell: u8,
    pub name: String,
    pub channels: Vec<(u16, Attribute)>,
}

impl TestedFixture {
    /// Fixture `chan` of `patch`, its mode from `library`, its gobo slots
    /// from `palettes`' beam palettes; none when it isn't in the patch or
    /// its type or mode isn't known.
    #[must_use]
    pub fn of(patch: &Patch, library: &FixtureLibrary, palettes: &[Palette], chan: ChanId) -> Option<TestedFixture> {
        let patched = patch.get(chan)?;
        let mode = library.check_fixture(&patched.fixture).ok()?;
        // A fixture patched lamp by lamp: its records at one address, each
        // one lamp. The test holds the whole fixture (its mode's every
        // channel), so it is one fixture here, named by what they share.
        let siblings: Vec<&patch::Patched> = match (patched.cell, patched.addresses.first()) {
            (Some(_), Some(first)) => {
                let mut siblings: Vec<&patch::Patched> = patch
                    .fixtures()
                    .filter(|p| {
                        p.cell.is_some() && p.addresses.first() == Some(first) && p.fixture.fixture_type == patched.fixture.fixture_type
                    })
                    .collect();
                siblings.sort_by_key(|p| (p.cell, p.fixture.chan));
                siblings
            }
            _ => Vec::new(),
        };
        let fixture_type = library.get(&patched.fixture.fixture_type);
        let charted = fixture_type.map(|t| t.colour.wheel.as_slice()).unwrap_or_default();
        let colour_wheel = charted
            .iter()
            .map(|slot| Slot {
                name: slot.name.clone(),
                value: f32::from(slot.value) / 255.0,
                colour: if slot.colour.is_empty() {
                    slot.name.clone()
                } else {
                    slot.colour.clone()
                },
            })
            .collect();
        let gobos = gobo_slots(palettes, &mode.channels);
        let named = |p: &patch::Patched| {
            if p.fixture.name.is_empty() {
                format!("{} {}", p.fixture.fixture_type, p.fixture.chan)
            } else {
                p.fixture.name.clone()
            }
        };
        let name = match siblings.as_slice() {
            [first, second, ..] => siblings
                .iter()
                .skip(2)
                .fold(shared_words(&named(first), &named(second)), |name, p| {
                    shared_words(&name, &named(p))
                }),
            _ => named(patched),
        };
        let lamp_name = |cell: u8| {
            siblings
                .iter()
                .find(|p| p.cell == Some(cell))
                .map(|p| named(p))
                .and_then(|lamp| {
                    lamp.strip_prefix(name.as_str())
                        .map(str::trim)
                        .filter(|rest| !rest.is_empty())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| if cell == 0 { "Shared".to_owned() } else { format!("Lamp {cell}") })
        };
        // Lamps only where the venue patched it lamp by lamp: a mode that
        // repeats a channel for its own reasons is one fixture.
        let lamps = if siblings.is_empty() {
            Vec::new()
        } else {
            lamps_of(&mode.channels)
        };
        let lamps = lamps
            .into_iter()
            .map(|(cell, channels)| Lamp {
                cell,
                name: lamp_name(cell),
                channels,
            })
            .collect();
        Some(TestedFixture {
            chan: siblings.first().map_or(chan, |p| p.fixture.chan),
            name,
            kind: if patched.fixture.mode.is_empty() {
                patched.fixture.fixture_type.clone()
            } else {
                format!("{} {}", patched.fixture.fixture_type, patched.fixture.mode)
            },
            address: patched.addresses.first().map(|address| (address.universe, address.start_channel)),
            map: mode.channels.clone(),
            rest: mode.rest.clone(),
            colour_wheel,
            gobos,
            place: patched
                .placement
                .as_ref()
                .map(|placement| [placement.position.x, placement.position.y, placement.position.z]),
            lamps,
        })
    }

    /// Every fixture of `patch` that can be tested, by number: a fixture
    /// patched lamp by lamp once.
    #[must_use]
    pub fn rig(patch: &Patch, library: &FixtureLibrary, palettes: &[Palette]) -> Vec<TestedFixture> {
        let mut rig: Vec<TestedFixture> = patch
            .fixtures()
            .filter_map(|patched| TestedFixture::of(patch, library, palettes, patched.fixture.chan))
            .collect();
        rig.sort_by_key(|fixture| fixture.chan);
        rig.dedup_by_key(|fixture| fixture.chan);
        rig
    }

    /// The lamp the channel at `offset` is one of (none for a channel the
    /// fixture has once).
    #[must_use]
    pub fn lamp_of(&self, offset: u16) -> Option<&Lamp> {
        self.lamps.iter().find(|lamp| lamp.channels.iter().any(|(o, _)| *o == offset))
    }

    /// The words for the channel at `offset`, with its lamp's name where
    /// it is one lamp's (`Red · Light 3`), `Channel 9` where the mode
    /// drives nothing there.
    #[must_use]
    pub fn channel_label(&self, offset: u16) -> String {
        let label = channel_label(&self.map, offset);
        match self.lamp_of(offset) {
            Some(lamp) => format!("{label} · {}", lamp.name),
            None => label,
        }
    }

    /// Its controls: one per channel (pan and tilt one pad), in groups, in
    /// the order a person tests a light.
    #[must_use]
    pub fn controls(&self) -> Vec<(Group, Vec<Control>)> {
        let mut groups: BTreeMap<Group, Vec<Control>> = BTreeMap::new();
        let mut pad = None;
        let mut channels = self.map.channels.clone();
        channels.sort_by_key(|(offset, _)| *offset);
        for (offset, attr) in &channels {
            let (group, kind) = match attr {
                Attribute::Dimmer => (Group::Dimmer, Kind::Level),
                Attribute::ColorAdd { channel } => (Group::Colour, Kind::Emitter(*channel)),
                Attribute::ColorWheel { .. } => (Group::ColourWheel, Kind::Wheel(self.wheel(&self.colour_wheel))),
                Attribute::GoboWheel { .. } => (Group::Gobo, Kind::Wheel(self.wheel(&self.gobos))),
                Attribute::Pan | Attribute::Tilt => {
                    pad.get_or_insert(*offset);
                    continue;
                }
                // The pad's fine: part of pan and tilt.
                Attribute::PanFine | Attribute::TiltFine => continue,
                Attribute::Zoom | Attribute::Focus | Attribute::Iris => (Group::Beam, Kind::Level),
                Attribute::Strobe => (Group::Strobe, Kind::Level),
                Attribute::Custom(_) => (Group::Other, Kind::Byte),
            };
            let controls = groups.entry(group).or_default();
            match self.lamp_of(*offset) {
                // A lamp's own channel: its own control, and one for every
                // copy (lamp `None`) where the first copy is.
                Some(lamp) if !matches!(kind, Kind::Byte) => {
                    if !controls.iter().any(|c| c.lamp.is_none() && c.attr == *attr) {
                        controls.push(Control {
                            attr: attr.clone(),
                            offset: *offset,
                            label: label(attr),
                            kind: kind.clone(),
                            lamp: None,
                        });
                    }
                    controls.push(Control {
                        attr: attr.clone(),
                        offset: *offset,
                        label: label(attr),
                        kind,
                        lamp: Some(lamp.cell),
                    });
                }
                _ => controls.push(Control {
                    attr: attr.clone(),
                    offset: *offset,
                    label: label(attr),
                    kind,
                    lamp: None,
                }),
            }
        }
        if let Some(offset) = pad {
            let fine = self.map.offset_of(&Attribute::PanFine).is_some() || self.map.offset_of(&Attribute::TiltFine).is_some();
            groups.entry(Group::Position).or_default().push(Control {
                attr: Attribute::Pan,
                offset,
                label: "Pan and tilt".to_owned(),
                kind: Kind::Pad { fine },
                lamp: None,
            });
        }
        groups.into_iter().collect()
    }

    /// A wheel's slots: `charted`, else evenly spaced ones.
    fn wheel(&self, charted: &[Slot]) -> Vec<Slot> {
        if !charted.is_empty() {
            return charted.to_vec();
        }
        (0..UNCHARTED_SLOTS)
            .map(|n| Slot {
                name: format!("Slot {}", n + 1),
                value: (f32::from(n) + 0.5) / f32::from(UNCHARTED_SLOTS),
                colour: String::new(),
            })
            .collect()
    }

    /// Whether it points somewhere (it has pan or tilt).
    #[must_use]
    pub fn moves(&self) -> bool {
        self.map.offset_of(&Attribute::Pan).is_some() || self.map.offset_of(&Attribute::Tilt).is_some()
    }

    /// A camera close on it, eye and the point looked at, metres in the
    /// room: three metres towards the house, a little below, the beam
    /// leaving it in view. None for a fixture with no place.
    #[must_use]
    pub fn close_up(&self) -> Option<([f32; 3], [f32; 3])> {
        #[expect(clippy::cast_possible_truncation, reason = "metres in a room")]
        let [x, y, z] = self.place?.map(|m| m as f32);
        Some(([x + 0.8, y - 3.0, z - 1.0], [x, y, z - 0.8]))
    }
}

/// What a channel drives, as the tester groups it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Dimmer,
    Colour,
    ColourWheel,
    Gobo,
    Position,
    Beam,
    Strobe,
    Other,
}

impl Group {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Group::Dimmer => "Dimmer",
            Group::Colour => "Colour",
            Group::ColourWheel => "Colour wheel",
            Group::Gobo => "Gobo",
            Group::Position => "Position",
            Group::Beam => "Beam",
            Group::Strobe => "Strobe",
            Group::Other => "Other channels",
        }
    }
}

/// One control: the attribute it sets and its channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub attr: Attribute,
    pub offset: u16,
    pub label: String,
    pub kind: Kind,
    /// For an attribute a several-lamp fixture repeats: the lamp whose
    /// copy (at `offset`) it sets alone, or `None` for every copy at once.
    pub lamp: Option<u8>,
}

/// How a control is played.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A fader, 0 to 1.
    Level,
    /// An emitter's fader, in its colour.
    Emitter(ColorChannel),
    /// A wheel's slots as buttons.
    Wheel(Vec<Slot>),
    /// Pan and tilt as a pad, in degrees; `fine` when the mode has 16 bits.
    Pad { fine: bool },
    /// A raw byte, 0 to 255 (a channel the vocabulary doesn't name).
    Byte,
}

/// What each channel of one fixture is held at.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tester {
    pub values: BTreeMap<Attribute, f32>,
    /// A channel set by hand to a byte, over its attribute's value.
    pub raw: BTreeMap<u16, u8>,
    /// One lamp's copy of a repeated attribute, by its channel, over the
    /// attribute's value (which every copy takes).
    pub at: BTreeMap<u16, f32>,
}

impl Tester {
    /// Home: full, open white (the white emitter alone where there is one,
    /// else red, green and blue), the wheels open, pan and tilt in the
    /// middle, everything else where its mode rests it.
    #[must_use]
    pub fn home(fixture: &TestedFixture) -> Tester {
        let white = fixture
            .map
            .offset_of(&Attribute::ColorAdd {
                channel: ColorChannel::White,
            })
            .is_some();
        let mut values = BTreeMap::new();
        for (offset, attr) in &fixture.map.channels {
            let rest = fixture
                .rest
                .iter()
                .find(|(o, _)| o == offset)
                .map(|(_, byte)| dmx_encode::attribute_value_of_byte(&fixture.map, attr, *byte));
            let value = match attr {
                Attribute::Dimmer => 1.0,
                Attribute::ColorAdd {
                    channel: ColorChannel::White,
                } => 1.0,
                Attribute::ColorAdd {
                    channel: ColorChannel::Red | ColorChannel::Green | ColorChannel::Blue,
                } if !white => 1.0,
                Attribute::ColorAdd { .. } => 0.0,
                Attribute::ColorWheel { .. } => fixture
                    .colour_wheel
                    .iter()
                    .find(|slot| open(&slot.name))
                    .map_or(0.0, |slot| slot.value),
                Attribute::GoboWheel { .. } => fixture.gobos.iter().find(|slot| open(&slot.name)).map_or(0.0, |slot| slot.value),
                Attribute::Pan | Attribute::Tilt | Attribute::PanFine | Attribute::TiltFine => 0.0,
                Attribute::Custom(_) => {
                    continue;
                }
                Attribute::Zoom | Attribute::Focus | Attribute::Iris | Attribute::Strobe => rest.unwrap_or(0.0),
            };
            if !matches!(attr, Attribute::PanFine | Attribute::TiltFine) {
                values.insert(attr.clone(), value);
            }
        }
        // A channel the vocabulary doesn't name rests where its mode says.
        let raw = fixture
            .map
            .channels
            .iter()
            .filter(|(_, attr)| matches!(attr, Attribute::Custom(_)))
            .map(|(offset, _)| (*offset, fixture.rest.iter().find(|(o, _)| o == offset).map_or(0, |(_, byte)| *byte)))
            .collect();
        Tester {
            values,
            raw,
            at: BTreeMap::new(),
        }
    }

    /// `attr`'s value now (0 when it isn't held).
    #[must_use]
    pub fn value(&self, attr: &Attribute) -> f32 {
        self.values.get(attr).copied().unwrap_or(0.0)
    }

    /// The value of `attr`'s copy at `offset`: its own, else every copy's.
    #[must_use]
    pub fn value_at(&self, offset: u16, attr: &Attribute) -> f32 {
        self.at.get(&offset).copied().unwrap_or_else(|| self.value(attr))
    }

    /// Only the copy of an attribute at `offset` (one lamp's) at `value`,
    /// 0 to 1; a byte set by hand there gives way.
    pub fn set_at(&mut self, offset: u16, value: f32) {
        let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        self.at.insert(offset, value);
        self.raw.remove(&offset);
    }

    /// `attr` at `value`, kept in its range (pan and tilt in degrees from
    /// the middle, the rest 0 to 1); a byte set by hand on its channels
    /// gives way.
    pub fn set(&mut self, fixture: &TestedFixture, attr: &Attribute, value: f32) {
        let value = if value.is_finite() { value } else { 0.0 };
        let value = match attr {
            Attribute::Pan => value.clamp(-PAN_HALF, PAN_HALF),
            Attribute::Tilt => value.clamp(-TILT_HALF, TILT_HALF),
            _ => value.clamp(0.0, 1.0),
        };
        self.values.insert(attr.clone(), value);
        let fine = match attr {
            Attribute::Pan => Some(Attribute::PanFine),
            Attribute::Tilt => Some(Attribute::TiltFine),
            _ => None,
        };
        for (offset, each) in &fixture.map.channels {
            if each == attr || fine.as_ref() == Some(each) {
                self.raw.remove(offset);
                self.at.remove(offset);
            }
        }
    }

    /// The channel at `offset` at `byte`, over its attribute's value.
    pub fn set_raw(&mut self, offset: u16, byte: u8) {
        self.raw.insert(offset, byte);
        self.at.remove(&offset);
    }

    /// The press that holds `fixture` at this: a lamp's own value goes as
    /// its channel's byte, through the mode as the attribute's would.
    #[must_use]
    pub fn action(&self, fixture: &TestedFixture) -> PlaybackAction {
        let lamps = self.at.iter().filter_map(|(offset, value)| {
            let (_, attr) = fixture.map.channels.iter().find(|(o, _)| o == offset)?;
            Some((*offset, dmx_encode::encode_attribute_byte(&fixture.map, attr, *value)))
        });
        let mut raw: BTreeMap<u16, u8> = lamps.collect();
        raw.extend(self.raw.iter().map(|(offset, byte)| (*offset, *byte)));
        PlaybackAction::TestFixture {
            chan: fixture.chan,
            values: self.values.iter().map(|(attr, value)| (attr.clone(), *value)).collect(),
            raw: raw.into_iter().collect(),
        }
    }

    /// Every channel's byte as it goes out, by offset.
    #[must_use]
    pub fn bytes(&self, fixture: &TestedFixture) -> Vec<(u16, u8)> {
        let PlaybackAction::TestFixture { values, raw, .. } = self.action(fixture) else {
            return Vec::new();
        };
        bytes(&fixture.map, &fixture.rest, &FixtureTest { values, raw })
    }
}

/// What `test` puts on the wire through `map`, every channel of its
/// footprint by offset: where the mode rests it, each value through the
/// mode (curves, 16-bit pan and tilt) as the show's output does, then the
/// bytes set by hand.
#[must_use]
pub fn bytes(map: &ChannelMap, rest: &[(u16, u8)], test: &FixtureTest) -> Vec<(u16, u8)> {
    let footprint = map
        .footprint
        .max(map.channels.iter().map(|(offset, _)| offset + 1).max().unwrap_or(0));
    let mut out: Vec<u8> = (0..footprint)
        .map(|offset| rest.iter().find(|(o, _)| *o == offset).map_or(0, |(_, byte)| *byte))
        .collect();
    for (attr, value) in &test.values {
        dmx_encode::each_byte(map, attr, *value, |offset, byte| {
            if let Some(slot) = out.get_mut(usize::from(offset)) {
                *slot = byte;
            }
        });
    }
    for (offset, byte) in &test.raw {
        if let Some(slot) = out.get_mut(usize::from(*offset)) {
            *slot = *byte;
        }
    }
    (0..).zip(out).collect()
}

/// The strobe channels of `map` not strobing, by offset: where each rests (a
/// shutter that shuts at 0 rests open, or its lamp would go dark), one `sent`
/// has shut left shut.
#[must_use]
pub fn strobes_stopped(map: &ChannelMap, rest: &[(u16, u8)], sent: impl Fn(u16) -> Option<u8>) -> Vec<(u16, u8)> {
    let mut stopped = Vec::new();
    dmx_encode::each_byte(map, &Attribute::Strobe, 0.0, |offset, shut| {
        let rests = rest.iter().find(|(at, _)| *at == offset).map_or(shut, |(_, byte)| *byte);
        stopped.push((offset, if sent(offset) == Some(shut) { shut } else { rests }));
    });
    stopped
}

/// The gobo slots of a mode like `map`: the uncharted wheel ([`GOBO_SLOTS`]
/// a [`GOBO_STEP`] apart), every beam palette that sets a gobo wheel this
/// mode has naming the slot it lands on (or one of its own), in value
/// order. Empty for a mode with no gobo wheel.
fn gobo_slots(palettes: &[Palette], map: &ChannelMap) -> Vec<Slot> {
    let Some(wheel) = map
        .channels
        .iter()
        .map(|(_, attr)| attr)
        .find(|attr| matches!(attr, Attribute::GoboWheel { .. }))
    else {
        return Vec::new();
    };
    let mut slots: Vec<Slot> = (0..GOBO_SLOTS)
        .map(|n| Slot {
            name: if n == 0 { "Open".to_owned() } else { format!("Gobo {n}") },
            value: dmx_encode::attribute_value_of_byte(map, wheel, n.saturating_mul(GOBO_STEP)),
            colour: String::new(),
        })
        .collect();
    let named: Vec<Slot> = palettes
        .iter()
        // A palette a machine named by its raw value ("raw: GoboWheel 0
        // 10%") names no gobo.
        .filter(|palette| !palette.name.starts_with("raw:"))
        .filter_map(|palette| match &palette.body {
            Body::Beam(beam) => beam
                .values
                .iter()
                .find(|(attr, _)| matches!(attr, Attribute::GoboWheel { .. }) && map.offset_of(attr).is_some())
                .map(|(_, value)| Slot {
                    name: palette.name.clone(),
                    value: *value,
                    colour: String::new(),
                }),
            _ => None,
        })
        .collect();
    // A palette within half a step of a slot is that slot.
    let half = f32::from(GOBO_STEP) / 2.0 / 255.0;
    for palette in named {
        match slots.iter_mut().find(|slot| (slot.value - palette.value).abs() < half) {
            Some(slot) => slot.name = palette.name,
            None => slots.push(palette),
        }
    }
    slots.sort_by(|a, b| a.value.total_cmp(&b.value));
    slots.dedup_by(|a, b| (a.value - b.value).abs() < f32::EPSILON);
    slots
}

/// A several-lamp mode's lamps: for each cell (0, the fixture's shared copy,
/// then each lamp) the repeated attributes' channels it keeps
/// ([`dmx_encode::table::keep_cell`], the rule the show's output narrows a
/// lamp's record by). Empty for a mode that repeats nothing.
fn lamps_of(map: &ChannelMap) -> Vec<(u8, Vec<(u16, Attribute)>)> {
    let mut counts: Vec<(&Attribute, u8)> = Vec::new();
    for (_, attr) in &map.channels {
        match counts.iter_mut().find(|(a, _)| *a == attr) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => counts.push((attr, 1)),
        }
    }
    let repeated: Vec<&Attribute> = counts.iter().filter(|(_, n)| *n > 1).map(|(a, _)| *a).collect();
    let most = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    if repeated.is_empty() {
        return Vec::new();
    }
    (0..=most)
        .filter_map(|cell| {
            let mut narrowed = map.clone();
            dmx_encode::table::keep_cell(&mut narrowed, cell);
            let channels: Vec<(u16, Attribute)> = narrowed.channels.into_iter().filter(|(_, attr)| repeated.contains(&attr)).collect();
            (!channels.is_empty()).then_some((cell, channels))
        })
        .collect()
}

/// The words two names share from the start, a last "Light", "Lamp" or
/// "Cell" left off ("Tower 1 Light 1" and "Tower 1 Light 2": "Tower 1"); the
/// first name when they share none.
fn shared_words(one: &str, other: &str) -> String {
    let shared: Vec<&str> = one
        .split_whitespace()
        .zip(other.split_whitespace())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect();
    let words = match shared.split_last() {
        Some((last, rest)) if ["Light", "Lamp", "Cell"].contains(last) => rest,
        _ => &shared[..],
    };
    if words.is_empty() { one.to_owned() } else { words.join(" ") }
}

/// Whether a slot's name says it's open (no colour, no gobo).
fn open(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("open") || name == "white" || name == "no gobo"
}

/// The words for the channel at `offset` of `map` (`Channel 9` where the
/// mode drives nothing there).
#[must_use]
pub fn channel_label(map: &ChannelMap, offset: u16) -> String {
    map.channels
        .iter()
        .find(|(o, _)| *o == offset)
        .map_or_else(|| format!("Channel {}", offset + 1), |(_, attr)| label(attr))
}

/// A channel's words.
fn label(attr: &Attribute) -> String {
    match attr {
        Attribute::Dimmer => "Dimmer".to_owned(),
        Attribute::ColorAdd { channel } => colour_name(*channel).to_owned(),
        Attribute::ColorWheel { slot } | Attribute::GoboWheel { slot } if *slot > 0 => format!("Wheel {}", slot + 1),
        Attribute::ColorWheel { .. } => "Colour wheel".to_owned(),
        Attribute::GoboWheel { .. } => "Gobo wheel".to_owned(),
        Attribute::Zoom => "Zoom".to_owned(),
        Attribute::Focus => "Focus".to_owned(),
        Attribute::Iris => "Iris".to_owned(),
        Attribute::Strobe => "Strobe".to_owned(),
        Attribute::Pan => "Pan".to_owned(),
        Attribute::Tilt => "Tilt".to_owned(),
        Attribute::PanFine => "Pan fine".to_owned(),
        Attribute::TiltFine => "Tilt fine".to_owned(),
        Attribute::Custom(name) => name.to_string(),
    }
}

/// An emitter's name.
#[must_use]
pub const fn colour_name(channel: ColorChannel) -> &'static str {
    match channel {
        ColorChannel::Red => "Red",
        ColorChannel::Green => "Green",
        ColorChannel::Blue => "Blue",
        ColorChannel::White => "White",
        ColorChannel::Amber => "Amber",
        ColorChannel::Uv => "UV",
        ColorChannel::Lime => "Lime",
    }
}

/// An emitter's colour on screen, CSS.
#[must_use]
pub const fn colour_css(channel: ColorChannel) -> &'static str {
    match channel {
        ColorChannel::Red => "#ff3b3b",
        ColorChannel::Green => "#2fd45a",
        ColorChannel::Blue => "#3b7bff",
        ColorChannel::White => "#f2f2f2",
        ColorChannel::Amber => "#ffb02e",
        ColorChannel::Uv => "#8a4bff",
        ColorChannel::Lime => "#b6ff3b",
    }
}

#[cfg(test)]
mod tests;
