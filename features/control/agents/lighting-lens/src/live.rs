//! Reading and changing a song's light show as people talk about it, while
//! it plays: `lighting.show_of_song` (one compact read: per section, what
//! each track's lighting items play) and `lighting.change` (change what
//! plays over a span: its colour, level, position, beam, effects and their
//! parameters, mute a clip or a lane; one undo step).
//!
//! A recital show is many lighting items, one per section per group track
//! (`Movers`, `Wash`, `Hits 1`…), their clips mostly scenes of the show's
//! library by name (a set clip with no palettes of its own). The read
//! resolves each scene to what it plays. The change never edits the
//! library scene (it plays in every section that names it): a clip changed
//! gets palettes of its own, the scene's with the change laid over, so the
//! change holds over the span asked for and nowhere else, and undo takes it
//! back whole.

use std::collections::BTreeMap;

use architect_surface::{Class, Fault, Retry, Value};
use lighting_item::{ClipContent, EffectRef, LightingItem, Palettes, PresetKind};
use project::ProjectState;
use serde_json::json;
use time::{Beats, Seconds};

use super::{Lens, round, span};

/// A section's or clip's span, in seconds and bars (first and last bar).
fn when(project: &ProjectState, from: f64, to: f64) -> Value {
    let tempo = &project.tempo;
    let first = tempo.bar_at(Seconds(from + 1e-3)).bar;
    let last = tempo.bar_at(Seconds((to - 1e-3).max(from))).bar;
    json!({ "s": [round(from), round(to)], "bars": [first, last] })
}

