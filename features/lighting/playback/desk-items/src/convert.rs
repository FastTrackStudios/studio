//! **A show's lighting items made presses of a desk** (#1149, the owner's
//! "arrangement items make palette selections instead of controlling
//! lights themselves"): what each clip plays becomes an entry of a column,
//! and the clip a press of it, so the show plays the same and a hand can
//! take any of it from the desk.
//!
//! - A lane's scene clips (a set holding no palettes of its own: the
//!   library's scene by name) and look clips (the profile's look by name,
//!   which the stage plays for a scene entry naming it) become presses of a look column on the
//!   lane's target, one scene entry per scene. The lane plays that column;
//!   its presses stack in the item's cue stack as the clips did (tracking,
//!   crossfades), [`super::resolve`] keeping the timeline's priority.
//! - An effect clip with no tricks, timing or fan of its own (a hit, a
//!   chase) becomes a press of an FX column on what it played on (its own
//!   target, else its lane's), its entry an FX palette of the effect, its
//!   bars and parameters. Its column's lanes are new (a lane plays one
//!   column), as many as its overlapping presses need, after the item's.
//! - Anything else stays as it was: a cue, a look, a set with palettes of
//!   its own, an effect with tricks, a fan, a nested item. [`super::unreachable`]
//!   lists them.

use std::collections::BTreeMap;

use lighting_item::{Clip, ClipContent, Lane, LaneId, LightingItem};
use palette::{Body, Fx, Palette, PaletteKind, PaletteRef, Target};
use playback::{Column, ColumnId, Content, Desk, DeskAction, Entry, EntryId, Exclusive, Family, Mode, Tier};

/// A show converted: its items, the desk they press, and the FX palettes
/// its entries name (to add to the show's).
#[derive(Debug, Clone, Default)]
pub struct Converted {
    /// Each item, by its place in the input, as presses.
    pub items: Vec<LightingItem>,
    pub desk: Desk,
    pub palettes: Vec<Palette>,
}

/// What a convertible clip presses: a scene, or an effect as written.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Scene(String),
    Effect(Fx),
}

/// The entry `clip` (on a lane of `target`) can be a press of, if any.
fn kind_of(clip: &Clip) -> Option<Kind> {
    if clip.fan.is_some() {
        return None;
    }
    match &clip.content {
        ClipContent::Preset {
            kind: lighting_item::PresetKind::Set,
            name,
            palettes,
        } if palettes.is_empty() => Some(Kind::Scene(name.clone())),
        // A profile look: a scene entry naming it, which the stage plays
        // as the look (`show_cook::Stage::looks_named`).
        ClipContent::Look { look } => Some(Kind::Scene(look.clone())),
        ClipContent::Effect {
            effect,
            bars,
            params,
            tricks: None,
            trick_preset,
            timing,
        } if timing.is_default() => Some(Kind::Effect(Fx {
            effect: effect.clone(),
            bars: *bars,
            params: params.clone(),
            trick_preset: trick_preset.clone(),
        })),
        _ => None,
    }
}

/// The desk being made: its columns by (scene or FX, target), the FX
/// palettes named so far.
#[derive(Default)]
struct Making {
    columns: Vec<Column>,
    by: BTreeMap<(bool, String), ColumnId>,
    fx: Vec<Palette>,
    /// The show's own palettes: an FX palette there playing the same is
    /// named, a name there is never made again.
    taken: palette::Palettes,
}

impl Making {
    /// The column of scenes (`scenes`) or FX on `target`, made if new, named
    /// `name` (made unique).
    fn column(&mut self, scenes: bool, target: Option<&Target>, name: &str) -> ColumnId {
        let key = (scenes, format!("{target:?}"));
        if let Some(id) = self.by.get(&key) {
            return *id;
        }
        let id = ColumnId(u32::try_from(self.columns.len() + 1).unwrap_or(u32::MAX));
        let mut unique = name.to_string();
        let mut n = 2;
        while self.columns.iter().any(|c| c.name == unique) {
            unique = format!("{name} {n}");
            n += 1;
        }
        let (family, exclusive) = if scenes {
            (Family::Look, Exclusive::One)
        } else {
            (Family::Fx, Exclusive::Any)
        };
        self.columns.push(Column {
            exclusive,
            tier: Tier::Look,
            ..Column::new(id, unique, target.cloned(), family)
        });
        self.by.insert(key, id);
        id
    }

    /// The name of `column`'s entry pressing `kind`, made if new.
    fn entry(&mut self, column: ColumnId, kind: &Kind) -> String {
        let palette = match kind {
            Kind::Scene(_) => None,
            Kind::Effect(fx) => Some(self.fx_palette(fx)),
        };
        let content = match (kind, &palette) {
            (Kind::Scene(scene), _) => Content::Scene { scene: scene.clone() },
            (Kind::Effect(_), Some(name)) => Content::Palette {
                palette: PaletteRef {
                    kind: PaletteKind::Fx,
                    name: name.clone(),
                },
            },
            (Kind::Effect(_), None) => unreachable!("an effect has its palette"),
        };
        let name = match kind {
            Kind::Scene(scene) => scene.clone(),
            Kind::Effect(_) => palette.unwrap_or_default(),
        };
        let column = self.columns.iter_mut().find(|c| c.id == column).expect("made above");
        if !column.entries.iter().any(|e| e.name == name) {
            let id = EntryId(u32::try_from(column.entries.len() + 1).unwrap_or(u32::MAX));
            column.entries.push(Entry {
                id,
                name: name.clone(),
                content,
                mode: Mode::Latch,
                releases_all: false,
                tags: Vec::new(),
            });
        }
        name
    }

