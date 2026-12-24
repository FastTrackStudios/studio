//! The patch: where each fixture of a show is on the wire and in the room,
//! its groups, and the named points the movers focus on. Values and pure
//! functions, so the patch sheet, the encoder, the stage and every test
//! agree on who is at which address.
//!
//! - [`Vec3`], [`Quat`], [`Placement`], [`DmxAddress`], [`PatchEntry`]:
//!   moved here from `lighting-vocabulary` (old `ignition-proto`), with
//!   the same JSON.
//! - [`Group`], [`Selection`], [`Where`], [`Order`], [`Axis`], [`Cmp`],
//!   [`Dir`]: moved here from `light-patch`; resolving a selection against
//!   the rig stays there (`light_patch::selection::resolve`).
//! - [`Patch`]: every fixture with its addresses, placement, label and
//!   gel, the groups, the focus points, and the venue's name.
//! - [`PatchAction`] and [`Patch::apply`]: what can be done to it and when
//!   it's refused.
//!
//! **The addressing rule**, from the old spec (`docs/lighting/spec/
//! patch.md`) and the Daslight writer's check (`daslight/src/patch.rs`,
//! `Patch::check`): a fixture's span starts at 1 or more and ends by 512,
//! and two spans in one universe that overlap are a **conflict**. An
//! address past the universe is always refused. A conflict is refused too,
//! unless the action says `force` (`r[patch.conflict]`: "a patch is often
//! briefly wrong on the way to being right", so it may be kept, and
//! [`Patch::conflicts`] reports it on both fixtures). A venue read from
//! disk keeps whatever conflicts it has, reported, never dropped.
//!
//! **Unpatched** fixtures have no address and stay in the show, in their
//! groups (`r[patch.unpatched]`). A fixture may have several addresses
//! (`r[patch.multipatch]`): four house pars on one address are one
//! fixture in the show and four on the wire.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod selection;
mod space;

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use fixture::{Fixture, FixtureError, FixtureLibrary};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A fixture's channel number (the `fixture` contract's).
pub type ChanId = fixture::ChanId;
pub use selection::{Axis, Cmp, Dir, Order, Selection, Where};
pub use space::{DmxAddress, PatchEntry, Placement, Quat, Vec3};

/// Channels in a universe.
pub const UNIVERSE: u16 = fixture::UNIVERSE;

/// A named, reusable, **ordered** set of fixtures: an Eos group, a grandMA3
/// group pool entry (moved from `light-patch/src/group.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
// r[impl groups.order-is-data] - membership is an ordered Vec, not a set
// r[impl groups.order-is-stable]
pub struct Group {
    pub name: String,
    pub chans: Vec<ChanId>,
}

/// Finds a group by exact name: case-sensitive, matching Eos's own group
/// labels verbatim.
#[must_use]
pub fn find_group<'a>(groups: &'a [Group], name: &str) -> Option<&'a Group> {
    groups.iter().find(|g| g.name == name)
}

/// A named point in the room that movers focus on (a "position" palette:
/// the drum riser, the lectern), in the venue's metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FocusPoint {
    pub name: String,
    pub at: Vec3,
}

/// One fixture of the show, as the patch sheet has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Patched {
    pub fixture: Fixture,
    /// Where it is on the wire; empty is unpatched, several is a multipatch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<DmxAddress>,
    /// How it's hung; `None` for one not placed in the room yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// The operator's own words for it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gel: String,
    /// What a `Tag` selection matches: `mover`, `wash`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// One lamp of a fixture patched lamp by lamp (a bar of five cells is
    /// five records at one address): this record drives lamp `cell`'s own
    /// channels only, lamp 0 the fixture's shared ones. `None`: the whole
    /// fixture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<u8>,
}

impl Patched {
    /// An unpatched, unplaced fixture.
    pub fn new(fixture: Fixture) -> Patched {
        Patched {
            fixture,
            addresses: Vec::new(),
            placement: None,
            label: String::new(),
            gel: String::new(),
            tags: Vec::new(),
            cell: None,
        }
    }
}

/// Two fixtures whose spans overlap in one universe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    pub universe: u16,
    pub first: ChanId,
    pub second: ChanId,
}

/// A fixture's span on the wire: `start..=end`, 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    universe: u16,
    start: u16,
    end: u16,
}

impl Span {
    fn overlaps(self, other: Span) -> bool {
        self.universe == other.universe && self.start <= other.end && other.start <= self.end
    }
}

