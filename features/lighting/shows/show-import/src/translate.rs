//! An old song's lighting (its cue list and its hits) as one lighting item
//! (which [`crate::scenes`] then cuts into scenes on tracks): lanes by role, a set of palettes per cue on each role the cue lights, a
//! looks lane, and lanes of hits (effect clips whose effect fires once).

use std::collections::BTreeMap;

use lighting_item::{Clip, ClipContent, ClipId, EffectRef, Lane, LaneId, LightingItem, Palettes, PresetKind};
use palette::Target;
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
    /// Each cue's name at its beat (the scenes carry them as their clips' names).
    pub cue_marks: Vec<(f64, String)>,
    /// Each section: start and end beat, name (the project's regions).
    pub sections: Vec<(f64, f64, String)>,
    /// The song's markers (the drums' onsets and the band's notes), each at
    /// its song beat, named as a session's marker is: the kind, its
    /// strength after it as a percentage when under full (`snare 53%`).
    pub markers: Vec<(f64, String)>,
    /// Where the song's last bar ends, in beats.
    pub end_beat: f64,
    pub counts: Counts,
    pub not_carried: Vec<NotCarried>,
    /// The cues whose fade the clips carry (each `"name" (seconds)`).
    pub faded: Vec<String>,
    /// Raw values a cue's step set (a gobo slot, a lamp's warm white), each
    /// set as a beam preset for the show's library (`{"values": [...]}`):
    /// a palettes clip names it as its beam.
    pub raw_beams: BTreeMap<String, Value>,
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
    /// The target's lane name (a role's name, or the roles of a union).
    role: String,
    #[expect(dead_code, reason = "read with the cue's raw values, which the import will want")]
    target: Option<Target>,
    /// Raw values, as the old recipe wrote them: `[attribute, value]`.
    raw: Vec<Value>,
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
    // Cues at the same place are one take, their recipes in order: two
    // cues on one beat (a look and its beams) both land there.
    let mut cues: Vec<OldCue> = Vec::new();
    let mut beats: Vec<f64> = Vec::new();
    // How many of the song's cues each take is.
    let mut sizes: Vec<usize> = Vec::new();
    for cue in &song.cues {
        let beat = beat_of(&starts, cue.resolved.bar, cue.resolved.beat);
        match (cues.last_mut(), beats.last()) {
            (Some(last), Some(at)) if (beat - at).abs() < 1e-9 => {
                last.name = format!("{} + {}", last.name, cue.name.trim_start_matches("· "));
                last.fade_secs = last.fade_secs.max(cue.fade_secs);
                last.recipes.extend(cue.recipes.iter().cloned());
                last.values.extend(cue.values.iter().cloned());
                if last.timing.as_ref().is_none_or(Value::is_null) {
                    last.timing.clone_from(&cue.timing);
                }
                if let Some(n) = sizes.last_mut() {
                    *n += 1;
                }
            }
            _ => {
                cues.push(cue.clone());
                beats.push(beat);
                sizes.push(1);
            }
        }
    }
    let mut roles: Vec<String> = Vec::new();
    // Each lane's target, by its name.
    let mut targets: BTreeMap<String, Target> = BTreeMap::new();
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
    for (i, cue) in cues.iter().enumerate() {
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
                what: format!(
                    "cue {:?}: per-class timing {}",
                    cue.name,
                    cue.timing.as_ref().map(Value::to_string).unwrap_or_default()
                ),
                why: "a clip crossfades every attribute over one time".into(),
            });
        }
        out.cue_marks.push((start, cue.name.clone()));
        // Each role's part, in the order the cue first names the role.
        let mut parts: Vec<Part> = Vec::new();
        let part_of = |parts: &mut Vec<Part>, role: &str, target: &Target| -> usize {
            parts.iter().position(|p| p.role == role).unwrap_or_else(|| {
                parts.push(Part {
                    role: role.to_string(),
                    target: Some(target.clone()),
                    ..Part::default()
                });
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
                Ok(Recipe::Steps { role, target, apply }) => {
                    let at = part_of(&mut parts, &role, &target);
                    let part = &mut parts[at];
                    part.reordered |= !part.palettes.effects.is_empty();
                    merge(&mut part.palettes, &mut part.raw, apply);
                    out.counts.recipes_carried += 1;
                    note_role(&mut roles, &mut targets, &role, &target);
                }
                Ok(Recipe::Effect { role, target, effect }) => {
                    out.counts.effects += 1;
                    out.counts.effects_carried += 1;
                    out.counts.recipes_carried += 1;
                    let at = part_of(&mut parts, &role, &target);
                    parts[at].first_effect.get_or_insert(out.counts.effects);
                    parts[at].palettes.effects.push(effect);
                    note_role(&mut roles, &mut targets, &role, &target);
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
        // One looks lane: a look named twice in a take is that look once,
        // and of two different looks the later is the one that shows.
        looks.dedup();
        if looks.len() > 1 {
            for look in &looks[..looks.len() - 1] {
                out.not_carried.push(NotCarried {
                    what: format!("cue {:?}: look {look:?}", cue.name),
                    why: "a later look in the same take is over it on the one looks lane".into(),
                });
            }
            looks.drain(..looks.len() - 1);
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
            let mut palettes = part.palettes;
            if !part.raw.is_empty() {
                if palettes.beam.is_some() {
                    out.not_carried.push(NotCarried {
                        what: format!("cue {:?}: raw values on {role} beside a beam preset", cue.name),
                        why: "a palettes clip names one beam preset".into(),
                    });
                } else {
                    palettes.beam = Some(raw_beam(&part.raw, &mut out.raw_beams));
                }
            }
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
                        palettes,
                    },
                )
            });
        }
        if carried {
            out.counts.cues_carried += sizes[i];
        }
    }
    out.faded = faded;
    out.counts.role_lanes = roles.len();
    let mut lanes = vec![Lane::new(LOOKS, "Looks")];
    for (i, role) in roles.iter().enumerate() {
        lanes.push(Lane {
            target: targets.get(role).cloned(),
            ..Lane::new(LaneId(FIRST_ROLE + u32::try_from(i).unwrap_or(0)), role.clone())
        });
    }
    let hit_lanes = hits(song, &starts, end_beat, &mut clips, &mut id, &mut out);
    for n in 0..hit_lanes {
        lanes.push(Lane::new(LaneId(FIRST_HITS + n), format!("Hits {}", n + 1)));
    }
    out.counts.hit_lanes = usize::try_from(hit_lanes).unwrap_or(0);
    out.counts.clips = clips.len();
    let mut item = LightingItem {
        lanes,
        clips: BTreeMap::new(),
    };
    for clip in clips {
        item.clips.insert(clip.id, clip);
    }
    markers(song, &starts, &mut out);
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