/// A target as one word: `group:Pars`, `role:Movers`, `fixtures:1,2`.
fn target_text(target: &palette::Target) -> String {
    match serde_json::to_value(target).unwrap_or(Value::Null) {
        Value::String(text) => text,
        Value::Object(fields) => fields
            .iter()
            .map(|(kind, what)| match what {
                Value::String(name) => format!("{kind}:{name}"),
                Value::Array(list) => format!(
                    "{kind}:{}",
                    list.iter()
                        .map(|v| v.to_string().trim_matches('"').to_owned())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                other => format!("{kind}:{other}"),
            })
            .collect::<Vec<_>>()
            .join(" "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The library scene `name`'s palettes, if the library has it.
fn scene(project: &ProjectState, name: &str) -> Option<Palettes> {
    project
        .show
        .library
        .scenes
        .get(name)
        .and_then(|json| serde_json::from_str(&json.0).ok())
}

/// What a clip's content plays, resolved: palettes (its own or its
/// scene's), and where they came from.
fn resolved(project: &ProjectState, content: &ClipContent) -> Option<(Palettes, &'static str)> {
    match content {
        ClipContent::Preset {
            kind: PresetKind::Set,
            name,
            palettes,
        } if palettes.is_empty() => scene(project, name).map(|p| (p, "scene")),
        ClipContent::Preset {
            kind: PresetKind::Set,
            palettes,
            ..
        } => Some((palettes.clone(), "own")),
        _ => None,
    }
}

fn effects_text(effects: &[EffectRef]) -> Vec<Value> {
    effects
        .iter()
        .map(|effect| {
            let mut one = json!({ "effect": effect.effect });
            if !effect.params.is_empty() {
                one["params"] = json!(effect.params);
            }
            if let Some(bars) = effect.bars {
                one["bars"] = json!(bars);
            }
            one
        })
        .collect()
}

/// What a clip plays, compactly: its kind, name and the look it comes to.
fn plays(project: &ProjectState, content: &ClipContent) -> Value {
    let mut out = match content {
        ClipContent::Preset {
            kind: PresetKind::Set,
            name,
            ..
        } => json!({ "kind": "scene", "name": name }),
        ClipContent::Preset { kind, name, .. } => json!({ "kind": format!("{kind:?}").to_lowercase(), "name": name }),
        ClipContent::Look { look } => json!({ "kind": "look", "name": look }),
        ClipContent::Effect { effect, params, bars, .. } => {
            let mut one = json!({ "kind": "effect", "name": effect });
            if !params.is_empty() {
                one["params"] = json!(params);
            }
            if let Some(bars) = bars {
                one["bars"] = json!(bars);
            }
            one
        }
        ClipContent::Press { entry } => json!({ "kind": "press", "name": entry }),
        ClipContent::Item { item } => json!({ "kind": "item", "item": item.0 }),
        ClipContent::Cue { list, cue } => json!({ "kind": "cue", "list": list.0, "cue": cue.0 }),
        ClipContent::Step { list, step } => json!({ "kind": "step", "list": list.0, "step": step }),
    };
    if let Some((palettes, from)) = resolved(project, content) {
        if from == "own" {
            out["own"] = json!(true);
        }
        for (key, value) in [
            ("colour", &palettes.colour),
            ("position", &palettes.position),
            ("beam", &palettes.beam),
        ] {
            if let Some(value) = value {
                out[key] = json!(value);
            }
        }
        if let Some(level) = palettes.level {
            out["level"] = json!(round(level));
        }
        if palettes.direction.is_some() {
            out["direction"] = json!(palettes.direction);
        }
        if !palettes.effects.is_empty() {
            out["effects"] = json!(effects_text(&palettes.effects));
        }
    } else if matches!(content, ClipContent::Preset { kind: PresetKind::Set, .. }) {
        out["missing"] = json!("the library has no scene of this name: it plays nothing");
    }
    out
}

/// One clip as it sits on the timeline.
struct Placed<'p> {
    item: &'p item::Item,
    lighting: LightingItem,
    clip: lighting_item::ClipId,
    from: f64,
    to: f64,
}

/// Every clip of every lighting item, in seconds.
fn placed(project: &ProjectState) -> Vec<Placed<'_>> {
    let tempo = &project.tempo;
    let mut out = Vec::new();
    for item in project.items.all().iter().filter(|item| item.kind == lighting_item::KIND) {
        let Some(lighting) = LightingItem::from_data(&item.data) else {
            continue;
        };
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
        let seconds = |beats: f64| tempo.seconds_at(Beats(origin + beats / rate)).0;
        let item_end = item.position + item.length;
        for clip in lighting.clips.values() {
            // What sounds: the clip inside its item.
            let (from, to) = (
                seconds(clip.start).max(item.position),
                seconds(clip.start + clip.length).min(item_end),
            );
            if to > from {
                out.push(Placed {
                    item,
                    lighting: lighting.clone(),
                    clip: clip.id,
                    from,
                    to,
                });
            }
        }
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from).then(a.item.track.0.cmp(&b.item.track.0)));
    out
}

fn track_name(project: &ProjectState, track: track::TrackId) -> String {
    project.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default()
}

/// Whether `asked` (a track, lane or target name, any case) names this
/// clip's place: its track's name, its lane's name, or its lane's or its
/// own target.
fn names(project: &ProjectState, placed: &Placed<'_>, asked: &str) -> bool {
    let asked = asked.trim().to_lowercase();
    let clip = &placed.lighting.clips[&placed.clip];
    let lane = placed.lighting.lane(clip.lane);
    let mut said = vec![track_name(project, placed.item.track)];
    if let Some(lane) = lane {
        said.push(lane.name.clone());
        if let Some(target) = &lane.target {
            said.push(target_text(target));
        }
    }
    if let Some(target) = &clip.target {
        said.push(target_text(target));
    }
    said.iter().any(|name| {
        let name = name.to_lowercase();
        name == asked || name.split_once(':').is_some_and(|(_, bare)| bare == asked)
    })
}

/// Each section with its number among the sections of its name.
fn sections(project: &ProjectState) -> Vec<(String, usize, f64, f64)> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    project
        .marks
        .regions()
        .iter()
        .map(|region| {
            let nth = seen.entry(region.name.trim().to_lowercase()).or_default();
            *nth += 1;
            (region.name.clone(), *nth, region.start, region.end)
        })
        .collect()
}

const OVERLAP: f64 = 0.01;