/// The show's patch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Patch {
    /// The venue it was made for: `norco`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub venue: String,
    #[serde(default)]
    fixtures: BTreeMap<ChanId, Patched>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<Group>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    focus_points: Vec<FocusPoint>,
    /// What this venue calls each of a profile's roles (`Key` is the front
    /// wash here): the venue's `profile.json`. A patch saved before this
    /// binds none.
    #[serde(default, skip_serializing_if = "Bindings::is_empty")]
    bindings: Bindings,
}

/// A venue's binding of a profile's roles (old `VenueProfile`, the
/// playable part): each role's fixtures, and the focus point, area and
/// canvas each role-named one is here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bindings {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<String, Selection>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focus: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub areas: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub canvases: BTreeMap<String, String>,
}

impl Bindings {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty() && self.focus.is_empty() && self.areas.is_empty() && self.canvases.is_empty()
    }
}

impl Patch {
    /// A patch from what a venue's files hold. Nothing is refused here: a
    /// venue loads with its conflicts and unknown types, and the sheet
    /// reports them ([`Patch::conflicts`], [`Patch::problems`]). A second
    /// fixture with one channel number replaces the first.
    pub fn from_parts(
        venue: impl Into<String>,
        fixtures: impl IntoIterator<Item = Patched>,
        groups: impl IntoIterator<Item = Group>,
        focus_points: impl IntoIterator<Item = FocusPoint>,
    ) -> Patch {
        Patch {
            venue: venue.into(),
            fixtures: fixtures.into_iter().map(|patched| (patched.fixture.chan, patched)).collect(),
            groups: groups.into_iter().collect(),
            focus_points: focus_points.into_iter().collect(),
            bindings: Bindings::default(),
        }
    }

    /// This patch as its own actions can make it (what a venue's files may
    /// not be: [`Patch::from_parts`] refuses nothing), and what that took,
    /// in words: each group holding only fixtures patched (a venue's group
    /// may name one whose type wasn't known), and one group of a name (the
    /// first kept).
    #[must_use]
    pub fn buildable(&self) -> (Patch, Vec<String>) {
        let mut next = self.clone();
        let mut notes = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        next.groups.retain(|group| {
            let again = seen.contains(&group.name);
            if again {
                notes.push(alloc::format!("a second group {} left out (the first kept)", group.name));
            } else {
                seen.push(group.name.clone());
            }
            !again
        });
        for group in &mut next.groups {
            let before = group.chans.len();
            group.chans.retain(|chan| self.fixtures.contains_key(chan));
            if group.chans.len() < before {
                notes.push(alloc::format!(
                    "group {} holds {} fixtures not patched, left out of it",
                    group.name,
                    before - group.chans.len()
                ));
            }
        }
        (next, notes)
    }

    /// This patch binding the profile's roles as `bindings` says, or why
    /// it's refused: a role with no name. The rule of the `SetBindings`
    /// action `features/lighting/WIRING.md` asks for.
    pub fn set_bindings(&self, bindings: &Bindings) -> Result<Patch, PatchError> {
        let roles = bindings
            .roles
            .keys()
            .chain(bindings.focus.keys())
            .chain(bindings.areas.keys())
            .chain(bindings.canvases.keys());
        if roles.into_iter().any(|role| role.trim().is_empty()) {
            return Err(PatchError::UnnamedRole);
        }
        let mut next = self.clone();
        next.bindings.clone_from(bindings);
        Ok(next)
    }

    #[must_use]
    pub fn get(&self, chan: ChanId) -> Option<&Patched> {
        self.fixtures.get(&chan)
    }

    /// Every fixture, by channel number.
    pub fn fixtures(&self) -> impl Iterator<Item = &Patched> {
        self.fixtures.values()
    }

    /// The lamps of the fixtures whose own records (lamp 0, the master) are
    /// among `chans`: every record patched lamp by lamp (`cell` from 1) at
    /// the same first address as one of them, by channel number.
    #[must_use]
    pub fn lamps_of(&self, chans: &[ChanId]) -> Vec<ChanId> {
        let masters: Vec<&DmxAddress> = chans
            .iter()
            .filter_map(|chan| self.fixtures.get(chan))
            .filter(|p| p.cell == Some(0))
            .filter_map(|p| p.addresses.first())
            .collect();
        self.fixtures
            .values()
            .filter(|p| p.cell.is_some_and(|cell| cell > 0) && p.addresses.first().is_some_and(|a| masters.contains(&a)))
            .map(|p| p.fixture.chan)
            .collect()
    }

    /// The masters (lamp 0's records) of the lamps among `chans`.
    #[must_use]
    pub fn masters_of(&self, chans: &[ChanId]) -> Vec<ChanId> {
        let lamps: Vec<&DmxAddress> = chans
            .iter()
            .filter_map(|chan| self.fixtures.get(chan))
            .filter(|p| p.cell.is_some_and(|cell| cell > 0))
            .filter_map(|p| p.addresses.first())
            .collect();
        self.fixtures
            .values()
            .filter(|p| p.cell == Some(0) && p.addresses.first().is_some_and(|a| lamps.contains(&a)))
            .map(|p| p.fixture.chan)
            .collect()
    }