/// The song's markers at their song beats (`{bar, beat, kind, strength}`),
/// named for the session: a marker that doesn't read is listed as not
/// carried.
fn markers(song: &OldSong, starts: &[f64], out: &mut Translation) {
    let mut unread = 0;
    for marker in &song.markers {
        let (Some(bar), Some(beat), Some(kind)) = (
            marker["bar"].as_u64().and_then(|b| u32::try_from(b).ok()),
            marker["beat"].as_f64(),
            marker["kind"].as_str(),
        ) else {
            unread += 1;
            continue;
        };
        let strength = marker["strength"].as_f64().unwrap_or(1.0);
        #[expect(clippy::cast_possible_truncation, clippy::as_conversions, reason = "a percentage")]
        let name = if strength < 0.995 {
            format!("{kind} {}%", (strength * 100.0).round() as i64)
        } else {
            kind.to_string()
        };
        out.markers.push((crate::clock::beat_of(starts, bar, beat), name));
    }
    if unread > 0 {
        out.not_carried.push(NotCarried {
            what: format!("{unread} markers"),
            why: "no bar, beat or kind".into(),
        });
    }
}

fn note_role(roles: &mut Vec<String>, targets: &mut BTreeMap<String, Target>, role: &str, target: &Target) {
    if !roles.iter().any(|r| r == role) {
        roles.push(role.to_string());
        targets.insert(role.to_string(), target.clone());
    }
}

