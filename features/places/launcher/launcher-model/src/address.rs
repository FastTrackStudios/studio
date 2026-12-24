//! The rig's DMX addresses on a phone: every fixture, the universe it's on
//! and the channels it takes, where two overlap, and a fixture moved to a
//! new address (or the next free one) or taken off the wire.

/// The channels of a universe.
pub const UNIVERSE: u16 = 512;

/// A fixture of the rig, as the Address page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchedFixture {
    /// Its channel number (the console's fixture number).
    pub chan: u32,
    pub name: String,
    /// Its type and mode, in words.
    pub kind: String,
    /// How many DMX channels it takes (at least 1).
    pub footprint: u16,
    /// Where it starts: universe and first channel (1 to 512), one per
    /// part; empty when it's off the wire.
    pub addresses: Vec<(u16, u16)>,
    /// The groups it's in.
    pub groups: Vec<String>,
    /// The other records of a fixture patched lamp by lamp (one record a
    /// lamp, all at one address): moved with it, never an overlap.
    pub lamps: Vec<u32>,
}

impl PatchedFixture {
    /// Its first address, as a console writes it (`2.101`).
    #[must_use]
    pub fn address(&self) -> Option<String> {
        self.addresses.first().map(|(universe, start)| format!("{universe}.{start:03}"))
    }

    /// The last channel it takes from `start`.
    #[must_use]
    pub fn end(&self, start: u16) -> u16 {
        start.saturating_add(self.footprint.max(1) - 1)
    }
}

/// One channel of a universe: who takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Free,
    /// Taken by this fixture (its first channel when `first`).
    Taken {
        chan: u32,
        first: bool,
    },
    /// Taken by two or more.
    Clash,
}

/// The rig's patch, for the Address page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PhonePatch {
    /// Where it's kept, in words (the venue's name, or "this session").
    pub venue: String,
    pub fixtures: Vec<PatchedFixture>,
}

impl PhonePatch {
    /// The universes in use, each with how many fixtures start on it.
    #[must_use]
    pub fn universes(&self) -> Vec<(u16, usize)> {
        let mut all: Vec<(u16, usize)> = Vec::new();
        for (universe, _) in self.fixtures.iter().flat_map(|fixture| fixture.addresses.iter()) {
            match all.iter_mut().find(|(each, _)| each == universe) {
                Some((_, count)) => *count += 1,
                None => all.push((*universe, 1)),
            }
        }
        all.sort_unstable();
        all
    }

    /// The fixtures on `universe`, by the channel they start at.
    #[must_use]
    pub fn on(&self, universe: u16) -> Vec<(u16, &PatchedFixture)> {
        let mut on: Vec<(u16, &PatchedFixture)> = self
            .fixtures
            .iter()
            .flat_map(|fixture| {
                fixture
                    .addresses
                    .iter()
                    .filter(|(u, _)| *u == universe)
                    .map(move |(_, start)| (*start, fixture))
            })
            .collect();
        on.sort_by_key(|(start, fixture)| (*start, fixture.chan));
        on
    }

    /// The fixtures off the wire.
    #[must_use]
    pub fn unpatched(&self) -> Vec<&PatchedFixture> {
        self.fixtures.iter().filter(|fixture| fixture.addresses.is_empty()).collect()
    }

    /// `universe`'s 512 channels, each with who takes it.
    #[must_use]
    pub fn slots(&self, universe: u16) -> Vec<Slot> {
        let mut slots = vec![Slot::Free; usize::from(UNIVERSE)];
        for (start, fixture) in self.on(universe) {
            for channel in start..=fixture.end(start).min(UNIVERSE) {
                let slot = &mut slots[usize::from(channel - 1)];
                *slot = match *slot {
                    Slot::Free => Slot::Taken {
                        chan: fixture.chan,
                        first: channel == start,
                    },
                    _ => Slot::Clash,
                };
            }
        }
        slots
    }

    /// The fixtures `chan` would overlap at `universe`.`start`.
    #[must_use]
    pub fn clashes(&self, chan: u32, universe: u16, start: u16) -> Vec<u32> {
        let Some(moved) = self.fixture(chan) else { return Vec::new() };
        let end = moved.end(start);
        let mut hit: Vec<u32> = self
            .on(universe)
            .into_iter()
            .filter(|(their, fixture)| fixture.chan != chan && *their <= end && fixture.end(*their) >= start)
            .map(|(_, fixture)| fixture.chan)
            .collect();
        hit.dedup();
        hit
    }

    /// Every pair of fixtures that overlap, by universe.
    #[must_use]
    pub fn conflicts(&self) -> Vec<(u16, u32, u32)> {
        let mut found = Vec::new();
        for (universe, _) in self.universes() {
            let on = self.on(universe);
            for (n, (start, fixture)) in on.iter().enumerate() {
                for (their, other) in &on[n + 1..] {
                    if *their <= fixture.end(*start) && other.chan != fixture.chan {
                        found.push((universe, fixture.chan, other.chan));
                    }
                }
            }
        }
        found
    }

    /// The first channel of `universe` where `chan` fits without
    /// overlapping anything (itself aside); none when it doesn't fit.
    #[must_use]
    pub fn next_free(&self, chan: u32, universe: u16) -> Option<u16> {
        let footprint = self.fixture(chan)?.footprint.max(1);
        let slots = self.slots_without(universe, chan);
        (1..=UNIVERSE.checked_sub(footprint - 1)?).find(|start| (*start..start + footprint).all(|channel| slots[usize::from(channel - 1)]))
    }

    /// The fixture numbered `chan`.
    #[must_use]
    pub fn fixture(&self, chan: u32) -> Option<&PatchedFixture> {
        self.fixtures.iter().find(|fixture| fixture.chan == chan)
    }

    /// Whether each channel of `universe` is free once `chan` is lifted off it.
    fn slots_without(&self, universe: u16, chan: u32) -> Vec<bool> {
        let mut free = vec![true; usize::from(UNIVERSE)];
        for (start, fixture) in self.on(universe) {
            if fixture.chan == chan {
                continue;
            }
            for channel in start..=fixture.end(start).min(UNIVERSE) {
                free[usize::from(channel - 1)] = false;
            }
        }
        free
    }
}

/// A press on the Address page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressPress {
    /// Put fixture `chan` at `universe`.`start` (its only address).
    Set { chan: u32, universe: u16, start: u16 },
    /// Take it off the wire; it stays in the rig.
    Unpatch { chan: u32 },
}

/// An address being typed: a universe and a start channel moved by steps,
/// kept in range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draft {
    pub universe: u16,
    pub start: u16,
}

impl Draft {
    /// The universe moved by `by`, from 1 up.
    #[must_use]
    pub fn universe_by(self, by: i32) -> Draft {
        Draft {
            universe: (i32::from(self.universe) + by).clamp(1, i32::from(u16::MAX)) as u16,
            ..self
        }
    }

    /// The start moved by `by`, kept so a fixture of `footprint` fits.
    #[must_use]
    pub fn start_by(self, by: i32, footprint: u16) -> Draft {
        let last = i32::from(UNIVERSE - footprint.clamp(1, UNIVERSE) + 1);
        Draft {
            start: (i32::from(self.start) + by).clamp(1, last) as u16,
            ..self
        }
    }
}