    /// The rig, compact ([`RigRead`]), its channel layouts from `library`.
    #[must_use]
    pub fn rig_read(&self, library: &FixtureLibrary) -> RigRead {
        let fixtures = self
            .fixtures
            .values()
            .map(|p| {
                let mode = library.check_fixture(&p.fixture).ok();
                RigFixture {
                    chan: p.fixture.chan,
                    name: p.fixture.name.clone(),
                    fixture_type: p.fixture.fixture_type.clone(),
                    mode: p.fixture.mode.clone(),
                    addresses: p.addresses.clone(),
                    channels: mode.map(|m| m.channels.channels.clone()).unwrap_or_default(),
                    footprint: mode.map(|m| m.channels.footprint),
                    placement: p.placement.clone(),
                    groups: self
                        .groups
                        .iter()
                        .filter(|g| g.chans.contains(&p.fixture.chan))
                        .map(|g| g.name.clone())
                        .collect(),
                    cell: p.cell,
                }
            })
            .collect();
        RigRead {
            venue: self.venue.clone(),
            fixtures,
            groups: self.groups.clone(),
            focus_points: self.focus_points.clone(),
        }
    }

    /// How each group (with a fixture) stands to the others, in the patch's
    /// order: what an agent choosing groups that don't light the same
    /// fixtures twice needs, without intersecting channel lists.
    #[must_use]
    pub fn relations(&self) -> Vec<GroupRelations> {
        let groups: Vec<&Group> = self.groups.iter().filter(|g| !g.chans.is_empty()).collect();
        let names = |pick: &dyn Fn(&Group) -> bool| -> Vec<String> { groups.iter().filter(|g| pick(g)).map(|g| g.name.clone()).collect() };
        let inside = |a: &[ChanId], b: &[ChanId]| a.iter().all(|c| b.contains(c));
        groups
            .iter()
            .map(|group| {
                let other = |g: &Group| g.name != group.name;
                let masters = self.masters_of(&group.chans);
                let lamps = self.lamps_of(&group.chans);
                let missing = |of: &[ChanId]| of.iter().any(|c| !group.chans.contains(c));
                GroupRelations {
                    name: group.name.clone(),
                    covers: names(&|g| other(g) && inside(&g.chans, &group.chans)),
                    within: names(&|g| other(g) && inside(&group.chans, &g.chans) && !inside(&g.chans, &group.chans)),
                    overlaps: names(&|g| {
                        other(g)
                            && g.chans.iter().any(|c| group.chans.contains(c))
                            && !inside(&g.chans, &group.chans)
                            && !inside(&group.chans, &g.chans)
                    }),
                    needs_master: if missing(&masters) {
                        names(&|g| other(g) && masters.iter().all(|m| g.chans.contains(m)) && !masters.is_empty())
                    } else {
                        Vec::new()
                    },
                    lamps_in: if missing(&lamps) {
                        names(&|g| other(g) && !lamps.is_empty() && inside(&g.chans, &lamps))
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect()
    }

    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    #[must_use]
    pub fn focus_points(&self) -> &[FocusPoint] {
        &self.focus_points
    }

    /// What this venue calls each of a profile's roles.
    #[must_use]
    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Whether any fixture is of the type `name` (so removing it from the
    /// library would leave that fixture with no type).
    #[must_use]
    pub fn uses_type(&self, library: &FixtureLibrary, name: &str) -> bool {
        let Some(wanted) = library.get(name) else { return false };
        self.fixtures
            .values()
            .any(|p| library.get(&p.fixture.fixture_type).is_some_and(|t| t.name == wanted.name))
    }

    /// Every span on the wire with its fixture; a fixture whose type or
    /// mode isn't known has none.
    /// Whether `a` and `b` are lamps of one fixture: the same type and
    /// mode at the same address, one of them a lamp. They share their
    /// channels by design, so they are no conflict.
    fn lamps_of_one(&self, a: ChanId, b: ChanId) -> bool {
        let (Some(a), Some(b)) = (self.fixtures.get(&a), self.fixtures.get(&b)) else {
            return false;
        };
        (a.cell.is_some() || b.cell.is_some())
            && a.fixture.fixture_type == b.fixture.fixture_type
            && a.fixture.mode == b.fixture.mode
            && a.addresses.first() == b.addresses.first()
    }

    fn spans(&self, library: &FixtureLibrary) -> Vec<(ChanId, Span)> {
        self.fixtures
            .values()
            .filter_map(|p| Some((p, library.check_fixture(&p.fixture).ok()?.channels.footprint)))
            .flat_map(|(p, footprint)| {
                p.addresses.iter().map(move |address| {
                    let span = Span {
                        universe: address.universe,
                        start: address.start_channel,
                        end: address.start_channel.saturating_add(footprint).saturating_sub(1),
                    };
                    (p.fixture.chan, span)
                })
            })
            .collect()
    }

    /// Every pair of fixtures whose spans overlap in a universe, in channel
    /// order (`r[patch.conflict]`). A fixture multipatched onto itself is
    /// not a conflict.
    #[must_use]
    pub fn conflicts(&self, library: &FixtureLibrary) -> Vec<Conflict> {
        let spans = self.spans(library);
        let mut conflicts = Vec::new();
        for (i, (first, a)) in spans.iter().enumerate() {
            for (second, b) in spans.iter().skip(i + 1) {
                if first != second && a.overlaps(*b) && !self.lamps_of_one(*first, *second) {
                    conflicts.push(Conflict {
                        universe: a.universe,
                        first: *first.min(second),
                        second: *first.max(second),
                    });
                }
            }
        }
        conflicts.sort_by_key(|c| (c.first, c.second, c.universe));
        conflicts.dedup();
        conflicts
    }

    /// What occupies each of `universe`'s 512 channels (`r[patch.occupancy]`):
    /// index 0 is channel 1. On a conflict the higher channel number shows.
    #[must_use]
    pub fn occupancy(&self, library: &FixtureLibrary, universe: u16) -> Vec<Option<ChanId>> {
        let mut channels = alloc::vec![None; usize::from(UNIVERSE)];
        for (chan, span) in self.spans(library).into_iter().filter(|(_, s)| s.universe == universe) {
            for channel in span.start..=span.end.min(UNIVERSE) {
                if let Some(slot) = channels.get_mut(usize::from(channel) - 1) {
                    *slot = Some(chan);
                }
            }
        }
        channels
    }

    /// The first address in `universe` with `footprint` free channels
    /// (`r[patch.address]`: "next free address" as the default target).
    #[must_use]
    pub fn next_free(&self, library: &FixtureLibrary, universe: u16, footprint: u16) -> Option<DmxAddress> {
        let occupied = self.occupancy(library, universe);
        let footprint = usize::from(footprint.max(1));
        (0..occupied.len())
            .find(|&start| {
                occupied
                    .get(start..start + footprint)
                    .is_some_and(|run| run.iter().all(Option::is_none))
            })
            .and_then(|start| u16::try_from(start + 1).ok())
            .map(|start_channel| DmxAddress { universe, start_channel })
    }

    /// Fixtures, group members and selections that name what isn't there:
    /// a type or mode the library lacks, a group member with no fixture.
    #[must_use]
    pub fn problems(&self, library: &FixtureLibrary) -> Vec<PatchError> {
        let types = self
            .fixtures
            .values()
            .filter_map(|p| library.check_fixture(&p.fixture).err().map(PatchError::Fixture));
        let members = self.groups.iter().flat_map(|g| {
            g.chans
                .iter()
                .filter(|chan| !self.fixtures.contains_key(chan))
                .map(|&chan| PatchError::NoSuchFixture { chan })
        });
        types.chain(members).collect()
    }

    fn patched(&self, chan: ChanId) -> Result<&Patched, PatchError> {
        self.fixtures.get(&chan).ok_or(PatchError::NoSuchFixture { chan })
    }

    /// Whether `addresses` fit the wire for `fixture` (each starts at 1 or
    /// more, in a universe from 1, ends by 512) and, unless `force`,
    /// overlap no other fixture.
    fn check_addresses(
        &self,
        library: &FixtureLibrary,
        fixture: &Fixture,
        addresses: &[DmxAddress],
        force: bool,
    ) -> Result<(), PatchError> {
        let footprint = library.check_fixture(fixture)?.channels.footprint;
        for address in addresses {
            let end = u32::from(address.start_channel) + u32::from(footprint) - 1;
            if address.universe == 0 || address.start_channel == 0 || end > u32::from(UNIVERSE) {
                return Err(PatchError::PastTheUniverse {
                    chan: fixture.chan,
                    address: *address,
                    footprint,
                });
            }
        }
        if force {
            return Ok(());
        }
        let mine = addresses.iter().map(|address| Span {
            universe: address.universe,
            start: address.start_channel,
            end: address.start_channel + footprint - 1,
        });
        let others = self.spans(library);
        for span in mine {
            if let Some((with, _)) = others.iter().find(|(other, s)| *other != fixture.chan && s.overlaps(span)) {
                return Err(PatchError::Conflict {
                    chan: fixture.chan,
                    with: *with,
                    universe: span.universe,
                });
            }
        }
        Ok(())
    }

    fn check_group(&self, group: &Group) -> Result<(), PatchError> {
        if group.name.trim().is_empty() {
            return Err(PatchError::NoGroupName);
        }
        match group.chans.iter().find(|chan| !self.fixtures.contains_key(chan)) {
            Some(&chan) => Err(PatchError::NoSuchFixture { chan }),
            None => Ok(()),
        }
    }

    fn group_index(&self, name: &str) -> Result<usize, PatchError> {
        self.groups
            .iter()
            .position(|g| g.name == name)
            .ok_or_else(|| PatchError::NoSuchGroup { name: name.to_string() })
    }

    /// The patch after `action`, against the show's fixture `library`, or
    /// why it's refused.
    pub fn apply(&self, library: &FixtureLibrary, action: &PatchAction) -> Result<Patch, PatchError> {
        if let PatchAction::SetBindings { bindings } = action {
            return self.set_bindings(bindings);
        }
        let mut next = self.clone();
        match action {
            PatchAction::SetBindings { .. } => unreachable!("taken above"),
            PatchAction::AddFixture { fixture, address, force } => {
                if fixture.chan == 0 {
                    return Err(PatchError::ChannelZero);
                }
                if self.fixtures.contains_key(&fixture.chan) {
                    return Err(PatchError::ChanTaken { chan: fixture.chan });
                }
                library.check_fixture(fixture)?;
                let addresses: Vec<DmxAddress> = address.iter().copied().collect();
                self.check_addresses(library, fixture, &addresses, *force)?;
                next.fixtures.insert(
                    fixture.chan,
                    Patched {
                        addresses,
                        ..Patched::new(fixture.clone())
                    },
                );
            }
            PatchAction::AddFixtures {
                fixture,
                count,
                start,
                force,
            } => {
                // The console idiom `10@2.20`: `count` fixtures from channel
                // `fixture.chan`, addressed one after another from `start`.
                let footprint = library.check_fixture(fixture)?.channels.footprint;
                let mut step = self.clone();
                for n in 0..*count {
                    let chan = fixture.chan + n;
                    let address = DmxAddress {
                        universe: start.universe,
                        start_channel: u16::try_from(u32::from(start.start_channel) + n * u32::from(footprint)).unwrap_or(u16::MAX),
                    };
                    let one = PatchAction::AddFixture {
                        fixture: Fixture { chan, ..fixture.clone() },
                        address: Some(address),
                        force: *force,
                    };
                    step = step.apply(library, &one)?;
                }
                next = step;
            }
            PatchAction::RemoveFixture { chan } => {
                self.patched(*chan)?;
                next.fixtures.remove(chan);
                for group in &mut next.groups {
                    group.chans.retain(|c| c != chan);
                }
            }
            PatchAction::SetAddresses { chan, addresses, force } => {
                let patched = self.patched(*chan)?;
                self.check_addresses(library, &patched.fixture, addresses, *force)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.addresses.clone_from(addresses);
                }
            }
            PatchAction::SetType {
                chan,
                fixture_type,
                mode,
                force,
            } => {
                let patched = self.patched(*chan)?;
                let fixture = Fixture {
                    fixture_type: fixture_type.clone(),
                    mode: mode.clone(),
                    ..patched.fixture.clone()
                };
                self.check_addresses(library, &fixture, &patched.addresses, *force)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.fixture = fixture;
                }
            }
            PatchAction::RenumberFixture { chan, to } => {
                let patched = self.patched(*chan)?.clone();
                if *to == 0 {
                    return Err(PatchError::ChannelZero);
                }
                if to != chan && self.fixtures.contains_key(to) {
                    return Err(PatchError::ChanTaken { chan: *to });
                }
                next.fixtures.remove(chan);
                next.fixtures.insert(
                    *to,
                    Patched {
                        fixture: Fixture {
                            chan: *to,
                            ..patched.fixture.clone()
                        },
                        ..patched
                    },
                );
                for c in next.groups.iter_mut().flat_map(|g| g.chans.iter_mut()).filter(|c| *c == chan) {
                    *c = *to;
                }
            }
            PatchAction::SetName { chan, name } => {
                self.patched(*chan)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.fixture.name.clone_from(name);
                }
            }
            PatchAction::SetLabel { chan, label } => {
                self.patched(*chan)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.label.clone_from(label);
                }
            }
            PatchAction::SetGel { chan, gel } => {
                self.patched(*chan)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.gel.clone_from(gel);
                }
            }
            PatchAction::SetTags { chan, tags } => {
                self.patched(*chan)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.tags.clone_from(tags);
                }
            }
            PatchAction::SetCell { chan, cell } => {
                self.patched(*chan)?;
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.cell = *cell;
                }
            }
            PatchAction::SetPlacement { chan, placement } => {
                self.patched(*chan)?;
                if let Some(placement) = placement {
                    check_placement(*chan, placement)?;
                }
                if let Some(p) = next.fixtures.get_mut(chan) {
                    p.placement.clone_from(placement);
                }
            }
            PatchAction::AddFixtureGroup { group } => {
                self.check_group(group)?;
                if find_group(&self.groups, &group.name).is_some() {
                    return Err(PatchError::GroupNameTaken { name: group.name.clone() });
                }
                next.groups.push(group.clone());
            }
            PatchAction::SetFixtureGroup { name, chans } => {
                let at = self.group_index(name)?;
                let group = Group {
                    name: name.clone(),
                    chans: chans.clone(),
                };
                self.check_group(&group)?;
                if let Some(slot) = next.groups.get_mut(at) {
                    *slot = group;
                }
            }
            PatchAction::RenameFixtureGroup { name, to } => {
                let at = self.group_index(name)?;
                if to.trim().is_empty() {
                    return Err(PatchError::NoGroupName);
                }
                if to != name && find_group(&self.groups, to).is_some() {
                    return Err(PatchError::GroupNameTaken { name: to.clone() });
                }
                if let Some(group) = next.groups.get_mut(at) {
                    group.name.clone_from(to);
                }
            }
            PatchAction::RemoveFixtureGroup { name } => {
                let at = self.group_index(name)?;
                next.groups.remove(at);
            }
            PatchAction::MoveFixtureGroup { name, to } => {
                let at = self.group_index(name)?;
                let group = next.groups.remove(at);
                next.groups.insert((*to).min(next.groups.len()), group);
            }
            PatchAction::SetFocusPoint { point } => {
                if point.name.trim().is_empty() {
                    return Err(PatchError::NoFocusPointName);
                }
                if !(point.at.x.is_finite() && point.at.y.is_finite() && point.at.z.is_finite()) {
                    return Err(PatchError::NotFinite);
                }
                match next.focus_points.iter_mut().find(|p| p.name == point.name) {
                    Some(existing) => *existing = point.clone(),
                    None => next.focus_points.push(point.clone()),
                }
            }
            PatchAction::RemoveFocusPoint { name } => {
                let at = self
                    .focus_points
                    .iter()
                    .position(|p| &p.name == name)
                    .ok_or_else(|| PatchError::NoSuchFocusPoint { name: name.clone() })?;
                next.focus_points.remove(at);
            }
            PatchAction::SetVenue { venue } => next.venue.clone_from(venue),
        }
        Ok(next)
    }

    /// Whether the fixture types can change from `before` to `after` under
    /// this patch: every fixture whose type and mode `before` has keeps
    /// them, and still fits its addresses. Removing or replacing a type a
    /// fixture uses is the patch's to refuse (`fixture` doesn't know the
    /// fixtures); a fixture whose type was already unknown isn't asked.
    pub fn check_library(&self, before: &FixtureLibrary, after: &FixtureLibrary) -> Result<(), PatchError> {
        for patched in self.fixtures.values().filter(|p| before.check_fixture(&p.fixture).is_ok()) {
            match after.check_fixture(&patched.fixture) {
                Err(FixtureError::NoSuchType { .. }) => {
                    return Err(PatchError::TypeInUse {
                        name: patched.fixture.fixture_type.clone(),
                        chan: patched.fixture.chan,
                    });
                }
                Err(why) => return Err(why.into()),
                Ok(_) => self.check_addresses(after, &patched.fixture, &patched.addresses, true)?,
            }
        }
        Ok(())
    }
}