/// What a lane aimed at `target` is called: a role's name, the roles of a
/// union (`Key + Fill`), the side of a half (`Audience, front`).
fn target_name(target: &Target) -> String {
    match target {
        Target::Role(name) | Target::Group(name) | Target::Tag(name) => name.clone(),
        Target::Fixtures(chans) => format!("Fixtures {chans:?}"),
        Target::Union(all) => all.iter().map(target_name).collect::<Vec<_>>().join(" + "),
        Target::Half { .. } => {
            // A half of a half on one axis is a range: `Movers (x -2.8 to -0.65)`.
            let (base, axis, lo, hi) = half_range(target);
            let axis = match axis {
                patch::Axis::X => "x",
                patch::Axis::Y => "y",
                patch::Axis::Z => "z",
            };
            let base = target_name(base);
            match (lo, hi) {
                (Some(lo), Some(hi)) => format!("{base} ({axis} {lo} to {hi})"),
                (Some(lo), None) => format!("{base} ({axis} > {lo})"),
                (None, Some(hi)) => format!("{base} ({axis} < {hi})"),
                (None, None) => base,
            }
        }
    }
}

/// A run of halves on one axis as the target under them and the range
/// they leave: the low end (`>`), the high end (`<`).
fn half_range(target: &Target) -> (&Target, patch::Axis, Option<f64>, Option<f64>) {
    let Target::Half { of, axis, cmp, at } = target else {
        return (target, patch::Axis::X, None, None);
    };
    let (base, inner_axis, mut lo, mut hi) = match of.as_ref() {
        Target::Half { axis: inner, .. } if inner == axis => half_range(of),
        _ => (of.as_ref(), *axis, None, None),
    };
    if inner_axis != *axis {
        return (of.as_ref(), *axis, None, None);
    }
    match cmp {
        patch::Cmp::Lt | patch::Cmp::Le => hi = Some(hi.map_or(*at, |h: f64| h.min(*at))),
        patch::Cmp::Gt | patch::Cmp::Ge => lo = Some(lo.map_or(*at, |l: f64| l.max(*at))),
    }
    (base, *axis, lo, hi)
}

/// The library beam preset holding `raw` (named for what it sets, the
/// same set always the same name).
fn raw_beam(raw: &[Value], beams: &mut BTreeMap<String, Value>) -> String {
    let values = Value::Array(raw.to_vec());
    if let Some((name, _)) = beams.iter().find(|(_, b)| b.get("values") == Some(&values)) {
        return name.clone();
    }
    let parts: Vec<String> = raw
        .iter()
        .map(|pair| {
            let attr = pair.get(0).map(|a| match a {
                Value::String(s) => s.clone(),
                Value::Object(o) => o
                    .iter()
                    .next()
                    .map(|(k, v)| match v.as_object().and_then(|v| v.values().next()) {
                        Some(inner) => format!("{k} {}", inner.as_str().map_or_else(|| inner.to_string(), str::to_string)),
                        None => k.clone(),
                    })
                    .unwrap_or_default(),
                other => other.to_string(),
            });
            let level = pair.get(1).and_then(Value::as_f64).unwrap_or(0.0);
            format!("{} {:.0}%", attr.unwrap_or_default(), level * 100.0)
        })
        .collect();
    let mut name = format!("raw: {}", parts.join(", "));
    let mut n = 2;
    while beams.contains_key(&name) {
        name = format!("raw: {} ({n})", parts.join(", "));
        n += 1;
    }
    beams.insert(name.clone(), serde_json::json!({ "values": values }));
    name
}

fn role_lane(roles: &[String], role: &str) -> LaneId {
    LaneId(FIRST_ROLE + u32::try_from(roles.iter().position(|r| r == role).unwrap_or(0)).unwrap_or(0))
}

/// One cue recipe, read.
enum Recipe {
    Look(String),
    Steps {
        role: String,
        target: Target,
        apply: Vec<(String, Value)>,
    },
    Effect {
        role: String,
        target: Target,
        effect: EffectRef,
    },
}

