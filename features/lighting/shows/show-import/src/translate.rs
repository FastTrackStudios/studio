//! An old song's lighting (its cue list and its hits) as one lighting item:
//! lanes by role, a set of palettes per cue on each role the cue lights, a
//! looks lane, and lanes of hits (effect clips whose effect fires once).

use std::collections::BTreeMap;

use lighting_item::{Clip, ClipContent, ClipId, EffectRef, Lane, LaneId, LightingItem, Palettes, PresetKind, Target};
use serde::Deserialize;
use serde_json::Value;

use crate::clock::beat_of;

/// The looks lane.
pub const LOOKS: LaneId = LaneId(1);
/// The first role lane; roles follow in the order the cues first name them.
pub const FIRST_ROLE: u32 = 10;
/// The first hits lane.
pub const FIRST_HITS: u32 = 100;

/// The shortest a hit's clip is drawn, in beats.
const SHORTEST_HIT: f64 = 0.25;

/// An old song file's parts this reads (`data/songs/<set>/<song>.json`).
#[derive(Debug, Clone, Deserialize)]
pub struct OldSong {
    pub name: String,
    pub sections: Vec<OldSection>,
    pub cues: Vec<OldCue>,
    #[serde(default)]
    pub triggers: Vec<OldTrigger>,
    #[serde(default)]
    pub markers: Vec<Value>,
    #[serde(default)]
    pub library: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OldSection {
    pub name: String,
    pub bars: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OldPlace {
    pub bar: u32,
    pub beat: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OldCue {
    pub name: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub fade_secs: f64,
    #[serde(default)]
    pub timing: Option<Value>,
    #[serde(default = "yes")]
    pub block: bool,
    pub resolved: OldPlace,
    #[serde(default)]
    pub recipes: Vec<Value>,
    #[serde(default)]
    pub values: Vec<Value>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct OldTrigger {
    pub name: String,
    pub resolved: OldPlace,
    #[serde(default)]
    pub hold: bool,
    pub recipe: Value,
}

/// Something of the old song not carried into the item, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotCarried {
    pub what: String,
    pub why: String,
}

/// What the translation made and counted.
#[derive(Debug, Clone, Default)]
pub struct Translation {
    pub item: LightingItem,
    /// The hits' shapes, each an FX palette for the show's library: its
    /// name and the old recipe (`light_show::Recipe` as JSON).
    pub hit_shapes: BTreeMap<String, Value>,
    /// Each cue's name at its beat (the project's markers).
    pub cue_marks: Vec<(f64, String)>,
    /// Each section: start and end beat, name (the project's regions).
    pub sections: Vec<(f64, f64, String)>,
    /// Where the song's last bar ends, in beats.
    pub end_beat: f64,
    pub counts: Counts,
    pub not_carried: Vec<NotCarried>,
    /// The cues whose fade the clips carry (each `"name" (seconds)`).
    pub faded: Vec<String>,
}

/// How much of the old song came across.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub cues: usize,
    pub cues_carried: usize,
    /// Cue recipes: palette steps, effects, looks.
    pub recipes: usize,
    pub recipes_carried: usize,
    pub effects: usize,
    pub effects_carried: usize,
    pub looks: usize,
    pub looks_carried: usize,
    pub hits: usize,
    pub hits_carried: usize,
    pub sections: usize,
    pub role_lanes: usize,
    pub hit_lanes: usize,
    pub clips: usize,
}

/// A role's part of one cue, as it comes to one palettes clip.
#[derive(Debug, Default)]
struct Part {
    role: String,
    palettes: Palettes,
    /// Where the cue first runs one of the role's effects, among its
    /// effects.
    first_effect: Option<usize>,
    /// The cue's recipe order broke "palettes, then effects" for this
    /// role (an effect before a step on the same role).
    reordered: bool,
}

/// Translate `song` played to `end_beat` (the song's last beat that
/// sounds; its sections may run past).
#[must_use]
pub fn translate(song: &OldSong, end_beat: f64, bpm_at: &dyn Fn(f64) -> f64) -> Translation {
    let mut out = Translation::default();
    let bars: Vec<f64> = song.sections.iter().map(|s| s.bars).collect();
    let starts = crate::clock::bar_starts(&bars);
    out.end_beat = end_beat;
    sections(song, &mut out);
    let beats: Vec<f64> = song.cues.iter().map(|c| beat_of(&starts, c.resolved.bar, c.resolved.beat)).collect();
    let mut roles: Vec<String> = Vec::new();
    let mut clips: Vec<Clip> = Vec::new();
    let mut next_id = 1_u32;
    let mut id = || {
        let this = ClipId(next_id);
        next_id += 1;
        this
    };
    out.counts.cues = song.cues.len();
    // Each role's clip now, and the looks lane's, by index in `clips`.
    let mut current: BTreeMap<String, usize> = BTreeMap::new();
    let mut current_look: Option<usize> = None;
    // The cues with a fade: carried as their clips' fades in.
    let mut faded: Vec<String> = Vec::new();
    for (i, cue) in song.cues.iter().enumerate() {
        let start = beats[i];
        let end = beats.get(i + 1).copied().unwrap_or(end_beat).min(end_beat);
        if end <= start {
            out.not_carried.push(NotCarried {
                what: format!("cue {:?}", cue.name),
                why: "it starts after the song's audio ends".into(),
            });
            continue;
        }
        // The cue's fade, as the show wrote it: its clips crossfade from
        // what's before them over it (in beats at the tempo there). Old
        // Studio's recorder never ran it (it froze the player at the song's
        // time), so the goldens differ while one runs: a stated difference.
        let fade = (cue.fade_secs * bpm_at(start) / 60.0).min(end - start);
        if cue.fade_secs > 0.0 {
            faded.push(format!("{:?} ({} s)", cue.name, cue.fade_secs));
        }
        let mut carried = true;
        let tracks = !cue.block;
        if !cue.values.is_empty() {
            carried = false;
            out.not_carried.push(NotCarried {
                what: format!("cue {:?}: {} direct values", cue.name, cue.values.len()),
                why: "direct channel values have no clip content".into(),
            });
        }
        if cue.fade_secs > 0.0 && cue.timing.as_ref().is_some_and(|t| !t.is_null()) {
            out.not_carried.push(NotCarried {
                what: format!("cue {:?}: per-class timing {}", cue.name, cue.timing.as_ref().map(Value::to_string).unwrap_or_default()),
                why: "a clip crossfades every attribute over one time".into(),
            });
        }
        out.cue_marks.push((start, cue.name.clone()));
        // Each role's part, in the order the cue first names the role.
        let mut parts: Vec<Part> = Vec::new();
        let part_of = |parts: &mut Vec<Part>, role: &str| -> usize {
            parts.iter().position(|p| p.role == role).unwrap_or_else(|| {
                parts.push(Part { role: role.to_string(), ..Part::default() });
                parts.len() - 1
            })
        };
        let mut looks: Vec<String> = Vec::new();
        for recipe in &cue.recipes {
            out.counts.recipes += 1;
            match read_recipe(recipe) {
                Ok(Recipe::Look(look)) => {
                    out.counts.looks += 1;
                    if parts.is_empty() {
                        out.counts.looks_carried += 1;
                        out.counts.recipes_carried += 1;
                        looks.push(look);
                    } else {
                        carried = false;
                        out.not_carried.push(NotCarried {
                            what: format!("cue {:?}: look {look:?}", cue.name),
                            why: "it comes after a role's part in the cue; the looks lane is under every role".into(),
                        });
                    }
                }
                Ok(Recipe::Steps { role, apply }) => {
                    let at = part_of(&mut parts, &role);
                    let part = &mut parts[at];
                    part.reordered |= !part.palettes.effects.is_empty();
                    merge(&mut part.palettes, apply);
                    out.counts.recipes_carried += 1;
                    note_role(&mut roles, &role);
                }
                Ok(Recipe::Effect { role, effect }) => {
                    out.counts.effects += 1;
                    out.counts.effects_carried += 1;
                    out.counts.recipes_carried += 1;
                    let at = part_of(&mut parts, &role);
                    parts[at].first_effect.get_or_insert(out.counts.effects);
                    parts[at].palettes.effects.push(effect);
                    note_role(&mut roles, &role);
                }
                Err(why) => {
                    carried = false;
                    if recipe.get("effect").is_some() {
                        out.counts.effects += 1;
                    }
                    out.not_carried.push(NotCarried {
                        what: format!("cue {:?}: recipe {recipe}", cue.name),
                        why,
                    });
                }
            }
        }
        if tracks && !looks.is_empty() {
            out.not_carried.push(NotCarried {
                what: format!("cue {:?}: its look over what it tracks", cue.name),
                why: "the looks lane is under the role lanes, so the roles it keeps from the cue before stay over its look".into(),
            });
        }
        // A cue that tracks keeps the roles it doesn't touch: their clips
        // run on to its end.
        if tracks {
            for (role, at) in &current {
                if !parts.iter().any(|p| &p.role == role)
                    && let Some(clip) = clips.get_mut(*at)
                    && (clip.end() - start).abs() < 1e-9
                {
                    clip.length = end - clip.start;
                }
            }
            if looks.is_empty()
                && let Some(clip) = current_look.and_then(|at| clips.get_mut(at))
                && (clip.end() - start).abs() < 1e-9
            {
                clip.length = end - clip.start;
            }
        }
        for look in looks {
            current_look = Some(clips.len());
            clips.push(Clip {
                fade_in: fade,
                ..Clip::new(id(), LOOKS, start, end - start, ClipContent::Look { look })
            });
        }
        // A take sets its palettes lane by lane and then runs its clips'
        // effects in the order the clips were laid down (by id): the
        // parts with effects first, in the order the cue runs them, so
        // the last effect on a fixture two roles share is the cue's last.
        parts.sort_by_key(|part| part.first_effect.unwrap_or(usize::MAX));
        for part in parts {
            let role = part.role;
            if part.reordered {
                out.not_carried.push(NotCarried {
                    what: format!("cue {:?}: the order of {role}'s steps and effects", cue.name),
                    why: "a palettes clip applies its palettes before its effects".into(),
                });
            }
            let lane = role_lane(&roles, &role);
            current.insert(role.clone(), clips.len());
            clips.push(Clip {
                fade_in: fade,
                tracks,
                ..Clip::new(
                    id(),
                    lane,
                    start,
                    end - start,
                    ClipContent::Preset {
                        kind: PresetKind::Set,
                        name: cue.name.trim_start_matches("· ").to_string(),
                        palettes: part.palettes,
                    },
                )
            });
        }
        out.counts.cues_carried += usize::from(carried);
    }
    out.faded = faded;
    out.counts.role_lanes = roles.len();
    let mut lanes = vec![Lane::new(LOOKS, "Looks")];
    for (i, role) in roles.iter().enumerate() {
        lanes.push(Lane {
            target: Some(Target::Role(role.clone())),
            ..Lane::new(LaneId(FIRST_ROLE + u32::try_from(i).unwrap_or(0)), role.clone())
        });
    }
    let hit_lanes = hits(song, &starts, end_beat, &mut clips, &mut id, &mut out);
    for n in 0..hit_lanes {
        lanes.push(Lane::new(LaneId(FIRST_HITS + n), format!("Hits {}", n + 1)));
    }
    out.counts.hit_lanes = usize::try_from(hit_lanes).unwrap_or(0);
    out.counts.clips = clips.len();
    let mut item = LightingItem { lanes, clips: BTreeMap::new() };
    for clip in clips {
        item.clips.insert(clip.id, clip);
    }
    if !song.markers.is_empty() {
        out.not_carried.push(NotCarried {
            what: format!("{} drum markers (kick, snare, crash, tom, stop)", song.markers.len()),
            why: "the authoring's input, not lighting: the hits made from them are carried".into(),
        });
    }
    out.item = item;
    out
}

fn sections(song: &OldSong, out: &mut Translation) {
    let mut beat = 0.0;
    for section in &song.sections {
        let end = section.bars.mul_add(4.0, beat);
        out.sections.push((beat, end, section.name.clone()));
        beat = end;
    }
    out.counts.sections = song.sections.len();
}

fn note_role(roles: &mut Vec<String>, role: &str) {
    if !roles.iter().any(|r| r == role) {
        roles.push(role.to_string());
    }
}

fn role_lane(roles: &[String], role: &str) -> LaneId {
    LaneId(FIRST_ROLE + u32::try_from(roles.iter().position(|r| r == role).unwrap_or(0)).unwrap_or(0))
}

/// One cue recipe, read.
enum Recipe {
    Look(String),
    Steps { role: String, apply: Vec<(String, Value)> },
    Effect { role: String, effect: EffectRef },
}

fn role_of(recipe: &Value) -> Result<String, String> {
    recipe
        .get("target")
        .and_then(|t| t.get("Role"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "its target is not one role".to_string())
}

fn read_recipe(recipe: &Value) -> Result<Recipe, String> {
    let keys: Vec<&str> = recipe.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
    if let Some(look) = recipe.get("look").and_then(Value::as_str) {
        return if keys.len() == 1 { Ok(Recipe::Look(look.to_string())) } else { Err("a look with more than its name".into()) };
    }
    if let Some(effect) = recipe.get("effect").and_then(Value::as_str) {
        if let Some(extra) = keys.iter().find(|k| !matches!(**k, "effect" | "target" | "bars")) {
            return Err(format!("an effect with {extra:?}, which a clip's effect doesn't carry"));
        }
        return Ok(Recipe::Effect {
            role: role_of(recipe)?,
            effect: EffectRef {
                effect: effect.to_string(),
                bars: recipe.get("bars").and_then(Value::as_f64),
                params: BTreeMap::new(),
            },
        });
    }
    let steps = recipe.get("steps").and_then(Value::as_array).ok_or("neither a look, an effect nor steps")?;
    if keys.iter().any(|k| !matches!(*k, "steps" | "target")) {
        return Err("steps with timing or a name of their own".into());
    }
    let [step] = steps.as_slice() else {
        return Err(format!("{} steps: a palettes clip holds one look, not a sequence", steps.len()));
    };
    let plain = step.get("transition").and_then(Value::as_f64).unwrap_or(0.0) == 0.0
        && step.get("width").and_then(Value::as_f64).unwrap_or(1.0) == 1.0
        && step.get("ease").and_then(Value::as_str).is_none_or(|e| e == "Linear");
    if !plain {
        return Err("a step with a transition, width or ease of its own".into());
    }
    let mut apply = Vec::new();
    for entry in step.get("apply").and_then(Value::as_array).into_iter().flatten() {
        let Some((key, value)) = entry.as_object().and_then(|o| o.iter().next()) else {
            return Err(format!("an apply that isn't one attribute: {entry}"));
        };
        if !matches!(key.as_str(), "Dimmer" | "Color" | "Split" | "FocusPoint" | "Beam") {
            return Err(format!("{key}, which a palettes clip doesn't carry"));
        }
        apply.push((key.clone(), value.clone()));
    }
    Ok(Recipe::Steps { role: role_of(recipe)?, apply })
}

/// A step's attributes onto a role's palettes (a later one wins).
fn merge(palettes: &mut Palettes, apply: Vec<(String, Value)>) {
    for (key, value) in apply {
        let name = value.as_str().map(str::to_string);
        match key.as_str() {
            "Dimmer" => palettes.level = value.as_f64(),
            "Color" | "Split" => palettes.colour = name,
            "FocusPoint" => palettes.position = name,
            "Beam" => palettes.beam = name,
            _ => {}
        }
    }
}

/// The old trigger's target as an item target.
fn target_of(value: &Value) -> Option<Target> {
    if let Some(role) = value.get("Role").and_then(Value::as_str) {
        return Some(Target::Role(role.to_string()));
    }
    if let Some(group) = value.get("Group").and_then(Value::as_str) {
        return Some(Target::Group(group.to_string()));
    }
    if let Some(tag) = value.get("Tag").and_then(Value::as_str) {
        return Some(Target::Tag(tag.to_string()));
    }
    if let Some(all) = value.get("Union").and_then(Value::as_array) {
        return all.iter().map(target_of).collect::<Option<Vec<_>>>().map(Target::Union);
    }
    let w = value.get("Where")?;
    let half = w.get("filter")?.get("Half")?;
    let axis = match half.get("axis")?.as_str()? {
        "X" => patch::Axis::X,
        "Y" => patch::Axis::Y,
        "Z" => patch::Axis::Z,
        _ => return None,
    };
    let cmp = match half.get("cmp")?.as_str()? {
        "Lt" => patch::Cmp::Lt,
        "Le" => patch::Cmp::Le,
        "Gt" => patch::Cmp::Gt,
        "Ge" => patch::Cmp::Ge,
        _ => return None,
    };
    Some(Target::Half {
        of: Box::new(target_of(w.get("of")?)?),
        axis,
        cmp,
        at: half.get("at")?.as_f64()?,
    })
}

/// A hit's shape named by what it does: `bump 95%` (up, then a fall), or
/// `pulse 7: 95% 0% …` for a longer one.
fn shape_name(recipe: &Value) -> String {
    let levels: Vec<String> = recipe
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|step| {
            let level = step
                .pointer("/apply/0/Delta/0/1")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            format!("{:.0}%", level * 100.0)
        })
        .collect();
    match levels.as_slice() {
        [up, _] => format!("bump {up}"),
        _ => format!("pulse {}: {}", levels.len(), levels.join(" ")),
    }
}

/// How long a hit rings, in beats, for drawing: its steps' widths over
/// its measure.
fn ring_beats(recipe: &Value) -> f64 {
    let width: f64 = recipe
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|s| s.get("width").and_then(Value::as_f64).unwrap_or(1.0))
        .sum();
    let measure = recipe.pointer("/timing/measure").and_then(Value::as_f64).unwrap_or(1.0);
    (width * measure).max(SHORTEST_HIT)
}

/// Every hit as a clip on the first hits lane it fits on; returns how many
/// lanes that took.
fn hits(song: &OldSong, starts: &[f64], end_beat: f64, clips: &mut Vec<Clip>, id: &mut dyn FnMut() -> ClipId, out: &mut Translation) -> u32 {
    out.counts.hits = song.triggers.len();
    let mut lane_ends: Vec<f64> = Vec::new();
    let mut shapes: BTreeMap<String, Value> = BTreeMap::new();
    let mut placed: Vec<(f64, &OldTrigger)> = song.triggers.iter().map(|t| (beat_of(starts, t.resolved.bar, t.resolved.beat), t)).collect();
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (start, trigger) in placed {
        let Some(target) = trigger.recipe.get("target").and_then(target_of) else {
            out.not_carried.push(NotCarried {
                what: format!("hit {:?}", trigger.name),
                why: "its target has a form an item can't name".into(),
            });
            continue;
        };
        if trigger.hold {
            out.not_carried.push(NotCarried {
                what: format!("hit {:?}", trigger.name),
                why: "a held hit (released by the next cue) has no clip form".into(),
            });
            continue;
        }
        if start >= end_beat {
            out.not_carried.push(NotCarried {
                what: format!("hit {:?}", trigger.name),
                why: "it fires after the song's audio ends".into(),
            });
            continue;
        }
        // The shape without its target: the clip says who.
        let mut shape = trigger.recipe.clone();
        if let Some(o) = shape.as_object_mut() {
            o.remove("target");
        }
        let mut name = shape_name(&shape);
        let mut n = 2;
        while shapes.get(&name).is_some_and(|known| *known != shape) {
            name = format!("{} ({n})", shape_name(&shape));
            n += 1;
        }
        shapes.entry(name.clone()).or_insert_with(|| shape.clone());
        let length = ring_beats(&shape).min(end_beat - start);
        let lane = match lane_ends.iter().position(|end| *end <= start + 1e-9) {
            Some(free) => free,
            None => {
                lane_ends.push(0.0);
                lane_ends.len() - 1
            }
        };
        lane_ends[lane] = start + length;
        clips.push(Clip {
            target: Some(target),
            ..Clip::new(
                id(),
                LaneId(FIRST_HITS + u32::try_from(lane).unwrap_or(0)),
                start,
                length,
                ClipContent::Effect {
                    effect: name,
                    bars: None,
                    params: BTreeMap::new(),
                },
            )
        });
        out.counts.hits_carried += 1;
    }
    // The library keeps each shape with a target, as a recipe has; the
    // clip's own target is what plays.
    for (name, mut shape) in shapes {
        if let Some(o) = shape.as_object_mut() {
            o.insert("target".into(), serde_json::json!({"Role": "Wash"}));
        }
        out.hit_shapes.insert(name, shape);
    }
    u32::try_from(lane_ends.len()).unwrap_or(0)
}
