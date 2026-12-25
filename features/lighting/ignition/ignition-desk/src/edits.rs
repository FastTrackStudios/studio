//! What each ask of the pages changes of the show: the desk's actions and
//! the palettes', in order, for whoever holds them to run or apply.

use launcher_model::desk::ColourPreset;
use launcher_model::live_fx::FxItem;
use launcher_model::looks::LookPress;
use palette::{Body, Palette, PaletteAction, PaletteKind, PaletteRef, Palettes, Scheme};
use playback::{ColumnId, Content, Desk, DeskAction, Entry, EntryId, Live, LookId};

use crate::{focus_of, kind_of};

/// The scheme the colour presets write, so the song's own is kept.
pub const LIVE_SCHEME: &str = "Live";

/// The colour scheme a show with none gets, so its desk has colour slots.
pub const DEFAULT_SCHEME: &str = "Default";

/// Edits that go together: the palettes' first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edits {
    pub palettes: Vec<PaletteAction>,
    pub desk: Vec<DeskAction>,
}

fn next_look(desk: &Desk) -> LookId {
    LookId(desk.looks.iter().map(|l| l.id.0).max().map_or(1, |most| most + 1))
}

/// What the Looks page asked, with `live` what's on the desk (a recording).
#[must_use]
pub fn look(desk: &Desk, live: &Live, asked: LookPress) -> DeskAction {
    match asked {
        LookPress::New(name) => DeskAction::AddLook {
            look: playback::Look::new(next_look(desk), name),
            index: usize::MAX,
        },
        LookPress::Record { look, step, focus } => DeskAction::RecordLookCell {
            look: LookId(look),
            cell: playback::LookCell {
                energy: step,
                focus: focus_of(focus),
                columns: live.record(desk),
            },
        },
        LookPress::Clear { look, step, focus } => DeskAction::ClearLookCell {
            look: LookId(look),
            energy: step,
            focus: focus_of(focus),
        },
        LookPress::Rename { look, name } => DeskAction::RenameLook { look: LookId(look), name },
        LookPress::Delete { look } => DeskAction::RemoveLook { look: LookId(look) },
        LookPress::Steps { look, steps } => DeskAction::SetLookSteps {
            look: LookId(look),
            steps: steps_of(&steps),
        },
        LookPress::Fx {
            look,
            kind,
            include,
            exclude,
        } => DeskAction::SetLookFx {
            look: LookId(look),
            kind: kind_of(kind),
            include,
            exclude,
        },
    }
}

fn steps_of(steps: &[launcher_model::looks::Step]) -> Vec<playback::EnergyStep> {
    steps
        .iter()
        .map(|s| playback::EnergyStep {
            id: s.id,
            name: s.name.clone(),
            at: s.at,
        })
        .collect()
}

/// A library look, seeded, stored on the desk.
#[must_use]
pub fn library_look(desk: &Desk, seeded: &launcher_model::library_looks::Seeded) -> DeskAction {
    let cells = seeded
        .cells
        .iter()
        .map(|cell| playback::LookCell {
            energy: cell.step,
            focus: focus_of(cell.focus),
            columns: cell
                .columns
                .iter()
                .map(|c| playback::CellColumn {
                    column: ColumnId(c.column),
                    live: vec![EntryId(c.entry)],
                    params: playback::Params {
                        level: c.level.unwrap_or(1.0),
                        ..playback::Params::default()
                    },
                })
                .collect(),
        })
        .collect();
    let look = playback::Look {
        id: next_look(desk),
        name: seeded.name.clone(),
        cells,
        fx: seeded
            .fx
            .iter()
            .map(|(kind, include, exclude)| playback::FxOverride {
                kind: kind_of(*kind),
                include: include.clone(),
                exclude: exclude.clone(),
            })
            .collect(),
        steps: steps_of(&seeded.steps),
    };
    DeskAction::AddLook { look, index: usize::MAX }
}

/// The colour presets, in order: each a name and its palettes.
#[must_use]
pub fn presets(all: Vec<(String, Vec<String>)>) -> DeskAction {
    DeskAction::SetColourPresets {
        presets: all
            .into_iter()
            .map(|(name, colours)| playback::ColourPreset { name, colours })
            .collect(),
    }
}