/// A recipe's target, and the name of the lane it plays on.
fn role_of(recipe: &Value) -> Result<(String, Target), String> {
    let target = recipe
        .get("target")
        .and_then(target_of)
        .ok_or_else(|| "its target has a form an item can't name".to_string())?;
    Ok((target_name(&target), target))
}

fn read_recipe(recipe: &Value) -> Result<Recipe, String> {
    let keys: Vec<&str> = recipe
        .as_object()
        .map(|o| o.keys().map(String::as_str).collect())
        .unwrap_or_default();
    if let Some(look) = recipe.get("look").and_then(Value::as_str) {
        return if keys.len() == 1 {
            Ok(Recipe::Look(look.to_string()))
        } else {
            Err("a look with more than its name".into())
        };
    }
    if let Some(effect) = recipe.get("effect").and_then(Value::as_str) {
        if let Some(extra) = keys.iter().find(|k| !matches!(**k, "effect" | "target" | "bars" | "tricks")) {
            return Err(format!("an effect with {extra:?}, which a clip's effect doesn't carry"));
        }
        let tricks = match recipe.get("tricks") {
            None => None,
            Some(t) => Some(serde_json::from_value::<Vec<lighting_item::Trick>>(t.clone()).map_err(|e| format!("tricks {t}: {e}"))?),
        };
        let (role, target) = role_of(recipe)?;
        return Ok(Recipe::Effect {
            role,
            target,
            effect: EffectRef {
                bars: recipe.get("bars").and_then(Value::as_f64),
                tricks,
                ..EffectRef::named(effect)
            },
        });
    }
    let steps = recipe
        .get("steps")
        .and_then(Value::as_array)
        .ok_or("neither a look, an effect nor steps")?;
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
        if !matches!(
            key.as_str(),
            "Dimmer" | "Color" | "Split" | "FocusPoint" | "Beam" | "FocusDirection" | "FocusDelta" | "Raw"
        ) {
            return Err(format!("{key}, which a palettes clip doesn't carry"));
        }
        apply.push((key.clone(), value.clone()));
    }
    let (role, target) = role_of(recipe)?;
    Ok(Recipe::Steps { role, target, apply })
}

/// A step's attributes onto a role's palettes (a later one wins), its raw
/// values kept apart (`[attribute, value]` each).
fn merge(palettes: &mut Palettes, raw: &mut Vec<Value>, apply: Vec<(String, Value)>) {
    let vec3 = |v: &Value| serde_json::from_value::<patch::Vec3>(v.clone()).ok();
    for (key, value) in apply {
        let name = value.as_str().map(str::to_string);
        match key.as_str() {
            "Dimmer" => palettes.level = value.as_f64(),
            "Color" | "Split" => palettes.colour = name,
            // A point and a direction are two ways to aim: the later wins.
            "FocusPoint" => {
                palettes.position = name;
                palettes.direction = None;
            }
            "FocusDirection" => {
                palettes.direction = vec3(&value);
                palettes.position = None;
            }
            "FocusDelta" => palettes.nudge = vec3(&value),
            "Beam" => palettes.beam = name,
            "Raw" => raw.extend(value.as_array().into_iter().flatten().cloned()),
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
            let level = step.pointer("/apply/0/Delta/0/1").and_then(Value::as_f64).unwrap_or(0.0);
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
fn hits(
    song: &OldSong,
    starts: &[f64],
    end_beat: f64,
    clips: &mut Vec<Clip>,
    id: &mut dyn FnMut() -> ClipId,
    out: &mut Translation,
) -> u32 {
    out.counts.hits = song.triggers.len();
    let mut lane_ends: Vec<f64> = Vec::new();
    let mut shapes: BTreeMap<String, Value> = BTreeMap::new();
    let mut placed: Vec<(f64, &OldTrigger)> = song
        .triggers
        .iter()
        .map(|t| (beat_of(starts, t.resolved.bar, t.resolved.beat), t))
        .collect();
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
                ClipContent::effect(name, None),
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
