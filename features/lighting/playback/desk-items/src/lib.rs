//! **The desk, live, as a lighting item** (#1149 step 3): what's selected
//! and held on a show's desk ([`playback::Live`]) turned into one lighting
//! item the engine plays with the timeline's, so the desk's columns reach
//! the wire by the same evaluator, blends and safety stage as everything
//! else.
//!
//! - A lane per column, on the column's target, in the desk's order (a
//!   later column on top of an earlier one at the same tier).
//! - A clip per live entry and per held flash, as long as anything plays,
//!   at a priority above every timeline clip ([`priority`]: a look column
//!   at [`LOOK_PRIORITY`], a pin over it, a hit over everything), so a
//!   column overrides what the timeline sets of its family and leaves the
//!   rest; nothing selected, nothing played: the timeline shows through.
//! - What an entry plays ([`content`]): a colour, position or beam palette
//!   as the palettes the show lays by name; an intensity palette as its
//!   level; an FX palette as its effect; a scene by name; an OFF as dark
//!   (an intensity, colour, hit or look column) or as nothing (FX,
//!   position, beam: the timeline's shows); an automation's button as
//!   nothing.
//! - Its parameters ([`playback::Params`]): level as the clip's intensity,
//!   rate as its speed, phase as its phase. An entry's fade waits for
//!   presses that carry their time (#1149 step 5): a desk clip starts with
//!   the timeline. Size is the effect's to read (none does yet).
//!
//! **The timeline's presses** (#1149 step 4): a lighting item's lane that
//! plays a column ([`Lane::column`]) holds presses of its entries
//! ([`ClipContent::Press`]). [`resolve`] makes each the clip a hand
//! selecting that entry makes (the same content, the column's target, its
//! tier's priority), over the press's own time, fades, level, rate and
//! phase: what the timeline presses and what a hand presses light alike.
//! A column is the timeline's unless someone else has something live on
//! it ([`timelines`]); its presses then wait (until the hand lets go: the
//! override rule of step 5 refines it). [`unreachable`] lists what an item
//! plays that no press could.

use lighting_item::{Blend, Clip, ClipContent, ClipId, Lane, LaneId, LightingItem, Palettes, PresetKind};
use palette::{Body, PaletteKind, Position};
use playback::{Column, ColumnId, Content, Desk, Entry, Family, Live, Owner, Params, Tier};

/// A look column's priority: above every timeline clip (the timeline's
/// run 2 to 4, Daslight's).
pub const LOOK_PRIORITY: u8 = 10;
/// A pin column's.
pub const PIN_PRIORITY: u8 = 11;
/// A hit column's: over everything.
pub const HIT_PRIORITY: u8 = 12;

/// How long a desk clip lasts, beats: longer than anything plays.
pub const FOREVER_BEATS: f64 = 1.0e7;

/// The priority a column of `tier` plays at.
#[must_use]
pub fn priority(tier: Tier) -> u8 {
    match tier {
        Tier::Look => LOOK_PRIORITY,
        Tier::Pin => PIN_PRIORITY,
        Tier::Hit => HIT_PRIORITY,
    }
}

/// What `entry` of a column of `family` plays, with the show's `palettes`;
/// none when it plays nothing (an automation's button, an OFF of a family
/// whose rest is the timeline's, a palette the show doesn't have).
#[must_use]
pub fn content(entry: &Entry, family: Family, palettes: &palette::Palettes) -> Option<ClipContent> {
    let set = |palettes: Palettes| ClipContent::Preset { kind: PresetKind::Set, name: entry.name.clone(), palettes };
    match &entry.content {
        Content::Nothing => None,
        Content::Off => match family {
            Family::Intensity | Family::Colour | Family::Hit | Family::Look | Family::Special => Some(set(Palettes { level: Some(0.0), ..Palettes::default() })),
            Family::Fx | Family::Position | Family::Beam | Family::Auto => None,
        },
        Content::Scene { scene } => Some(ClipContent::Preset { kind: PresetKind::Set, name: scene.clone(), palettes: Palettes::default() }),
        Content::Palette { palette } => match palette.kind {
            PaletteKind::Colour => Some(set(Palettes { colour: Some(palette.name.clone()), ..Palettes::default() })),
            PaletteKind::Beam => Some(set(Palettes { beam: Some(palette.name.clone()), ..Palettes::default() })),
            PaletteKind::Position => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Position(Position::Direction { x, y, z })) => Some(set(Palettes { direction: Some(patch::Vec3 { x: *x, y: *y, z: *z }), ..Palettes::default() })),
                Some(Body::Position(Position::FocusPoint { .. })) => Some(set(Palettes { position: Some(palette.name.clone()), ..Palettes::default() })),
                _ => None,
            },
            PaletteKind::Intensity => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Intensity(intensity)) => Some(set(Palettes { level: Some(f64::from(intensity.level)), ..Palettes::default() })),
                _ => None,
            },
            PaletteKind::Fx => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Fx(fx)) => Some(ClipContent::Effect {
                    effect: fx.effect.clone(),
                    bars: fx.bars,
                    params: fx.params.clone(),
                    tricks: None,
                    trick_preset: fx.trick_preset.clone(),
                    timing: lighting_item::TimingOverride::default(),
                }),
                _ => None,
            },
        },
    }
}

