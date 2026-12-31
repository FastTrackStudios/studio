//! The cue editor's model, as pure functions: what it lists (a lighting
//! item's clips, the show's cues) and what each of its buttons asks for,
//! each a contract action: a clip's level, fades and speed are
//! `lighting_item`'s, a cue's colour is the show's (`show::ShowAction`),
//! a cue placed on the timeline is a clip added to the item.

pub mod envelopes;

use std::collections::BTreeMap;

use item::ItemId;
use lighting_item::{Clip, ClipContent, ClipId, ClipParam, Edit, LaneId, LightingItem, LightingItemAction};
use project::ProjectState;
use show::{Appearance, CueId, CueListId, CueValue, ShowAction};

/// What the editor shows for one lighting item.
#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    pub item: ItemId,
    pub lanes: Vec<(LaneId, String)>,
    pub clips: Vec<ClipRow>,
    pub cues: Vec<CueChip>,
    /// Where the playhead is in the item, beats from its start.
    pub at: f64,
    /// The show's library: its palette's named colours, what a palette
    /// clip's swatch recolours.
    pub library: show::Library,
    /// The show's typed palettes (#868): a colour named here is drawn and
    /// recoloured here before the library's.
    pub palettes: palette::Palettes,
    /// The cue taken by hand over the items, if one is (the engine says).
    pub hand: Option<(CueListId, CueId)>,
}

/// One clip, as the editor lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRow {
    pub id: ClipId,
    pub lane: LaneId,
    pub lane_name: String,
    pub name: String,
    pub colour: Option<String>,
    /// Beats from the item's start.
    pub start: f64,
    pub length: f64,
    pub intensity: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub speed: f64,
    pub phase: f64,
    /// The cue it plays, when it plays one.
    pub cue: Option<(CueListId, CueId)>,
    /// The palette colour it plays, when it plays one.
    pub palette: Option<String>,
    /// The library effects its cue runs (a chase), each its part's index in
    /// the cue and its loop length in bars (its rate).
    pub effects: Vec<(usize, String, f32)>,
    /// It plays an effect: one whose size an envelope can move.
    pub is_effect: bool,
    /// Its envelopes' points, in beats from its start.
    pub envelopes: BTreeMap<ClipParam, Vec<curve::Point>>,
    /// The playhead is inside it.
    pub playing: bool,
}

/// One of the show's cues, to place.
#[derive(Debug, Clone, PartialEq)]
pub struct CueChip {
    pub list: CueListId,
    pub cue: CueId,
    pub name: String,
    pub colour: Option<String>,
    /// What it sets (what a swatch recolours).
    pub values: Vec<CueValue>,
    pub label: Option<String>,
}

/// What a button asks for: a lighting item's edit, or the show's (several
/// as one step).
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Change {
    Item(LightingItemAction),
    Show(Vec<ShowAction>),
    /// The show's palettes, one step (`palette.*`).
    Palette(Vec<palette::PaletteAction>),
    /// The cue list by hand: GO, back, go to, release (the engine's).
    Hand(show::HandAction),
}

/// A colour the editor offers: its name, its levels, and how it's drawn.
pub struct Swatch {
    pub name: &'static str,
    pub rgb: (f32, f32, f32),
    pub css: &'static str,
}

/// The colours a cue can be set to with one press.
pub const SWATCHES: [Swatch; 7] = [
    Swatch {
        name: "Red",
        rgb: (1.0, 0.05, 0.05),
        css: "#ff3030",
    },
    Swatch {
        name: "Amber",
        rgb: (1.0, 0.55, 0.0),
        css: "#ffb030",
    },
    Swatch {
        name: "Green",
        rgb: (0.1, 1.0, 0.2),
        css: "#30e050",
    },
    Swatch {
        name: "Cyan",
        rgb: (0.0, 0.9, 1.0),
        css: "#20d8ff",
    },
    Swatch {
        name: "Blue",
        rgb: (0.1, 0.3, 1.0),
        css: "#2f6fff",
    },
    Swatch {
        name: "Magenta",
        rgb: (1.0, 0.1, 0.8),
        css: "#ff30d0",
    },
    Swatch {
        name: "White",
        rgb: (1.0, 1.0, 1.0),
        css: "#ffffff",
    },
];

