//! The patch as the encoder reads it: per console channel, the addresses a
//! fixture's bytes go to, its mode's channel map and its output profile.
//!
//! Moved from old Studio's `ignition-viz` (`venue.rs`: `Patch`,
//! `PatchTable`, `keep_cell`, `address_gaps`; `fixture_library.rs`: the
//! document path of `profile_for`), with its inputs changed to the
//! rewrite's: a table is built from the project's `patch::Patch` and
//! `fixture::FixtureLibrary` ([`PatchTable::from_patch`]), or from a venue's
//! own records and the fixture documents ([`PatchTable::from_venue`], what
//! the old visualizer did, for tests against the shipped venues). The old
//! hand-written fallback table (`channel_map.rs`) isn't carried: every
//! fixture of the shipped venues resolves to a document
//! (`light-fixture`'s `library_covers_the_venues`), and a fixture with
//! neither stays dark, as it did when the table had no arm for it.

use std::collections::{BTreeMap, HashMap};

use fixture::{Attribute, ChanId, ChannelMap, FixtureLibrary};
use patch::DmxAddress;
use serde::Deserialize;

use crate::profile::{ColorWheelSlot, FixtureProfile};

/// One patched fixture: its start address and its personality's layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Patched {
    /// The primary address.
    pub address: DmxAddress,
    /// Every further address the fixture is multipatched to.
    // r[impl files.venue.multipatch]
    pub mirrors: Vec<DmxAddress>,
    pub map: ChannelMap,
    /// The output-side profile: emitters, wheel, preference, space, defaults.
    pub profile: FixtureProfile,
    /// For one record of a fixture patched lamp by lamp: its lamp
    /// number and the attributes that are this lamp's own (the ones the
    /// chart repeats). Lamp 0 is the fixture itself: its level, strobe
    /// and shared colour, and none of the repeated channels.
    pub cell: Option<(u8, Vec<Attribute>)>,
}

impl Patched {
    /// The primary address followed by every mirror — where a frame's
    /// bytes for this fixture go.
    // r[impl files.venue.multipatch] - the patch expands to all addresses
    pub fn addresses(&self) -> impl Iterator<Item = &DmxAddress> {
        std::iter::once(&self.address).chain(self.mirrors.iter())
    }
}

/// The patch, by console channel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PatchTable {
    by_chan: BTreeMap<ChanId, Patched>,
    /// Each fixture's emitters from its own (lamp-narrowed) map, made
    /// once: what an RGB triple is solved onto.
    emitters: BTreeMap<ChanId, crate::profile::FixtureEmitters>,
}

/// A fixture type's mode as an output profile: its map, its emitters
/// (typical ones for its colour channels) and the type's colour wheel, each
/// slot's colour read from its name (`light_fixture::wheel::named_colour`).
#[must_use]
pub fn profile_of(fixture_type: &fixture::FixtureType, mode: &fixture::Mode) -> FixtureProfile {
    let wheel = fixture_type
        .colour
        .wheel
        .iter()
        .filter_map(|slot| {
            let by = if slot.colour.is_empty() { &slot.name } else { &slot.colour };
            let (x, y) = light_fixture::wheel::named_colour(by)?;
            Some(ColorWheelSlot::xy(&slot.name, slot.value, x, y))
        })
        .collect();
    FixtureProfile::from_channel_map(mode.channels.clone())
        .with_wheel(wheel)
        .with_rest(&mode.rest)
        .with_strobes(mode.strobes.clone())
}

impl PatchTable {
    /// A table holding these entries.
    #[must_use]
    pub fn from_entries(entries: impl IntoIterator<Item = (ChanId, Patched)>) -> Self {
        let by_chan: BTreeMap<ChanId, Patched> = entries.into_iter().collect();
        let emitters = by_chan
            .iter()
            .filter_map(|(chan, p)| Some((*chan, crate::profile::FixtureEmitters::from_channel_map(&p.map)?)))
            .collect();
        Self { by_chan, emitters }
    }

    /// The emitters of fixture `chan`'s own map, if it mixes colour.
    #[must_use]
    pub fn emitters_of(&self, chan: ChanId) -> Option<&crate::profile::FixtureEmitters> {
        self.emitters.get(&chan)
    }