/// A hang is one fact: a finite position and a unit quaternion
/// (`r[patch.orientation-is-whole]`). Anything else would draw the fixture
/// bolted on at a false angle and offset every pan and tilt.
fn check_placement(chan: ChanId, placement: &Placement) -> Result<(), PatchError> {
    let (p, q) = (placement.position, placement.orientation);
    let finite = [p.x, p.y, p.z, q.w, q.x, q.y, q.z].iter().all(|v| v.is_finite());
    let norm = q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z;
    if !finite {
        return Err(PatchError::NotFinite);
    }
    if (norm - 1.0).abs() > 1e-3 {
        return Err(PatchError::NotARotation { chan });
    }
    Ok(())
}

/// Everything anyone can do to a patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PatchAction {
    /// Add a fixture to the show, at an address or unpatched.
    AddFixture {
        fixture: Fixture,
        #[serde(default)]
        address: Option<DmxAddress>,
        /// Keep it even if it overlaps another (reported as a conflict).
        #[serde(default)]
        force: bool,
    },
    /// The console's `10@2.20`: `count` fixtures numbered from
    /// `fixture.chan`, addressed back to back from `start`.
    AddFixtures {
        fixture: Fixture,
        count: u32,
        start: DmxAddress,
        #[serde(default)]
        force: bool,
    },
    /// Take a fixture out of the show (and out of its groups).
    RemoveFixture { chan: ChanId },
    /// Put a fixture on the wire at these addresses; none unpatches it and
    /// keeps it in the show.
    SetAddresses {
        chan: ChanId,
        addresses: Vec<DmxAddress>,
        #[serde(default)]
        force: bool,
    },
    /// Change a fixture's type or mode, keeping its addresses.
    SetType {
        chan: ChanId,
        fixture_type: String,
        mode: String,
        #[serde(default)]
        force: bool,
    },
    /// Give a fixture another channel number (its groups follow).
    RenumberFixture { chan: ChanId, to: ChanId },
    /// Name a fixture.
    SetName { chan: ChanId, name: String },
    /// Write a fixture's label.
    SetLabel { chan: ChanId, label: String },
    /// Write the gel in a fixture.
    SetGel { chan: ChanId, gel: String },
    /// Give a fixture these tags, and no others.
    SetTags { chan: ChanId, tags: Vec<String> },
    /// Make a record one lamp of a fixture patched lamp by lamp (`None`:
    /// the whole fixture).
    SetCell {
        chan: ChanId,
        #[serde(default)]
        cell: Option<u8>,
    },
    /// Hang a fixture somewhere in the room, or take it down.
    SetPlacement {
        chan: ChanId,
        #[serde(default)]
        placement: Option<Placement>,
    },
    /// Add a group of fixtures. Its name mustn't be taken.
    AddFixtureGroup { group: Group },
    /// Set a group's members, in order.
    SetFixtureGroup { name: String, chans: Vec<ChanId> },
    /// Rename a group of fixtures.
    RenameFixtureGroup { name: String, to: String },
    /// Take a group away; its fixtures stay patched.
    RemoveFixtureGroup { name: String },
    /// Move a group to `to` in the pool.
    MoveFixtureGroup { name: String, to: usize },
    /// Add a focus point, or move the one with its name.
    SetFocusPoint { point: FocusPoint },
    /// Take a focus point away.
    RemoveFocusPoint { name: String },
    /// Name the venue the patch is for.
    SetVenue { venue: String },
    /// Bind the profile's roles to this venue's fixtures (its whole binding,
    /// as its `profile.json` has it). Refused when a role has no name.
    SetBindings { bindings: Bindings },
}