/// The editor for lighting item `item` of `project`, the playhead at `now`
/// seconds. None when it isn't a lighting item.
pub fn editor(project: &ProjectState, item: ItemId, now: f64) -> Option<Editor> {
    let found = project.items.get(item)?;
    let lights = LightingItem::from_data(&found.data).filter(|_| found.kind == lighting_item::KIND)?;
    let from = project.tempo.beats_at(time::Seconds(found.position)).0;
    let at = project.tempo.beats_at(time::Seconds(now)).0 - from;
    let lanes: Vec<(LaneId, String)> = lights.lanes.iter().map(|lane| (lane.id, lane.name.clone())).collect();
    let clips = lights
        .clips
        .values()
        .map(|clip| {
            let (name, colour, cue) = named(project, &clip.content);
            let palette = match &clip.content {
                ClipContent::Preset {
                    kind: lighting_item::PresetKind::Colour,
                    name,
                    ..
                } => Some(name.clone()),
                _ => None,
            };
            let effects = match &clip.content {
                ClipContent::Cue { list, cue } => project
                    .show
                    .cue(*list, *cue)
                    .map(|found| {
                        found
                            .parts
                            .iter()
                            .enumerate()
                            .filter_map(|(index, part)| match part {
                                show::Part::Effect(effect) => Some((index, effect.effect.clone(), bars_of(effect, &project.show.library))),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            ClipRow {
                id: clip.id,
                lane: clip.lane,
                lane_name: lanes
                    .iter()
                    .find(|(id, _)| *id == clip.lane)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default(),
                name,
                colour,
                start: clip.start,
                length: clip.length,
                intensity: clip.intensity,
                fade_in: clip.fade_in,
                fade_out: clip.fade_out,
                speed: clip.speed,
                phase: clip.phase,
                cue,
                palette,
                effects,
                is_effect: matches!(clip.content, ClipContent::Effect { .. }),
                envelopes: clip.envelopes.clone(),
                playing: clip.start <= at && at < clip.start + clip.length,
            }
        })
        .collect();
    let cues = project
        .show
        .lists
        .iter()
        .flat_map(|list| {
            list.cues.iter().map(|cue| CueChip {
                list: list.id,
                cue: cue.id,
                name: cue.name.clone(),
                colour: cue.appearance.as_ref().map(|a| a.color.clone()),
                values: cue.values.clone(),
                label: cue.appearance.as_ref().and_then(|a| a.label.clone()),
            })
        })
        .collect();
    Some(Editor {
        item,
        lanes,
        clips,
        cues,
        at,
        library: project.show.library.clone(),
        palettes: project.show.palettes.clone(),
        hand: None,
    })
}

/// What a clip plays, by name, in its cue's colour, and the cue.
fn named(project: &ProjectState, content: &ClipContent) -> (String, Option<String>, Option<(CueListId, CueId)>) {
    match content {
        ClipContent::Cue { list, cue } => match project.show.cue(*list, *cue) {
            Some(found) => (
                found.name.clone(),
                found.appearance.as_ref().map(|a| a.color.clone()),
                Some((*list, *cue)),
            ),
            None => (format!("cue {} (gone)", cue.0), None, Some((*list, *cue))),
        },
        ClipContent::Look { look } => (look.clone(), None, None),
        ClipContent::Effect { effect, .. } => (effect.clone(), None, None),
        ClipContent::Preset { name, .. } => (name.clone(), None, None),
        ClipContent::Item { item } => (format!("item {}", item.0), None, None),
        ClipContent::Press { entry } => (entry.clone(), None, None),
        ClipContent::Step { list, step } => (lighting_item_preview::step_name(&project.show, *list, *step), None, None),
    }
}

/// The step a level button takes.
pub const LEVEL_STEP: f64 = 0.1;
/// The step a fade button takes, beats.
pub const FADE_STEP: f64 = 0.5;

/// `row`'s level moved by `by`, kept within 0 to 1.
pub fn level(editor: &Editor, row: &ClipRow, by: f64) -> Change {
    let intensity = ((row.intensity + by) * 100.0).round() / 100.0;
    item_edit(
        editor,
        Edit::SetClipIntensity {
            clip: row.id,
            intensity: intensity.clamp(0.0, 1.0),
        },
    )
}

/// `row`'s fades moved by `fade_in` and `fade_out` beats, kept at 0 or more
/// and inside the clip.
pub fn fades(editor: &Editor, row: &ClipRow, fade_in: f64, fade_out: f64) -> Change {
    let fade_in = (row.fade_in + fade_in).clamp(0.0, row.length);
    let fade_out = (row.fade_out + fade_out).clamp(0.0, row.length - fade_in);
    item_edit(
        editor,
        Edit::SetClipFades {
            clip: row.id,
            fade_in,
            fade_out,
        },
    )
}

/// `row` played `factor` times as fast (a chase's rate), kept within the
/// item's range.
pub fn speed(editor: &Editor, row: &ClipRow, factor: f64) -> Change {
    item_edit(
        editor,
        Edit::SetClipSpeed {
            clip: row.id,
            speed: (row.speed * factor).clamp(0.125, 8.0),
            phase: row.phase,
        },
    )
}

/// The cue `row` plays made `swatch`'s colour: each fixture the cue sets a
/// colour on gets the swatch's levels instead (its level, pan and tilt
/// kept), and the cue's colour in the list follows. Both as one step. None
/// for a clip that plays no cue.
pub fn colour(editor: &Editor, row: &ClipRow, swatch: &Swatch) -> Option<Change> {
    use fixture::{Attribute, ColorChannel};
    let (list, cue) = row.cue?;
    let found = editor.cues.iter().find(|chip| chip.list == list && chip.cue == cue)?;
    let lit: Vec<u32> = {
        let mut chans: Vec<u32> = found
            .values
            .iter()
            .filter(|v| matches!(v.attr, Attribute::ColorAdd { .. }))
            .map(|v| v.chan)
            .collect();
        chans.dedup();
        chans
    };
    let mut values: Vec<CueValue> = found
        .values
        .iter()
        .filter(|v| !matches!(v.attr, Attribute::ColorAdd { .. }))
        .cloned()
        .collect();
    let (r, g, b) = swatch.rgb;
    for chan in lit {
        for (channel, value) in [(ColorChannel::Red, r), (ColorChannel::Green, g), (ColorChannel::Blue, b)] {
            values.push(CueValue {
                chan,
                attr: Attribute::ColorAdd { channel },
                value,
            });
        }
    }
    let appearance = Some(Appearance {
        color: swatch.css.into(),
        label: found.label.clone(),
    });
    Some(Change::Show(vec![
        ShowAction::SetValues { list, cue, values },
        ShowAction::SetCueAppearance { list, cue, appearance },
    ]))
}

/// An effect part's loop length in bars: its own `bars` param, else the
/// part's, else its recipe's in the library (`timing.measure`), else one.
fn bars_of(effect: &show::EffectPart, library: &show::Library) -> f32 {
    let recipe = || {
        let json = library.effects.get(&effect.effect)?;
        let value: serde_json::Value = serde_json::from_str(&json.0).ok()?;
        value["timing"]["measure"].as_f64().map(|bars| bars as f32)
    };
    effect.params.get("bars").copied().or(effect.bars).or_else(recipe).unwrap_or(1.0)
}

/// The chase `row`'s cue runs made `factor` times as fast: its loop length
/// in bars divided by `factor` (the cue's effect part's `bars`, as the cue
/// engine reads it), kept within an eighth of a bar and 64 bars. None for a
/// clip whose cue runs no effect.
pub fn chase_rate(row: &ClipRow, factor: f32) -> Option<Change> {
    let (list, cue) = row.cue?;
    let (index, _, bars) = row.effects.first()?;
    let value = ((bars / factor) * 1000.0).round() / 1000.0;
    Some(Change::Show(vec![ShowAction::SetEffectParam {
        list,
        cue,
        index: *index,
        name: "bars".into(),
        value: value.clamp(0.125, 64.0),
    }]))
}

/// The palette colour `row` plays made `swatch`'s: the entry itself, so
/// everything using it changes (`show::ShowAction::SetLibrary`, the whole
/// library with that one colour's levels changed). None for a clip that
/// plays no palette colour, or one the library doesn't name.
pub fn palette(editor: &Editor, row: &ClipRow, swatch: &Swatch) -> Option<Change> {
    let name = row.palette.as_ref()?;
    // A typed colour palette (or the one the scheme in use's slot names): replaced.
    if let Some(found) = typed_colour(&editor.palettes, name) {
        let mut palette = found.clone();
        if let palette::Body::Colour(colour) = &mut palette.body {
            (colour.red, colour.green, colour.blue) = swatch.rgb;
        }
        return Some(Change::Palette(vec![palette::PaletteAction::ReplacePalette {
            kind: palette::PaletteKind::Colour,
            name: found.name.clone(),
            palette,
        }]));
    }
    let mut library = editor.library.clone();
    let entry = library
        .colours
        .iter_mut()
        .find(|json| serde_json::from_str::<serde_json::Value>(&json.0).is_ok_and(|v| v["name"].as_str() == Some(name)))?;
    let mut colour: serde_json::Value = serde_json::from_str(&entry.0).ok()?;
    let (red, green, blue) = swatch.rgb;
    colour["red"] = serde_json::json!(red);
    colour["green"] = serde_json::json!(green);
    colour["blue"] = serde_json::json!(blue);
    entry.0 = colour.to_string();
    Some(Change::Show(vec![ShowAction::SetLibrary { library }]))
}

/// A palette colour's levels as CSS, for its swatch (None when the library
/// doesn't name it).
pub fn palette_css(editor: &Editor, name: &str) -> Option<String> {
    if let Some(palette::Body::Colour(c)) = typed_colour(&editor.palettes, name).map(|p| &p.body) {
        let level = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        return Some(format!("#{:02x}{:02x}{:02x}", level(c.red), level(c.green), level(c.blue)));
    }
    let colour = editor
        .library
        .colours
        .iter()
        .filter_map(|json| serde_json::from_str::<serde_json::Value>(&json.0).ok())
        .find(|v| v["name"].as_str() == Some(name))?;
    let level = |key: &str| (colour[key].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!("#{:02x}{:02x}{:02x}", level("red"), level("green"), level("blue")))
}

/// The typed colour palette `name` is (one colour, not a split): its own,
/// else the one the scheme in use's slot of that name names.
fn typed_colour<'a>(palettes: &'a palette::Palettes, name: &str) -> Option<&'a palette::Palette> {
    let colour = |name: &str| {
        palettes
            .get(palette::PaletteKind::Colour, name)
            .filter(|p| matches!(p.body, palette::Body::Colour(_)))
    };
    colour(name).or_else(|| {
        let scheme = palettes.scheme_named(palettes.scheme.as_deref()?)?;
        colour(scheme.slots.get(name)?)
    })
}

/// Beats a cue placed from the editor lasts.
pub const PLACED_BEATS: f64 = 4.0;

/// `chip` placed on the timeline at the playhead (on its beat), on the
/// first lane free there for [`PLACED_BEATS`]: a new clip in the item.
/// None when every lane is taken there.
pub fn place(editor: &Editor, chip: &CueChip) -> Option<Change> {
    let at = editor.at.max(0.0).floor();
    let end = at + PLACED_BEATS;
    let free = |lane: LaneId| {
        !editor
            .clips
            .iter()
            .any(|c| c.lane == lane && c.start < end && at < c.start + c.length)
    };
    let (lane, _) = editor.lanes.iter().find(|(lane, _)| free(*lane))?;
    let id = ClipId(editor.clips.iter().map(|c| c.id.0).max().unwrap_or(0) + 1);
    let clip = Clip::new(
        id,
        *lane,
        at,
        PLACED_BEATS,
        ClipContent::Cue {
            list: chip.list,
            cue: chip.cue,
        },
    );
    Some(item_edit(editor, Edit::AddClip { clip }))
}

fn item_edit(editor: &Editor, edit: Edit) -> Change {
    Change::Item(LightingItemAction::EditLighting { id: editor.item, edit })
}

#[cfg(test)]
mod tests;