    /// The project's patch: every fixture with an address, a type in
    /// `library` and that mode. The first address is the primary, the
    /// rest mirrors. A fixture unpatched, or of a type or mode the library
    /// lacks, is left out (it stays dark; `Patch::problems` reports it).
    #[must_use]
    pub fn from_patch(patch: &patch::Patch, library: &FixtureLibrary) -> Self {
        let entries = patch.fixtures().filter_map(|patched| {
            let (address, mirrors) = patched.addresses.split_first()?;
            let fixture_type = library.get(&patched.fixture.fixture_type)?;
            let mode = fixture_type.modes.get(&patched.fixture.mode)?;
            let mut profile = profile_of(fixture_type, mode);
            // A lamp of a fixture patched lamp by lamp keeps its own
            // channels, as a venue's record does (`from_venue`).
            let cell = patched.cell.map(|cell| (cell, keep_cell(&mut profile.map, cell)));
            Some((
                patched.fixture.chan,
                Patched {
                    address: *address,
                    mirrors: mirrors.to_vec(),
                    map: profile.map.clone(),
                    profile,
                    cell,
                },
            ))
        });
        Self::from_entries(entries)
    }

    /// A venue's own fixture records (`fixtures.json`), each resolved
    /// through the fixture documents in `library` as old Studio's
    /// visualizer did (`PatchTable::build`): the model string (or
    /// `wired_as`) names the type, the room's address spacing picks its
    /// mode, a lamp of a several-lamp fixture keeps its own channels.
    #[must_use]
    pub fn from_venue(records: &[VenueFixture], library: &light_fixture::Library) -> Self {
        let gaps = address_gaps(records);
        let entries = records.iter().zip(gaps).filter_map(|(record, gap)| {
            let chan = record.chan?;
            let address = record.address()?;
            let mut profile = if record.wired_as.is_empty() {
                profile_for(
                    library,
                    record.manufacturer.as_deref().unwrap_or(""),
                    record.model.as_deref().unwrap_or(""),
                    &record.mode,
                    gap,
                )?
            } else {
                profile_for(library, "", &record.wired_as, &record.mode, gap)?
            };
            let cell = record.cell.map(|cell| (cell, keep_cell(&mut profile.map, cell)));
            Some((
                chan,
                Patched {
                    address,
                    mirrors: record.mirrors.clone(),
                    map: profile.map.clone(),
                    profile,
                    cell,
                },
            ))
        });
        Self::from_entries(entries)
    }

    /// The patch for console channel `chan`.
    #[must_use]
    pub fn by_chan(&self, chan: ChanId) -> Option<&Patched> {
        self.by_chan.get(&chan)
    }

    /// Every patched `(chan, patch)`, by channel.
    pub fn iter(&self) -> impl Iterator<Item = (ChanId, &Patched)> {
        self.by_chan.iter().map(|(chan, patched)| (*chan, patched))
    }

    /// How many fixtures are patched.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_chan.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_chan.is_empty()
    }

    /// Every universe a patched fixture's bytes reach, in order.
    #[must_use]
    pub fn universes(&self) -> Vec<u16> {
        let mut universes: Vec<u16> = self.by_chan.values().flat_map(|p| p.addresses().map(|a| a.universe)).collect();
        universes.sort_unstable();
        universes.dedup();
        universes
    }

    /// The rest value of every attribute of every patched fixture — the
    /// floor a released attribute falls to and what cue zero establishes.
    // r[impl playback.defaults] - the defaults map for the patched rig
    #[must_use]
    pub fn defaults(&self) -> HashMap<(ChanId, Attribute), f32> {
        self.iter()
            .flat_map(|(chan, patch)| {
                patch
                    .profile
                    .defaults
                    .iter()
                    .map(move |(attr, value)| ((chan, attr.clone()), *value))
            })
            .collect()
    }
}

/// One fixture as a venue's `fixtures.json` records it: only what the
/// patch needs (the room's geometry is the stage's).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VenueFixture {
    pub chan: Option<ChanId>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The type it is wired as, when the model string is the room's name for it.
    #[serde(default)]
    pub wired_as: String,
    /// The mode it's set to, when the record says.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub universe: Option<u16>,
    /// The 1-based start channel.
    #[serde(default)]
    pub address: Option<u16>,
    #[serde(default)]
    pub mirrors: Vec<DmxAddress>,
    /// For a fixture patched lamp by lamp, which lamp this record is.
    #[serde(default)]
    pub cell: Option<u8>,
}

impl VenueFixture {
    /// Where it is on the wire: a universe and an address both recorded
    /// (the old `FixtureRecord::dmx_address`, which reads no `patched` flag).
    #[must_use]
    pub fn address(&self) -> Option<DmxAddress> {
        Some(DmxAddress {
            universe: self.universe?,
            start_channel: self.address?,
        })
    }
}