/// An item's tags: a library effect's kept with the show; a desk entry's
/// on every column's entry of its name.
#[must_use]
pub fn tags(desk: &Desk, item: FxItem, tags: Vec<String>) -> Vec<DeskAction> {
    let name = match item {
        FxItem::Effect(effect) => return vec![DeskAction::SetEffectTags { effect, tags }],
        FxItem::Entry(name) => name,
    };
    desk.columns
        .iter()
        .filter_map(|column| Some((column.id, column.entries.iter().find(|e| e.name == name)?)))
        .map(|(column, entry)| DeskAction::SetDeskEntry {
            column,
            entry: Entry {
                tags: tags.clone(),
                ..entry.clone()
            },
        })
        .collect()
}

/// The number of `column`'s next entry: none it has, nor one a saved look
/// still asks for (its entry removed), or that look would play the new one.
fn next_entry(desk: &Desk, column: &playback::Column) -> u32 {
    let cells = desk.looks.iter().flat_map(|look| &look.cells).flat_map(|cell| &cell.columns);
    let asked = cells.filter(|cell| cell.column == column.id).flat_map(|cell| &cell.live);
    let had = column.entries.iter().map(|entry| &entry.id);
    had.chain(asked).map(|id| id.0).max().map_or(1, |most| most + 1)
}