/// `lighting.show_of_song`.
pub(super) fn show_of_song(project: &ProjectState, args: &Value) -> Result<Value, Fault> {
    let only_section = args["section"].as_str();
    let only_nth = args["nth"].as_u64().map(|n| n as usize);
    let only_track = args["track"].as_str();
    let hits = args["hits"].as_bool().unwrap_or(false);
    let clips = placed(project);
    let tempo = &project.tempo;
    let mut out = Vec::new();
    let mut spans = sections(project);
    if spans.is_empty() {
        spans.push(("(the whole song)".into(), 1, 0.0, clips.iter().map(|c| c.to).fold(0.0, f64::max)));
    }
    for (name, nth, from, to) in &spans {
        if only_section.is_some_and(|s| s.trim().to_lowercase() != name.trim().to_lowercase()) || only_nth.is_some_and(|n| n != *nth) {
            continue;
        }
        // Per track, the runs of the same thing on the same lane.
        let mut rows: Vec<Value> = Vec::new();
        let mut hit_count: BTreeMap<String, usize> = BTreeMap::new();
        for placed in clips.iter().filter(|c| c.from < to - OVERLAP && c.to > from + OVERLAP) {
            if only_track.is_some_and(|asked| !names(project, placed, asked)) {
                continue;
            }
            let clip = &placed.lighting.clips[&placed.clip];
            let track = track_name(project, placed.item.track);
            let lane = placed.lighting.lane(clip.lane);
            let what = plays(project, &clip.content);
            if !hits && track.to_lowercase().starts_with("hits") {
                *hit_count.entry(track).or_default() += 1;
                continue;
            }
            let lane_muted = lane.is_some_and(|l| l.muted);
            let target = clip.target.as_ref().or(lane.and_then(|l| l.target.as_ref())).map(target_text);
            let key = json!([
                track,
                placed.item.id.0,
                clip.lane.0,
                what,
                clip.intensity,
                clip.muted,
                lane_muted,
                target
            ]);
            if let Some(last) = rows
                .last_mut()
                .filter(|row| row["_key"] == key && (row["_to"].as_f64().unwrap_or(0.0) - placed.from).abs() < 0.05)
            {
                last["_to"] = json!(placed.to);
                if let Some(c) = last["clips"].as_array_mut() {
                    c.push(json!(placed.clip.0))
                }
                continue;
            }
            let mut row = json!({
                "track": track, "item": placed.item.id.0, "lane": clip.lane.0,
                "clips": [placed.clip.0],
                "plays": what, "_from": placed.from, "_to": placed.to, "_key": key,
            });
            if let Some(target) = target {
                row["target"] = json!(target);
            }
            if (clip.intensity - 1.0).abs() > 1e-6 {
                row["intensity"] = json!(round(clip.intensity));
            }
            if clip.priority != lighting_item::NORMAL_PRIORITY {
                row["priority"] = json!(clip.priority);
            }
            if clip.muted {
                row["muted"] = json!(true);
            }
            if lane_muted {
                row["lane_muted"] = json!(true);
            }
            rows.push(row);
        }
        for row in &mut rows {
            let (a, b) = (row["_from"].as_f64().unwrap_or(0.0), row["_to"].as_f64().unwrap_or(0.0));
            // A row covering the section whole needs no times of its own.
            if (a - from).abs() > 0.05 || (b - to).abs() > 0.05 {
                row["at"] = when(project, a, b);
            }
            if let Some(fields) = row.as_object_mut() {
                fields.remove("_from");
                fields.remove("_to");
                fields.remove("_key");
            }
        }
        let mut section = json!({ "section": name, "nth": nth, "at": when(project, *from, *to), "plays": rows });
        if !hit_count.is_empty() {
            section["hits"] = json!(hit_count);
        }
        out.push(section);
    }
    Ok(json!({
        "length_s": round(clips.iter().map(|c| c.to).fold(0.0, f64::max)),
        "bpm": tempo.bpm, "signature": tempo.signature,
        "sections": out,
        "note": "Each row: what one track's lighting item plays over the section (a scene of the library, resolved to its colour, level, position, beam and effects; `own`: palettes of its own, changed from its scene). `at` only where a row covers part of the section. Hits tracks are counted, `hits: true` lists them. Change with lighting.change {at, track, colour…}.",
    }))
}

/// What `lighting.change` lays over a clip's palettes.
#[derive(Default)]
struct Change {
    colour: Option<String>,
    position: Option<String>,
    beam: Option<String>,
    level: Option<f64>,
    effects: Option<Vec<EffectRef>>,
    remove_effects: Vec<String>,
    add_effects: Vec<EffectRef>,
    params: BTreeMap<String, f64>,
    params_of: Option<String>,
    intensity: Option<f64>,
    muted: Option<bool>,
    lane_muted: Option<bool>,
}