/// A session paired with a venue (#927's import; #1149, the owner: "pair
/// any session with any venue"): the engine's, as it reads files,
/// `patch_import.*`. The venue's rig stays the venue's, read where the show
/// is played (`features/lighting/WIRING.md`, "A session and its venue").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PatchImport {
    /// Pair the session with a venue: its fixtures (with their types),
    /// addresses, places, groups, focus points and the role bindings it
    /// gives `profile`'s roles are played from the venue, copied into the
    /// session never (`show.venue` is set). A copy an older import made is
    /// dropped, each difference from the venue answered. The profile's
    /// colours, and its library when the show has none, are the show's.
    /// `venue`: a venue folder's path (an installed Studio's way), or a
    /// venue of Studio's lighting data by name (`room138-cbu`) where a
    /// checkout has it. `profile`: an `.ig-profile`'s path, by default
    /// Studio's own `ignition.ig-profile`. The show stays.
    ImportVenue {
        venue: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// The session's pairing: the venue it's paired with and whether it
    /// reads, what a copy it held differed from the venue when it was
    /// dropped (opening a session that copied a venue in pairs it), and
    /// each name the show uses that the venue lacks (`unmapped`: played as
    /// a role or focus role of the name, or nothing).
    Pairing,
    /// Set a focus point in the paired venue (its `palettes.json`), or move
    /// the one of that name: metres, x across (stage left +), y downstage
    /// (house −), z up. Every session paired with the venue aims at it the
    /// next time it's read. Refused when the session isn't paired.
    SetVenueFocusPoint { name: String, x: f64, y: f64, z: f64 },
    /// Take a focus point out of the paired venue.
    RemoveVenueFocusPoint { name: String },
    /// Set a beam preset in the paired venue (its `beams.json`), or change
    /// the one of that name: raw attribute values (`[[attribute, level],
    /// …]`, each level 0 to 1), these fixtures' own. Refused when the
    /// session isn't paired.
    SetVenueBeam {
        name: String,
        values: Vec<(fixture::Attribute, f32)>,
    },
    /// Take a beam preset out of the paired venue.
    RemoveVenueBeam { name: String },
    /// The rig as it plays (the paired venue's, else the session's own),
    /// compact ([`RigRead`]): each fixture's name, type and mode, DMX
    /// addresses, channel layout, place and orientation, and groups; the
    /// groups and focus points.
    Rig,
}