/// One clip of `column`'s lane playing `entry` with `params`, numbered `id`.
fn clip(id: u32, column: &Column, content: ClipContent, params: &Params) -> Clip {
    Clip {
        intensity: f64::from(params.level.clamp(0.0, 1.0)),
        speed: f64::from(params.rate),
        phase: f64::from(params.phase / 360.0).clamp(0.0, 1.0),
        blend: Blend::Ltp,
        priority: priority(column.tier),
        ..Clip::new(ClipId(id), LaneId(column.id.0), 0.0, FOREVER_BEATS, content)
    }
}

/// The desk, as `live` has it, as one lighting item's content: a lane per
/// column, a clip per live entry and held flash. Empty (no lanes) for a
/// desk with no columns.
#[must_use]
pub fn lights(desk: &Desk, live: &Live, palettes: &palette::Palettes) -> LightingItem {
    let mut lanes = Vec::new();
    let mut clips = std::collections::BTreeMap::new();
    let mut next = 1;
    for column in &desk.columns {
        lanes.push(Lane { target: column.target.clone(), ..Lane::new(LaneId(column.id.0), column.name.clone()) });
        let Some(state) = live.columns.get(&column.id) else { continue };
        for id in state.live.iter().chain(&state.held) {
            let Some(entry) = column.entry(*id) else { continue };
            let Some(content) = content(entry, column.family, palettes) else { continue };
            let made = clip(next, column, content, &state.params);
            clips.insert(made.id, made);
            next += 1;
        }
    }
    LightingItem { lanes, clips }
}

/// The desk as an item the engine plays beside the timeline's: on `track`,
/// from the timeline's start, as long as anything plays. None while
/// nothing on the desk plays (no clip).
#[must_use]
pub fn item(desk: &Desk, live: &Live, palettes: &palette::Palettes, (id, track): (item::ItemId, track::TrackId)) -> Option<item::Item> {
    let lights = lights(desk, live, palettes);
    (!lights.clips.is_empty()).then(|| lights.item(id, track, 0.0, FOREVER_BEATS))
}

/// Whether `column` is the timeline's: nobody else has anything of it live
/// or held (a hand or the automation that let go gives it back).
#[must_use]
pub fn timelines(live: &Live, column: ColumnId) -> bool {
    live.columns.get(&column).is_none_or(|state| state.owner == Owner::Timeline || (state.live.is_empty() && state.held.is_empty()))
}

/// The column `lane` of `lighting` plays, as `desk` has it.
fn column_of<'d>(lighting: &LightingItem, lane: LaneId, desk: &'d Desk) -> Option<&'d Column> {
    desk.column(lighting.lane(lane)?.column?)
}

/// `lighting` with its presses resolved against the desk: each the clip a
/// hand selecting its entry makes, over the press's time; a press of a
/// column someone else holds, of an entry its column doesn't have, on a
/// lane that plays no column, or of an entry that plays nothing, gone.
/// Its other clips as they are.
#[must_use]
pub fn resolve(lighting: &LightingItem, desk: &Desk, live: &Live, palettes: &palette::Palettes) -> LightingItem {
    let mut resolved = lighting.clone();
    resolved.clips.retain(|_, clip| {
        let ClipContent::Press { entry } = &clip.content else { return true };
        let Some(column) = column_of(lighting, clip.lane, desk) else { return false };
        if !timelines(live, column.id) {
            return false;
        }
        let Some(content) = column.entries.iter().find(|e| e.name == *entry).and_then(|e| content(e, column.family, palettes)) else {
            return false;
        };
        clip.content = content;
        clip.target.clone_from(&column.target);
        clip.priority = priority(column.tier);
        clip.blend = Blend::Ltp;
        true
    });
    resolved
}

/// Whether `lighting` presses anything.
#[must_use]
pub fn presses(lighting: &LightingItem) -> bool {
    lighting.clips.values().any(|clip| matches!(clip.content, ClipContent::Press { .. }))
}

/// [`resolve`] for an item of the engine's: a lighting item that presses
/// anything with its presses resolved, any other as it is.
#[must_use]
pub fn resolve_item(item: &item::Item, desk: &Desk, live: &Live, palettes: &palette::Palettes) -> item::Item {
    match (item.kind == lighting_item::KIND).then(|| LightingItem::from_data(&item.data)).flatten() {
        Some(lighting) if presses(&lighting) => item::Item { data: resolve(&lighting, desk, live, palettes).to_data(), ..item.clone() },
        _ => item.clone(),
    }
}

/// What `lighting` plays that no press of the desk could (the clips a
/// show written as presses has none of): every clip that isn't a press,
/// and every press on a lane that plays no column of `desk` or of an entry
/// its column doesn't have. By id.
#[must_use]
pub fn unreachable(lighting: &LightingItem, desk: &Desk) -> Vec<ClipId> {
    lighting
        .clips
        .values()
        .filter(|clip| match &clip.content {
            ClipContent::Press { entry } => column_of(lighting, clip.lane, desk).is_none_or(|column| column.entries.iter().all(|e| e.name != *entry)),
            _ => true,
        })
        .map(|clip| clip.id)
        .collect()
}

#[cfg(test)]
mod tests;
