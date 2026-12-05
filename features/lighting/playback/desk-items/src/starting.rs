//! **A starting desk from the rig** (#1149 step 10's generator, its first
//! part): the columns a show is busked and programmed from, made from the
//! patch's groups and what their fixtures can do, filled from the show's
//! palettes, so a fresh song has a desk to press.
//!
//! For each group that holds a fixture, in the patch's order (one set on
//! every fixture, named "All", when the patch has no group):
//!
//! - **level**: Full, Half (made when the show has no intensity palette of
//!   the name), every other intensity palette, OFF; for a group of
//!   fixtures' own records (a tower's master) whose lamps it doesn't hold,
//!   on those lamps too, so its level opens them (a lamp's colour shows
//!   only at a level: the lamps' own column dims them one by one);
//! - **colour**, when a fixture of it mixes or has a wheel: every colour
//!   palette (splits too), OFF;
//! - **position**, when a fixture of it moves: every position palette, OFF;
//! - **beam**, when a fixture of it has a zoom, iris, focus or gobo and the
//!   show has beam palettes: every beam palette;
//! - **FX**: an FX palette for every effect that loops (made for each the
//!   show has none of), OFF;
//! - **hits** (the hit tier, any number at once): Full, every colour and
//!   every effect that fires once, each a flash.

use fixture::{Attribute, FixtureLibrary};
use palette::{Body, Fx, Intensity, Palette, PaletteKind, PaletteRef, Palettes, Target};
use patch::Patch;
use playback::{Column, ColumnId, Content, Desk, DeskAction, Entry, EntryId, Exclusive, Family, Mode, Tier};

/// A starting desk, and the palettes its entries name that the show
/// doesn't have yet (to add with it).
#[derive(Debug, Clone, Default)]
pub struct Starting {
    pub desk: Desk,
    pub palettes: Vec<Palette>,
}

/// What a group's fixtures can do, any of them.
#[derive(Debug, Clone, Copy, Default)]
struct Can {
    colour: bool,
    moves: bool,
    beam: bool,
}

fn can(patch: &Patch, fixtures: &FixtureLibrary, chans: &[u32]) -> Can {
    let mut can = Can::default();
    for patched in patch.fixtures().filter(|p| chans.contains(&p.fixture.chan)) {
        let Some(kind) = fixtures.get(&patched.fixture.fixture_type) else { continue };
        can.colour |= !kind.colour.emitters.is_empty() || !kind.colour.wheel.is_empty();
        can.moves |= kind.movement.is_some();
        let attributes = kind.modes.get(&patched.fixture.mode).map(|mode| mode.channels.channels.iter().map(|(_, a)| a).collect::<Vec<_>>()).unwrap_or_default();
        can.colour |= attributes.iter().any(|a| matches!(a, Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. }));
        can.moves |= attributes.iter().any(|a| matches!(a, Attribute::Pan | Attribute::Tilt));
        can.beam |= attributes.iter().any(|a| matches!(a, Attribute::Zoom | Attribute::Iris | Attribute::Focus | Attribute::GoboWheel { .. }));
    }
    can
}

/// The palettes the desk names: the show's, and those made here.
struct Book<'a> {
    show: &'a Palettes,
    made: Vec<Palette>,
}

impl Book<'_> {
    /// The show's palette `name` of `kind`, else `body` made under it.
    fn named(&mut self, kind: PaletteKind, name: &str, body: Body) -> PaletteRef {
        if self.show.get(kind, name).is_none() && !self.made.iter().any(|p| p.kind() == kind && p.name == name) {
            self.made.push(Palette::new(name.to_string(), body));
        }
        PaletteRef { kind, name: name.to_string() }
    }

    fn all(&self, kind: PaletteKind) -> Vec<PaletteRef> {
        self.show.palettes.iter().chain(&self.made).filter(|p| p.kind() == kind).map(|p| PaletteRef { kind, name: p.name.clone() }).collect()
    }
}

fn entry(id: usize, name: &str, content: Content, mode: Mode) -> Entry {
    Entry { id: EntryId(u32::try_from(id).unwrap_or(u32::MAX)), name: name.to_string(), content, mode, releases_all: false }
}

/// Entries for `palettes` (one of a name: the first), then an OFF when
/// `off`, as `mode`.
fn entries(palettes: &[PaletteRef], off: bool, mode: Mode) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for palette in palettes {
        if !out.iter().any(|e| e.name == palette.name) && !(off && palette.name == "OFF") {
            out.push(entry(out.len() + 1, &palette.name, Content::Palette { palette: palette.clone() }, mode));
        }
    }
    if off {
        out.push(entry(out.len() + 1, "OFF", Content::Off, Mode::Latch));
    }
    out
}