/// The rig, compact: what an agent changing it reads first
/// (`patch_import.rig`, [`Patch::rig_read`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RigRead {
    /// The venue's name, as the patch has it.
    pub venue: String,
    pub fixtures: Vec<RigFixture>,
    pub groups: Vec<Group>,
    pub focus_points: Vec<FocusPoint>,
}

/// One fixture of [`RigRead`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RigFixture {
    pub chan: ChanId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub fixture_type: String,
    pub mode: String,
    /// Where it is on the wire; empty is unpatched.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<DmxAddress>,
    /// Its mode's channels: 0-based offset from its address, and what each
    /// drives. Empty when its type or mode isn't in the library.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<(u16, fixture::Attribute)>,
    /// How many channels it takes; `None` when its type isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<u16>,
    /// Where it hangs (metres) and how it is rigged (its hang, not where
    /// it points: a mover aims by pan and tilt). `None` for one not placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// The groups it's in, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<u8>,
}

/// How one group stands to the others ([`Patch::relations`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupRelations {
    pub name: String,
    /// Groups all of whose fixtures are in this one.
    pub covers: Vec<String>,
    /// Groups this one's fixtures are all in (and more).
    pub within: Vec<String>,
    /// Groups sharing some fixtures with this one, neither holding the other.
    pub overlaps: Vec<String>,
    /// For a group of lamps patched lamp by lamp whose fixtures' own
    /// records it doesn't hold: the groups that hold all of them. Their
    /// level is what opens these lamps' fixtures (a tower's master).
    pub needs_master: Vec<String>,
    /// For a group of fixtures' own records whose lamps it doesn't hold: the
    /// groups of those lamps (its colour is theirs).
    pub lamps_in: Vec<String>,
}