/// `palette` as a new entry `name`, the last of its column.
fn entry(desk: &Desk, column: &playback::Column, name: String, kind: PaletteKind, palette: String) -> (u32, DeskAction) {
    let id = next_entry(desk, column);
    let entry = Entry {
        id: EntryId(id),
        name,
        content: Content::Palette {
            palette: PaletteRef { kind, name: palette },
        },
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let add = DeskAction::AddDeskEntry {
        column: column.id,
        entry,
        index: usize::MAX,
    };
    (id, add)
}

/// A colour of `name` made ready on `columns`: the palette where `palettes`
/// (the show's and its venue's) has none, and each column's entry.
#[must_use]
pub fn gel(desk: &Desk, palettes: &Palettes, name: &str, css: &str, columns: &[u32]) -> Edits {
    let mut edits = Edits::default();
    if palettes.get(PaletteKind::Colour, name).is_none() {
        let Some(colour) = colour_of(css) else { return edits };
        edits.palettes.push(PaletteAction::AddPalette {
            palette: Palette::new(name, Body::Colour(colour)),
        });
    }
    edits.desk = columns
        .iter()
        .filter_map(|id| desk.column(ColumnId(*id)))
        .filter(|column| column.entries.iter().all(|entry| entry.name != name))
        .map(|column| entry(desk, column, name.to_owned(), PaletteKind::Colour, name.to_owned()).1)
        .collect();
    edits
}

/// `#rrggbb` as a colour.
fn colour_of(css: &str) -> Option<palette::Colour> {
    let hex = css.strip_prefix('#').filter(|hex| hex.len() == 6)?;
    let part = |at: usize| Some(f32::from(u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()?) / 255.0);
    Some(palette::Colour::rgb(part(0)?, part(2)?, part(4)?))
}

/// A library effect added to `column` as an entry (an FX palette for it
/// when `palettes` has none), and the entry's number.
#[must_use]
pub fn effect(desk: &Desk, palettes: &Palettes, column: u32, effect: &str) -> Option<(Edits, u32)> {
    let into = desk.column(ColumnId(column))?;
    let mut edits = Edits::default();
    let palette = palettes
        .palettes
        .iter()
        .find(|p| matches!(&p.body, Body::Fx(fx) if fx.effect == effect))
        .map_or_else(
            || {
                let fx = palette::Fx {
                    effect: effect.to_owned(),
                    ..palette::Fx::default()
                };
                edits.palettes.push(PaletteAction::AddPalette {
                    palette: Palette::new(effect, Body::Fx(fx)),
                });
                effect.to_owned()
            },
            |p| p.name.clone(),
        );
    let taken = into.entries.iter().any(|e| e.name == effect);
    let next = next_entry(desk, into);
    let name = if taken { format!("{effect} {next}") } else { effect.to_owned() };
    let (id, add) = entry(desk, into, name, PaletteKind::Fx, palette);
    edits.desk.push(add);
    Some((edits, id))
}

/// The scheme playing, in use as [`DEFAULT_SCHEME`] where there's none.
#[must_use]
pub fn default_scheme(palettes: &Palettes) -> Vec<PaletteAction> {
    if palettes.scheme.is_some() {
        return Vec::new();
    }
    let mut steps = Vec::new();
    if palettes.scheme_named(DEFAULT_SCHEME).is_none() {
        let slots = [("Primary", "Deep Blue"), ("Accent", "Amber")]
            .into_iter()
            .map(|(slot, colour)| (slot.to_owned(), colour.to_owned()))
            .collect();
        steps.push(PaletteAction::AddScheme {
            scheme: Scheme {
                name: DEFAULT_SCHEME.to_owned(),
                slots,
                meta: palette::Meta::default(),
            },
        });
    }
    steps.push(PaletteAction::SetScheme {
        scheme: Some(DEFAULT_SCHEME.to_owned()),
    });
    steps
}

/// `slots` (each a slot of `base` and its colour) in the `Live` scheme,
/// made from `base` when it isn't there yet, and played.
fn into_live(palettes: &Palettes, base: &Scheme, slots: Vec<(String, String)>) -> Vec<PaletteAction> {
    let mut steps = Vec::new();
    if palettes.scheme_named(LIVE_SCHEME).is_none() {
        steps.push(PaletteAction::AddScheme {
            scheme: Scheme {
                name: LIVE_SCHEME.to_owned(),
                slots: base.slots.clone(),
                meta: base.meta.clone(),
            },
        });
    }
    // What it has already is no edit.
    let live = palettes.scheme_named(LIVE_SCHEME);
    let changed = slots
        .into_iter()
        .filter(|(slot, colour)| live.and_then(|live| live.slots.get(slot)) != Some(colour));
    steps.extend(changed.map(|(slot, colour)| PaletteAction::SetSchemeSlot {
        scheme: LIVE_SCHEME.to_owned(),
        slot,
        colour: Some(colour),
    }));
    if palettes.scheme.as_deref() != Some(LIVE_SCHEME) {
        steps.push(PaletteAction::SetScheme {
            scheme: Some(LIVE_SCHEME.to_owned()),
        });
    }
    steps
}

/// A library colour preset written into the `Live` scheme: its back,
/// accent, front and hit into the scheme's Primary, Secondary, Tertiary
/// and Accent slots (where it has them; else its slots in order), played.
#[must_use]
pub fn library_preset(palettes: &Palettes, preset: &ignition_library::Preset) -> Vec<PaletteAction> {
    use launcher_model::library_looks::scheme_slot;
    const SLOTS: [&str; 4] = ["back", "accent", "front", "hit"];
    let playing = palettes.scheme.as_deref().and_then(|name| palettes.scheme_named(name));
    let Some(base) = playing.or_else(|| palettes.schemes.first()) else {
        return Vec::new();
    };
    let named = SLOTS.iter().any(|slot| base.slots.contains_key(scheme_slot(slot)));
    let order: Vec<&String> = base.slots.keys().collect();
    let slots = SLOTS
        .iter()
        .enumerate()
        .filter_map(|(n, slot)| {
            let colour = preset.slots.get(*slot)?.clone();
            let target = if named {
                base.slots.contains_key(scheme_slot(slot)).then(|| scheme_slot(slot).to_owned())
            } else {
                order.get(n).map(|s| (*s).clone())
            };
            Some((target?, colour))
        })
        .collect();
    into_live(palettes, base, slots)
}

/// Colour `colour` of `preset` in the scheme's first slot, the next in the
/// second, and on: written into the `Live` scheme (the song's own slots'
/// names, its own colours kept), which plays.
#[must_use]
pub fn colour_preset(palettes: &Palettes, preset: &ColourPreset, colour: usize) -> Vec<PaletteAction> {
    let base = palettes.scheme.as_deref().and_then(|name| palettes.scheme_named(name));
    let Some(base) = base.filter(|_| !preset.colours.is_empty()) else {
        return Vec::new();
    };
    let slots = base
        .slots
        .keys()
        .enumerate()
        .map(|(k, slot)| (slot.clone(), preset.colours[(colour + k) % preset.colours.len()].0.clone()))
        .collect();
    into_live(palettes, base, slots)
}
