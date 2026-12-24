//! **A starting desk from the rig** (#1149 step 10's generator, its first
//! part): the columns a show is busked and programmed from, made from the
//! patch's groups and what their fixtures can do, filled from the show's
//! palettes, so a fresh song has a desk to press.
//!
//! For each group that holds a fixture, in the patch's order (one set on
//! every fixture, named "All", when the patch has no group):
//!
//! - **level**: Low 0.3, Half 0.5, Soft 0.6, High 0.8, Full (each made
//!   when the show has no intensity palette of the name), every other
//!   intensity palette, OFF; for a group of
//!   fixtures' own records (a tower's master) whose lamps it doesn't hold,
//!   on those lamps too, so its level opens them (a lamp's colour shows
//!   only at a level: the lamps' own column dims them one by one);
//! - **colour**, when a fixture of it mixes or has a wheel: every slot of
//!   the show's schemes (`Primary`, `Accent`…: they play the scheme in
//!   use's colour), every colour palette (splits too), OFF;
//! - **position**, when a fixture of it moves: every position palette, OFF;
//! - **beam**, when a fixture of it has a zoom, iris, focus or gobo and the
//!   show has beam palettes: every beam palette;
//! - **FX**: an FX palette for every effect that loops (made for each the
//!   show has none of), OFF;
//! - **hits** (the hit tier, any number at once; on the lamps too, as the
//!   level is, so a hit flashes the whole tower), each a flash: Full; where
//!   a fixture colours, every slot and colour at full together (a scene
//!   made of the two, `Blue Full`: a colour alone flashes nothing on a dark
//!   RGB group); every effect that fires once.

use fixture::{Attribute, FixtureLibrary};
use palette::{Body, Fx, Intensity, Palette, PaletteKind, PaletteRef, Palettes, Target};
use patch::Patch;
use playback::{Column, ColumnId, Content, Desk, DeskAction, Entry, EntryId, Exclusive, Family, Mode, Tier};

/// A starting desk, and the palettes and library scenes its entries name
/// that the show doesn't have yet (to add with it).
#[derive(Debug, Clone, Default)]
pub struct Starting {
    pub desk: Desk,
    pub palettes: Vec<Palette>,
    /// By name: a colour at full, a hit's.
    pub scenes: Vec<(String, lighting_item::Palettes)>,
}

/// What an effect needs of a group's fixtures to show at all: a movement
/// effect a head that moves, a beam effect a zoom, iris, focus or gobo, a
/// strobe effect a strobe channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    pub moves: bool,
    pub beam: bool,
    pub strobe: bool,
}

/// What a group's fixtures can do, any of them.
#[derive(Debug, Clone, Copy, Default)]
struct Can {
    colour: bool,
    moves: bool,
    beam: bool,
    strobe: bool,
}

fn can(patch: &Patch, fixtures: &FixtureLibrary, chans: &[u32]) -> Can {
    let mut can = Can::default();
    for patched in patch.fixtures().filter(|p| chans.contains(&p.fixture.chan)) {
        let Some(kind) = fixtures.get(&patched.fixture.fixture_type) else {
            continue;
        };
        can.colour |= !kind.colour.emitters.is_empty() || !kind.colour.wheel.is_empty();
        can.moves |= kind.movement.is_some();
        let attributes = kind
            .modes
            .get(&patched.fixture.mode)
            .map(|mode| mode.channels.channels.iter().map(|(_, a)| a).collect::<Vec<_>>())
            .unwrap_or_default();
        can.colour |= attributes
            .iter()
            .any(|a| matches!(a, Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. }));
        can.moves |= attributes.iter().any(|a| matches!(a, Attribute::Pan | Attribute::Tilt));
        can.beam |= attributes.iter().any(|a| {
            matches!(
                a,
                Attribute::Zoom | Attribute::Iris | Attribute::Focus | Attribute::GoboWheel { .. }
            )
        });
        can.strobe |= attributes.iter().any(|a| matches!(a, Attribute::Strobe));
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
        PaletteRef {
            kind,
            name: name.to_string(),
        }
    }

    fn all(&self, kind: PaletteKind) -> Vec<PaletteRef> {
        self.show
            .palettes
            .iter()
            .chain(&self.made)
            .filter(|p| p.kind() == kind)
            .map(|p| PaletteRef {
                kind,
                name: p.name.clone(),
            })
            .collect()
    }
}

fn entry(id: usize, name: &str, content: Content, mode: Mode) -> Entry {
    Entry {
        id: EntryId(u32::try_from(id).unwrap_or(u32::MAX)),
        name: name.to_string(),
        content,
        mode,
        releases_all: false,
        tags: Vec::new(),
    }
}