/// Why a rig wasn't imported.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PatchImportError {
    #[error("there's no venue {venue} (a folder with a fixtures.json, or a venue of the lighting data by name); by name: {known}")]
    NoVenue { venue: String, known: String },
    #[error("the venue doesn't read: {why}")]
    Unreadable { why: String },
    #[error("the venue patches nothing Studio knows the type of")]
    NothingPatched,
    #[error("the session isn't paired with a venue: pair one (patch_import.import_venue) to edit it")]
    NotPaired,
    #[error("the venue has no focus point {name}")]
    NoFocusPoint { name: String },
    #[error("the venue has no beam preset {name}")]
    NoBeam { name: String },
}

/// Why a patch action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PatchError {
    #[error("every role a venue binds has a name")]
    UnnamedRole,
    #[error("there's no fixture {chan}")]
    NoSuchFixture { chan: ChanId },
    #[error("there's already a fixture {chan}")]
    ChanTaken { chan: ChanId },
    #[error("fixture numbers start at 1")]
    ChannelZero,
    #[error("fixture {chan} at {}.{} is {footprint} channels: outside universe channels 1 to 512", address.universe, address.start_channel)]
    PastTheUniverse { chan: ChanId, address: DmxAddress, footprint: u16 },
    #[error("fixture {chan} overlaps fixture {with} in universe {universe}")]
    Conflict { chan: ChanId, with: ChanId, universe: u16 },
    #[error("a group needs a name")]
    NoGroupName,
    #[error("there's already a group called {name}")]
    GroupNameTaken { name: String },
    #[error("there's no group {name}")]
    NoSuchGroup { name: String },
    #[error("a focus point needs a name")]
    NoFocusPointName,
    #[error("there's no focus point {name}")]
    NoSuchFocusPoint { name: String },
    #[error("a position or rotation isn't a finite number")]
    NotFinite,
    #[error("fixture {chan} is a {name}: its type can't go while a fixture uses it")]
    TypeInUse { name: String, chan: ChanId },
    #[error("fixture {chan}'s orientation isn't a rotation (a unit quaternion)")]
    NotARotation { chan: ChanId },
    /// A fixture type's, written as it writes itself (its own `error`
    /// word), so it reads back as itself.
    #[error(transparent)]
    #[serde(untagged)]
    Fixture(#[from] FixtureError),
}

/// The JSON Schema of [`PatchAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(PatchAction)
}

#[cfg(test)]
mod tests;