/// The starting desk for `patch` (its types in `fixtures`) from the show's
/// `palettes` and its library's `effects` (each by name, and whether it
/// fires once: a hit). See the module.
///
/// # Panics
/// Never: the columns and entries are named uniquely here.
#[must_use]
pub fn starting_desk(patch: &Patch, fixtures: &FixtureLibrary, palettes: &Palettes, effects: &[(String, bool)]) -> Starting {
    let mut book = Book { show: palettes, made: Vec::new() };
    let full = book.named(PaletteKind::Intensity, "Full", Body::Intensity(Intensity { level: 1.0 }));
    let half = book.named(PaletteKind::Intensity, "Half", Body::Intensity(Intensity { level: 0.5 }));
    let fx_of = |book: &mut Book<'_>, name: &str| {
        let found = book.show.palettes.iter().chain(&book.made).find(|p| matches!(&p.body, Body::Fx(fx) if fx.effect == name)).map(|p| PaletteRef { kind: PaletteKind::Fx, name: p.name.clone() });
        found.unwrap_or_else(|| book.named(PaletteKind::Fx, name, Body::Fx(Fx { effect: name.to_string(), ..Fx::default() })))
    };
    let loops: Vec<PaletteRef> = effects.iter().filter(|(_, once)| !once).map(|(name, _)| fx_of(&mut book, name)).collect();
    let once: Vec<PaletteRef> = effects.iter().filter(|(_, once)| *once).map(|(name, _)| fx_of(&mut book, name)).collect();
    let levels: Vec<PaletteRef> = [full.clone(), half].into_iter().chain(book.all(PaletteKind::Intensity).into_iter().filter(|p| p.name != "Full" && p.name != "Half")).collect();
    let (colours, positions, beams) = (book.all(PaletteKind::Colour), book.all(PaletteKind::Position), book.all(PaletteKind::Beam));

    let groups: Vec<(String, Option<Target>, Vec<u32>)> = if patch.groups().iter().any(|g| !g.chans.is_empty()) {
        patch.groups().iter().filter(|g| !g.chans.is_empty()).map(|g| (g.name.clone(), Some(Target::Group(g.name.clone())), g.chans.clone())).collect()
    } else {
        vec![("All".to_string(), None, patch.fixtures().map(|p| p.fixture.chan).collect())]
    };
    let mut columns: Vec<Column> = Vec::new();
    let mut add = |name: String, target: &Option<Target>, family: Family, tier: Tier, entries: Vec<Entry>| {
        if entries.iter().all(|e| e.content == Content::Off) {
            return;
        }
        let id = ColumnId(u32::try_from(columns.len() + 1).unwrap_or(u32::MAX));
        let exclusive = if tier == Tier::Hit { Exclusive::Any } else { Exclusive::One };
        columns.push(Column { exclusive, tier, entries, ..Column::new(id, name, target.clone(), family) });
    };
    for (group, target, chans) in &groups {
        let can = can(patch, fixtures, chans);
        let lamps: Vec<u32> = patch.lamps_of(chans).into_iter().filter(|chan| !chans.contains(chan)).collect();
        let level_target = match target {
            Some(target) if !lamps.is_empty() => Some(Target::Union(vec![target.clone(), Target::Fixtures(lamps)])),
            other => other.clone(),
        };
        add(format!("{group} level"), &level_target, Family::Intensity, Tier::Look, entries(&levels, true, Mode::Latch));
        if can.colour {
            add(format!("{group} colour"), target, Family::Colour, Tier::Look, entries(&colours, true, Mode::Latch));
        }
        if can.moves {
            add(format!("{group} position"), target, Family::Position, Tier::Look, entries(&positions, true, Mode::Latch));
        }
        if can.beam && !beams.is_empty() {
            add(format!("{group} beam"), target, Family::Beam, Tier::Look, entries(&beams, false, Mode::Latch));
        }
        add(format!("{group} FX"), target, Family::Fx, Tier::Look, entries(&loops, true, Mode::Latch));
        let hits: Vec<PaletteRef> = std::iter::once(full.clone()).chain(if can.colour { colours.clone() } else { Vec::new() }).chain(once.clone()).collect();
        add(format!("{group} hits"), target, Family::Hit, Tier::Hit, entries(&hits, false, Mode::Flash));
    }
    let mut desk = Desk::default();
    for (index, column) in columns.into_iter().enumerate() {
        desk = desk.apply(&DeskAction::AddColumn { column, index }).expect("columns and entries named uniquely here");
    }
    Starting { desk, palettes: book.made }
}