impl Change {
    fn of(args: &Value) -> Result<Change, Fault> {
        let bad = |what: &str, why: String| Fault::bad_arguments("lighting.change", format!("{what}: {why}"));
        let text = |key: &str| args[key].as_str().map(str::to_owned);
        let effects_from = |value: &Value, key: &str| -> Result<Vec<EffectRef>, Fault> {
            value
                .as_array()
                .ok_or_else(|| bad(key, "a list".into()))?
                .iter()
                .map(|one| match one {
                    Value::String(name) => Ok(EffectRef::named(name.clone())),
                    other => serde_json::from_value(other.clone()).map_err(|why| bad(key, why.to_string())),
                })
                .collect()
        };
        let remove = match &args["remove_effects"] {
            Value::Null => Vec::new(),
            Value::String(one) => vec![one.to_lowercase()],
            Value::Array(list) => list.iter().filter_map(Value::as_str).map(str::to_lowercase).collect(),
            _ => return Err(bad("remove_effects", "a name, a list of names, or \"all\"".into())),
        };
        let change = Change {
            colour: text("colour").or_else(|| text("color")),
            position: text("position"),
            beam: text("beam"),
            level: args["level"].as_f64(),
            effects: if args["effects"].is_null() {
                None
            } else {
                Some(effects_from(&args["effects"], "effects")?)
            },
            remove_effects: remove,
            add_effects: if args["add_effects"].is_null() {
                Vec::new()
            } else {
                effects_from(&args["add_effects"], "add_effects")?
            },
            params: if args["params"].is_null() {
                BTreeMap::new()
            } else {
                serde_json::from_value(args["params"].clone()).map_err(|why| bad("params", why.to_string()))?
            },
            params_of: text("effect"),
            intensity: args["intensity"].as_f64(),
            muted: args["muted"].as_bool(),
            lane_muted: args["lane_muted"].as_bool(),
        };
        for (key, value) in [("level", change.level), ("intensity", change.intensity)] {
            if value.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                return Err(bad(key, "from 0 to 1".into()));
            }
        }
        Ok(change)
    }

    fn touches_palettes(&self) -> bool {
        self.colour.is_some()
            || self.position.is_some()
            || self.beam.is_some()
            || self.level.is_some()
            || self.effects.is_some()
            || !self.remove_effects.is_empty()
            || !self.add_effects.is_empty()
            || !self.params.is_empty()
    }

    fn removes(&self, effect: &str) -> bool {
        let effect = effect.to_lowercase();
        self.remove_effects
            .iter()
            .any(|gone| gone == "all" || *gone == effect || effect.contains(gone.as_str()))
    }

    fn params_apply(&self, effect: &str) -> bool {
        self.params_of
            .as_ref()
            .is_none_or(|of| effect.to_lowercase().contains(&of.to_lowercase()))
    }

    fn lay(&self, mut palettes: Palettes) -> Palettes {
        if let Some(colour) = &self.colour {
            palettes.colour = Some(colour.clone());
        }
        if let Some(position) = &self.position {
            palettes.position = Some(position.clone());
            palettes.direction = None;
        }
        if let Some(beam) = &self.beam {
            palettes.beam = Some(beam.clone());
        }
        if let Some(level) = self.level {
            palettes.level = Some(level);
        }
        if let Some(effects) = &self.effects {
            palettes.effects.clone_from(effects);
        }
        palettes.effects.retain(|effect| !self.removes(&effect.effect));
        palettes.effects.extend(self.add_effects.iter().cloned());
        for effect in &mut palettes.effects {
            if self.params_apply(&effect.effect) {
                effect.params.extend(self.params.iter().map(|(k, v)| (k.clone(), *v)));
            }
        }
        palettes
    }
}