/// The output profile for a patched fixture, from its fixture document:
/// the type the model names, in the mode `chosen` (one it has), or the one
/// the room's spacing (`gap`) says.
/// `None` for a model no document describes, or one whose chart yields
/// nothing addressable.
#[must_use]
pub fn profile_for(
    library: &light_fixture::Library,
    manufacturer: &str,
    model: &str,
    chosen: &str,
    gap: Option<u16>,
) -> Option<FixtureProfile> {
    let doc = library.find(manufacturer, model)?;
    let mode = match doc.modes.get_key_value(chosen) {
        Some((mode, _)) => mode.as_str(),
        None => doc.mode_for(model, gap)?,
    };
    let (map, _complaints) = doc.channel_map(mode);
    if map.footprint == 0 {
        return None;
    }
    let wheel: Vec<ColorWheelSlot> = doc
        .color_wheel(mode)
        .into_iter()
        .map(|slot| ColorWheelSlot::xy(&slot.name, slot.byte, slot.xy.0, slot.xy.1))
        .collect();
    Some(
        FixtureProfile::from_channel_map(map)
            .with_wheel(wheel)
            .with_rest(&doc.rest_defaults(mode))
            .with_strobes(doc.strobes(mode)),
    )
}

/// How many channels the room left before the next fixture, per fixture.
///
/// The venue records an address and never a mode, but it recorded the
/// mode anyway: a rig patched at 1, 8, 15 is saying those fixtures are
/// seven channels wide. For each patched fixture, the distance to the
/// next distinct address above it in the same universe, a mirror's as any
/// other's, or to the universe's end for the last one; the least of them
/// for a fixture with mirrors. `None` for one with no address. Two fixtures
/// on the *same* address are multipatch, not a spacing claim, so an equal
/// address is skipped.
pub fn address_gaps(records: &[VenueFixture]) -> Vec<Option<u16>> {
    let at = |record: &VenueFixture| -> Vec<DmxAddress> {
        let Some(address) = record.address() else { return Vec::new() };
        std::iter::once(address).chain(record.mirrors.iter().copied()).collect()
    };
    let mut by_universe: HashMap<u16, Vec<u16>> = HashMap::new();
    for address in records.iter().flat_map(at) {
        by_universe.entry(address.universe).or_default().push(address.start_channel);
    }
    records
        .iter()
        .map(|record| {
            at(record)
                .iter()
                .map(|address| {
                    let next = by_universe[&address.universe]
                        .iter()
                        .copied()
                        .filter(|a| *a > address.start_channel)
                        .min();
                    next.unwrap_or(513).saturating_sub(address.start_channel)
                })
                .min()
        })
        .collect()
}

/// Narrows a several-lamp fixture's map to one lamp: of every attribute
/// the chart repeats (six warm whites), only the `cell`-th stays; the
/// channels the chart has once (level, strobe) stay as they are, so a
/// lamp is drawn at the fixture's level. Returns the repeated attributes:
/// the ones that are a lamp's own.
///
/// A chart can also have a fixture-wide copy of a per-lamp channel: the
/// ZQ01334's 33ch mode is one R, G, B for the whole bar, then an R, G, B
/// per cell. An attribute that appears exactly once more than another
/// repeated attribute (red 7 times beside warm white's 6) has its first
/// copy as the fixture's own, kept by cell 0 (the fixture itself) and by
/// no lamp.
pub fn keep_cell(map: &mut ChannelMap, cell: u8) -> Vec<Attribute> {
    let mut counts: Vec<(Attribute, u8)> = Vec::new();
    for (_, attr) in &map.channels {
        match counts.iter_mut().find(|(a, _)| a == attr) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => counts.push((attr.clone(), 1)),
        }
    }
    counts.retain(|(_, n)| *n > 1);
    let shared = |count: u8| counts.iter().any(|(_, n)| n.saturating_add(1) == count);
    let mut seen: Vec<(Attribute, u8)> = Vec::new();
    map.channels.sort_by_key(|(offset, _)| *offset);
    map.channels.retain(|(_, attr)| {
        let Some(&(_, count)) = counts.iter().find(|(a, _)| a == attr) else {
            return true;
        };
        let nth = if let Some((_, n)) = seen.iter_mut().find(|(a, _)| a == attr) {
            *n = n.saturating_add(1);
            *n
        } else {
            seen.push((attr.clone(), 1));
            1
        };
        if shared(count) {
            // nth 1 is the fixture's own copy; lamp k is copy k + 1.
            nth == cell.saturating_add(1)
        } else {
            nth == cell
        }
    });
    // The encoder writes, for cell 0, only what is *not* in this list
    // (`encode`'s `scaled`): the shared copy is the fixture's own, so it
    // stays off cell 0's list, or the tower never sends its bar colour.
    let own: Vec<bool> = counts.iter().map(|(_, n)| cell == 0 && shared(*n)).collect();
    counts.into_iter().zip(own).filter(|(_, own)| !own).map(|((a, _), _)| a).collect()
}