    /// The FX palette playing `fx`, made if new: named for its effect (and
    /// a number when the effect is played more than one way).
    fn fx_palette(&mut self, fx: &Fx) -> String {
        let body = Body::Fx(fx.clone());
        if let Some(found) = self.fx.iter().chain(&self.taken.palettes).find(|p| p.body == body) {
            return found.name.clone();
        }
        let mut name = fx.effect.clone();
        let mut n = 2;
        while self.fx.iter().any(|p| p.name == name) || self.taken.get(PaletteKind::Fx, &name).is_some() {
            name = format!("{} {n}", fx.effect);
            n += 1;
        }
        self.fx.push(Palette::new(name.clone(), Body::Fx(fx.clone())));
        name
    }
}

/// `items` as presses of one desk made for them (see the module), with the
/// show's own `palettes` (an FX palette there that plays the same is
/// pressed; the new ones are [`Converted::palettes`]).
///
/// # Panics
/// Never: the desk is made of columns and entries named uniquely here.
#[must_use]
pub fn convert(items: &[LightingItem], palettes: &palette::Palettes) -> Converted {
    let mut making = Making {
        taken: palettes.clone(),
        ..Making::default()
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mut lit = item.clone();
        // Scenes: the lane's own column.
        for lane in &mut lit.lanes {
            let scenes: Vec<(lighting_item::ClipId, String)> = item
                .clips_on(lane.id)
                // On the lane's own target: a clip aimed elsewhere stays.
                .filter(|clip| clip.target.is_none() || clip.target == lane.target)
                .filter_map(|clip| match kind_of(clip) {
                    Some(Kind::Scene(scene)) => Some((clip.id, scene)),
                    _ => None,
                })
                .collect();
            if scenes.is_empty() {
                continue;
            }
            let column = making.column(true, lane.target.as_ref(), &lane.name);
            lane.column = Some(column);
            for (id, scene) in scenes {
                let entry = making.entry(column, &Kind::Scene(scene));
                if let Some(clip) = lit.clips.get_mut(&id) {
                    clip.content = ClipContent::Press { entry };
                }
            }
        }
        // Effects: lanes of their columns, after the item's, packed.
        let mut next_lane = item.lanes.iter().map(|l| l.id.0).max().unwrap_or(0) + 1;
        let mut fx_lanes: Vec<(ColumnId, LaneId, f64)> = Vec::new();
        let effects: Vec<&Clip> = item.lanes.iter().flat_map(|lane| item.clips_in_order(lane.id)).collect();
        for clip in effects {
            let Some(kind @ Kind::Effect(_)) = kind_of(clip) else { continue };
            let lane = item.lane(clip.lane).expect("a clip's lane is there");
            // A muted lane's clips stay muted where they are.
            if lane.muted {
                continue;
            }
            let target = clip.target.as_ref().or(lane.target.as_ref());
            let column = making.column(false, target, &format!("{} FX", lane.name));
            let entry = making.entry(column, &kind);
            let free = fx_lanes
                .iter_mut()
                .find(|(c, _, free_at)| *c == column && *free_at <= clip.start + 1e-9);
            let lane_id = match free {
                Some((_, id, free_at)) => {
                    *free_at = clip.end();
                    *id
                }
                None => {
                    let id = LaneId(next_lane);
                    next_lane += 1;
                    let name = making
                        .columns
                        .iter()
                        .find(|c| c.id == column)
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                    lit.lanes.push(Lane {
                        target: target.cloned(),
                        column: Some(column),
                        ..Lane::new(id, name)
                    });
                    fx_lanes.push((column, id, clip.end()));
                    id
                }
            };
            if let Some(moved) = lit.clips.get_mut(&clip.id) {
                moved.lane = lane_id;
                moved.target = None;
                moved.content = ClipContent::Press { entry };
            }
        }
        // A lane its clips all left is gone.
        let used: std::collections::BTreeSet<LaneId> = lit.clips.values().map(|clip| clip.lane).collect();
        lit.lanes
            .retain(|lane| used.contains(&lane.id) || item.clips_on(lane.id).next().is_none());
        out.push(lit);
    }
    let mut desk = Desk::default();
    for (index, column) in making.columns.into_iter().enumerate() {
        desk = desk
            .apply(&DeskAction::AddColumn { column, index })
            .expect("columns and entries named uniquely here");
    }
    Converted {
        items: out,
        desk,
        palettes: making.fx,
    }
}