impl Lens {
    /// `lighting.change`: what plays over a span, changed, one undo step.
    pub(super) fn change(&self, args: &Value) -> Result<Value, Fault> {
        let project = self.project()?;
        let change = Change::of(args)?;
        if change.effects.is_some() || !change.add_effects.is_empty() {
            let known = self.known(&project);
            change
                .effects
                .iter()
                .flatten()
                .chain(&change.add_effects)
                .try_for_each(|effect| known.effect_ref(effect))?;
        }
        let at = match (&args["at"], args["section"].as_str()) {
            (Value::Null, Some(section)) => json!({ "section": section, "nth": args["nth"].as_u64().unwrap_or(1) }),
            (at, _) => at.clone(),
        };
        let (from, to) = if at.is_null() {
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            span(&project, &at)?
        };
        let track = args["track"].as_str().or_else(|| args["group"].as_str());
        let only_item = args["item"].as_u64();
        let only_lane = args["lane"].as_u64();
        let only_clips: Option<Vec<u64>> = args["clips"].as_array().map(|c| c.iter().filter_map(Value::as_u64).collect());
        let only_kind = args["kind"].as_str();
        let with_hits = args["hits"].as_bool().unwrap_or(true);

        let mut items: BTreeMap<u64, (LightingItem, &item::Item)> = BTreeMap::new();
        let mut changed = Vec::new();
        let mut skipped = Vec::new();
        for placed in placed(&project) {
            if !(placed.from < to - OVERLAP && placed.to > from + OVERLAP) {
                continue;
            }
            let clip = &placed.lighting.clips[&placed.clip];
            let track_name = track_name(&project, placed.item.track);
            if only_item.is_some_and(|i| i != placed.item.id.0)
                || only_lane.is_some_and(|l| l != u64::from(clip.lane.0))
                || only_clips.as_ref().is_some_and(|c| !c.contains(&u64::from(placed.clip.0)))
                || track.is_some_and(|asked| !names(&project, &placed, asked))
                || (!with_hits && track_name.to_lowercase().starts_with("hits"))
            {
                continue;
            }
            let what = plays(&project, &clip.content);
            if only_kind.is_some_and(|k| what["kind"] != k) {
                continue;
            }
            let (lighting, _) = items
                .entry(placed.item.id.0)
                .or_insert_with(|| (placed.lighting.clone(), placed.item));
            let mut done: Vec<&str> = Vec::new();
            let edit = |lighting: &mut LightingItem, edit: lighting_item::Edit| -> Result<(), Fault> {
                *lighting = lighting
                    .apply(&edit)
                    .map_err(|why| Fault::new(Class::Refused, format!("item {} clip {}: {why}", placed.item.id.0, placed.clip.0)))?;
                Ok(())
            };
            if change.touches_palettes() {
                match (&clip.content, resolved(&project, &clip.content)) {
                    // Nothing it plays changes (an effect to remove it hasn't): left as it is.
                    (ClipContent::Preset { .. }, Some((palettes, _))) if change.lay(palettes.clone()) == palettes => {}
                    (ClipContent::Preset { name, .. }, Some((palettes, _))) => {
                        let content = ClipContent::Preset { kind: PresetKind::Set, name: name.clone(), palettes: change.lay(palettes) };
                        edit(lighting, lighting_item::Edit::SetClipContent { clip: placed.clip, content })?;
                        done.push("look");
                    }
                    (ClipContent::Effect { effect, .. }, _) if change.removes(effect) => {
                        edit(lighting, lighting_item::Edit::SetClipMuted { clip: placed.clip, muted: true })?;
                        done.push("muted (its effect removed)");
                    }
                    (ClipContent::Effect { effect, .. }, _) if !change.params.is_empty() && change.params_apply(effect) => {
                        for (name, value) in &change.params {
                            edit(lighting, lighting_item::Edit::SetEffectParam { clip: placed.clip, name: name.clone(), value: *value })?;
                        }
                        done.push("params");
                    }
                    _ => skipped.push(json!({ "item": placed.item.id.0, "clip": placed.clip.0, "track": track_name, "plays": what, "why": "not a scene or a look of palettes: change it with lighting.place over it, or mute it" })),
                }
            }
            if let Some(intensity) = change.intensity {
                edit(
                    lighting,
                    lighting_item::Edit::SetClipIntensity {
                        clip: placed.clip,
                        intensity,
                    },
                )?;
                done.push("intensity");
            }
            if let Some(muted) = change.muted {
                edit(lighting, lighting_item::Edit::SetClipMuted { clip: placed.clip, muted })?;
                done.push(if muted { "muted" } else { "unmuted" });
            }
            if let Some(muted) = change.lane_muted
                && lighting.lane(clip.lane).is_some_and(|lane| lane.muted != muted)
            {
                edit(lighting, lighting_item::Edit::SetLaneMuted { lane: clip.lane, muted })?;
                done.push(if muted { "lane muted" } else { "lane unmuted" });
            }
            if !done.is_empty() {
                changed.push(json!({ "item": placed.item.id.0, "clip": placed.clip.0, "track": track_name, "at": when(&project, placed.from, placed.to), "was": what, "changed": done }));
            }
        }
        if changed.is_empty() {
            return Err(Fault::new(
                Class::NotFound,
                format!(
                    "nothing to change: no clip {}over {from:.2}-{to:.2} s takes this change",
                    track.map(|t| format!("of {t} ")).unwrap_or_default()
                ),
            )
            .with_detail(json!({ "skipped": skipped }))
            .with_see(["lighting.show_of_song"])
            .with_retry(Retry::AfterReading));
        }
        let mut written = 0;
        for (id, (lighting, item)) in &items {
            if LightingItem::from_data(&item.data).as_ref() != Some(lighting) {
                self.inner
                    .call("item.set_item_data", json!({ "id": id, "data": lighting.to_data() }))?;
                written += 1;
            }
        }
        Ok(
            json!({ "changed": changed.len(), "items": written, "clips": changed, "skipped": skipped, "undo": "history.undo takes the whole change back" }),
        )
    }
}