/// Entries for `palettes` (one of a name: the first), then an OFF when
/// `off`, as `mode`.
fn entries(palettes: &[PaletteRef], off: bool, mode: Mode) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for palette in palettes {
        if !out.iter().any(|e| e.name == palette.name) && !(off && palette.name == "OFF") {
            out.push(entry(
                out.len() + 1,
                &palette.name,
                Content::Palette { palette: palette.clone() },
                mode,
            ));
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
pub fn starting_desk(
    patch: &Patch,
    fixtures: &FixtureLibrary,
    palettes: &Palettes,
    effects: &[(String, bool)],
    scenes: &[String],
) -> Starting {
    starting_desk_needing(patch, fixtures, palettes, effects, &|_| Needs::default(), scenes)
}

/// [`starting_desk`], each group's FX column holding only the effects its
/// fixtures can show (`needs`: what each effect, by name, needs): no
/// movement effect on a group that doesn't move, no beam effect on one
/// with no beam, no strobe effect on one with no strobe (#1149, the
/// recital pilots: wall sweep on the wall bars did nothing, as nothing
/// there moves; their 24-channel mode has no strobe).
#[must_use]
pub fn starting_desk_needing(
    patch: &Patch,
    fixtures: &FixtureLibrary,
    palettes: &Palettes,
    effects: &[(String, bool)],
    needs: &dyn Fn(&str) -> Needs,
    scenes: &[String],
) -> Starting {
    let mut book = Book {
        show: palettes,
        made: Vec::new(),
    };
    let named: Vec<PaletteRef> = [("Low", 0.3), ("Half", 0.5), ("Soft", 0.6), ("High", 0.8), ("Full", 1.0)]
        .iter()
        .map(|(name, level)| book.named(PaletteKind::Intensity, name, Body::Intensity(Intensity { level: *level })))
        .collect();
    let full = named.last().cloned().expect("Full is named");
    let fx_of = |book: &mut Book<'_>, name: &str| {
        let found = book
            .show
            .palettes
            .iter()
            .chain(&book.made)
            .find(|p| matches!(&p.body, Body::Fx(fx) if fx.effect == name))
            .map(|p| PaletteRef {
                kind: PaletteKind::Fx,
                name: p.name.clone(),
            });
        found.unwrap_or_else(|| {
            book.named(
                PaletteKind::Fx,
                name,
                Body::Fx(Fx {
                    effect: name.to_string(),
                    ..Fx::default()
                }),
            )
        })
    };
    let loops: Vec<PaletteRef> = effects
        .iter()
        .filter(|(_, once)| !once)
        .map(|(name, _)| fx_of(&mut book, name))
        .collect();
    let once: Vec<PaletteRef> = effects
        .iter()
        .filter(|(_, once)| *once)
        .map(|(name, _)| fx_of(&mut book, name))
        .collect();
    let levels: Vec<PaletteRef> = named
        .iter()
        .cloned()
        .chain(
            book.all(PaletteKind::Intensity)
                .into_iter()
                .filter(|p| !named.iter().any(|n| n.name == p.name)),
        )
        .collect();
    let mut slots: Vec<PaletteRef> = Vec::new();
    for slot in palettes.schemes.iter().flat_map(|scheme| scheme.slots.keys()) {
        if !slots.iter().any(|s| &s.name == slot) {
            slots.push(PaletteRef {
                kind: PaletteKind::Colour,
                name: slot.clone(),
            });
        }
    }
    let colours: Vec<PaletteRef> = slots.iter().cloned().chain(book.all(PaletteKind::Colour)).collect();
    let (positions, beams) = (book.all(PaletteKind::Position), book.all(PaletteKind::Beam));
    // A colour at full, each a library scene (`Blue Full`): a hit's.
    let mut made_scenes: Vec<(String, lighting_item::Palettes)> = Vec::new();
    let colour_hits: Vec<Entry> = colours
        .iter()
        .map(|colour| {
            let name = format!("{} Full", colour.name);
            if !scenes.contains(&name) && !made_scenes.iter().any(|(n, _)| *n == name) {
                made_scenes.push((
                    name.clone(),
                    lighting_item::Palettes {
                        colour: Some(colour.name.clone()),
                        level: Some(1.0),
                        ..lighting_item::Palettes::default()
                    },
                ));
            }
            entry(0, &name, Content::Scene { scene: name.clone() }, Mode::Flash)
        })
        .collect();

    let groups: Vec<(String, Option<Target>, Vec<u32>)> = if patch.groups().iter().any(|g| !g.chans.is_empty()) {
        patch
            .groups()
            .iter()
            .filter(|g| !g.chans.is_empty())
            .map(|g| (g.name.clone(), Some(Target::Group(g.name.clone())), g.chans.clone()))
            .collect()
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
        columns.push(Column {
            exclusive,
            tier,
            entries,
            ..Column::new(id, name, target.clone(), family)
        });
    };
    for (group, target, chans) in &groups {
        let can = can(patch, fixtures, chans);
        let lamps: Vec<u32> = patch.lamps_of(chans).into_iter().filter(|chan| !chans.contains(chan)).collect();
        // The lamps by the group that holds just them, as another venue can
        // answer (features/lighting/WIRING.md); by channel only where none does.
        let mut sorted = lamps.clone();
        sorted.sort_unstable();
        let lamps_group = patch.groups().iter().find(|g| {
            let mut held = g.chans.clone();
            held.sort_unstable();
            held == sorted
        });
        let lamps_target = lamps_group.map_or(Target::Fixtures(lamps.clone()), |g| Target::Group(g.name.clone()));
        let level_target = match target {
            Some(target) if !lamps.is_empty() => Some(Target::Union(vec![target.clone(), lamps_target])),
            other => other.clone(),
        };
        add(
            format!("{group} level"),
            &level_target,
            Family::Intensity,
            Tier::Look,
            entries(&levels, true, Mode::Latch),
        );
        if can.colour {
            add(
                format!("{group} colour"),
                target,
                Family::Colour,
                Tier::Look,
                entries(&colours, true, Mode::Latch),
            );
        }
        if can.moves {
            add(
                format!("{group} position"),
                target,
                Family::Position,
                Tier::Look,
                entries(&positions, true, Mode::Latch),
            );
        }
        if can.beam && !beams.is_empty() {
            add(
                format!("{group} beam"),
                target,
                Family::Beam,
                Tier::Look,
                entries(&beams, false, Mode::Latch),
            );
        }
        let shows = |fx: &&PaletteRef| {
            let needs = book
                .show
                .palettes
                .iter()
                .chain(&book.made)
                .find(|p| p.name == fx.name)
                .and_then(|p| match &p.body {
                    Body::Fx(body) => Some(needs(&body.effect)),
                    _ => None,
                });
            needs.is_none_or(|needs| (!needs.moves || can.moves) && (!needs.beam || can.beam) && (!needs.strobe || can.strobe))
        };
        let group_loops: Vec<PaletteRef> = loops.iter().filter(shows).cloned().collect();
        add(
            format!("{group} FX"),
            target,
            Family::Fx,
            Tier::Look,
            entries(&group_loops, true, Mode::Latch),
        );
        let mut hits = entries(std::slice::from_ref(&full), false, Mode::Flash);
        if can.colour {
            hits.extend(colour_hits.iter().cloned());
        }
        hits.extend(entries(&once, false, Mode::Flash));
        let mut unique: Vec<Entry> = Vec::new();
        for hit in hits {
            if !unique.iter().any(|e| e.name == hit.name) {
                unique.push(Entry {
                    id: EntryId(u32::try_from(unique.len() + 1).unwrap_or(u32::MAX)),
                    ..hit
                });
            }
        }
        // On the lamps too, as the level is: a hit flashes the whole tower
        // (on the masters alone the lamps kept their colour).
        add(format!("{group} hits"), &level_target, Family::Hit, Tier::Hit, unique);
    }
    let mut desk = Desk::default();
    for (index, column) in columns.into_iter().enumerate() {
        desk = desk
            .apply(&DeskAction::AddColumn { column, index })
            .expect("columns and entries named uniquely here");
    }
    Starting {
        desk,
        palettes: book.made,
        scenes: made_scenes,
    }
}

/// `desk` with what a starting desk made now (`fresh`, [`starting_desk`]
/// for the rig, palettes and scheme as they are) has and it doesn't: each
/// column of a name both have given the entries it lacks (by name, after
/// its own: a slot of a scheme added since, its hit), each column only
/// `fresh` has added after the desk's. Nothing of the desk's own is changed
/// or removed: an entry made by hand stays as it is.
///
/// # Panics
/// Never: an entry is added only under a name its column hasn't.
#[must_use]
pub fn refreshed(desk: &Desk, fresh: &Desk) -> Desk {
    let mut next = desk.clone();
    for made in &fresh.columns {
        match next.columns.iter().position(|c| c.name == made.name) {
            Some(at) => {
                let column = next.columns[at].clone();
                for entry in made.entries.iter().filter(|e| !column.entries.iter().any(|own| own.name == e.name)) {
                    let id = next.columns[at].entries.iter().map(|e| e.id.0).max().unwrap_or(0) + 1;
                    let entry = Entry {
                        id: EntryId(id),
                        ..entry.clone()
                    };
                    next = next
                        .apply(&DeskAction::AddDeskEntry {
                            column: column.id,
                            entry,
                            index: usize::MAX,
                        })
                        .expect("a name its column hasn't");
                }
            }
            None => {
                let id = ColumnId(next.columns.iter().map(|c| c.id.0).max().unwrap_or(0) + 1);
                let index = next.columns.len();
                next = next
                    .apply(&DeskAction::AddColumn {
                        column: Column { id, ..made.clone() },
                        index,
                    })
                    .expect("a name the desk hasn't");
            }
        }
    }
    next
}
