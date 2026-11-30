//! A lighting item in an item's fields, one per fact, so two people
//! editing two clips (or two fields of one) both keep their change:
//!
//! ```text
//! lane.<id>.name  .order  .target  .muted  .locked
//! clip.<id>.lane  .start  .length  .offset  .fade_in  .fade_out  .speed
//!          .phase .intensity .blend .priority .looped .loop_beats .muted
//!          .content (cue|look|effect|preset|item)
//!          .list .cue | .name | .name .bars .param.<p> | .preset .name | .item
//! ```
//!
//! A target is text: `group:Movers`, `role:Wash`, `fixtures:1,2,3`.

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use item::{ItemId, KindData, KindValue};
use show::{CueId, CueListId};

use crate::{Blend, Clip, ClipContent, ClipId, Lane, LaneId, LightingItem, Target, preset_name, preset_named};

fn target_text(target: &Target) -> String {
    match target {
        Target::Group(name) => format!("group:{name}"),
        Target::Role(name) => format!("role:{name}"),
        Target::Fixtures(chans) => {
            let list: Vec<String> = chans.iter().map(ToString::to_string).collect();
            format!("fixtures:{}", list.join(","))
        }
    }
}

fn target_of(text: &str) -> Option<Target> {
    let (kind, rest) = text.split_once(':')?;
    match kind {
        "group" => Some(Target::Group(rest.to_string())),
        "role" => Some(Target::Role(rest.to_string())),
        "fixtures" if rest.is_empty() => Some(Target::Fixtures(Vec::new())),
        "fixtures" => rest.split(',').map(|n| n.parse().ok()).collect::<Option<Vec<_>>>().map(Target::Fixtures),
        _ => None,
    }
}

fn blend_name(blend: Blend) -> &'static str {
    match blend {
        Blend::Ltp => "ltp",
        Blend::Htp => "htp",
        Blend::Add => "add",
    }
}

fn blend_named(name: &str) -> Option<Blend> {
    [Blend::Ltp, Blend::Htp, Blend::Add].into_iter().find(|b| blend_name(*b) == name)
}

#[expect(clippy::as_conversions, clippy::cast_precision_loss, reason = "ids and indices are far below 2^52")]
fn number(n: u64) -> KindValue {
    KindValue::Number(n as f64)
}

/// A whole, non-negative number stored as a float.
#[expect(clippy::as_conversions, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked whole and in range first")]
fn whole(value: &KindValue) -> Option<u64> {
    match value {
        KindValue::Number(n) if n.is_finite() && *n >= 0.0 && *n <= 9.0e15 && (*n as u64) as f64 == *n => Some(*n as u64),
        _ => None,
    }
}

fn real(value: &KindValue) -> Option<f64> {
    match value {
        KindValue::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

fn flag(value: &KindValue) -> Option<bool> {
    match value {
        KindValue::Flag(b) => Some(*b),
        _ => None,
    }
}

fn text(value: &KindValue) -> Option<&str> {
    match value {
        KindValue::Text(t) => Some(t),
        _ => None,
    }
}

pub(crate) fn write(lighting: &LightingItem) -> KindData {
    let mut data = KindData::new();
    let mut put = |key: String, value: KindValue| {
        data.insert(key, value);
    };
    for (order, lane) in lighting.lanes.iter().enumerate() {
        let k = |field: &str| format!("lane.{}.{field}", lane.id.0);
        put(k("name"), KindValue::Text(lane.name.clone()));
        put(k("order"), number(u64::try_from(order).unwrap_or(u64::MAX)));
        put(k("muted"), KindValue::Flag(lane.muted));
        put(k("locked"), KindValue::Flag(lane.locked));
        if let Some(target) = &lane.target {
            put(k("target"), KindValue::Text(target_text(target)));
        }
    }
    for clip in lighting.clips.values() {
        let k = |field: &str| format!("clip.{}.{field}", clip.id.0);
        put(k("lane"), number(u64::from(clip.lane.0)));
        for (field, value) in [
            ("start", clip.start),
            ("length", clip.length),
            ("offset", clip.offset),
            ("fade_in", clip.fade_in),
            ("fade_out", clip.fade_out),
            ("speed", clip.speed),
            ("phase", clip.phase),
            ("intensity", clip.intensity),
        ] {
            put(k(field), KindValue::Number(value));
        }
        put(k("blend"), KindValue::Text(blend_name(clip.blend).to_string()));
        put(k("priority"), number(u64::from(clip.priority)));
        put(k("looped"), KindValue::Flag(clip.looped));
        put(k("muted"), KindValue::Flag(clip.muted));
        if let Some(beats) = clip.loop_beats {
            put(k("loop_beats"), KindValue::Number(beats));
        }
        let kind = match &clip.content {
            ClipContent::Cue { list, cue } => {
                put(k("list"), number(list.0));
                put(k("cue"), number(cue.0));
                "cue"
            }
            ClipContent::Look { look } => {
                put(k("name"), KindValue::Text(look.clone()));
                "look"
            }
            ClipContent::Effect { effect, bars, params } => {
                put(k("name"), KindValue::Text(effect.clone()));
                if let Some(bars) = bars {
                    put(k("bars"), KindValue::Number(*bars));
                }
                for (param, value) in params {
                    put(k(&format!("param.{param}")), KindValue::Number(*value));
                }
                "effect"
            }
            ClipContent::Preset { kind, name } => {
                put(k("preset"), KindValue::Text(preset_name(*kind).to_string()));
                put(k("name"), KindValue::Text(name.clone()));
                "preset"
            }
            ClipContent::Item { item } => {
                put(k("item"), number(item.0));
                "item"
            }
        };
        put(k("content"), KindValue::Text(kind.to_string()));
    }
    data
}

/// The fields of one lane or clip: `id -> field -> value`.
type Fields<'a> = BTreeMap<u32, BTreeMap<&'a str, &'a KindValue>>;

pub(crate) fn read(data: &KindData) -> Option<LightingItem> {
    let (mut lanes, mut clips): (Fields<'_>, Fields<'_>) = (BTreeMap::new(), BTreeMap::new());
    for (key, value) in data {
        let mut parts = key.splitn(3, '.');
        let (Some(what), Some(id), Some(field)) = (parts.next(), parts.next(), parts.next()) else {
            return None;
        };
        let id: u32 = id.parse().ok()?;
        match what {
            "lane" => lanes.entry(id).or_default().insert(field, value),
            "clip" => clips.entry(id).or_default().insert(field, value),
            _ => return None,
        };
    }
    let mut ordered: Vec<(u64, Lane)> = Vec::new();
    for (id, fields) in &lanes {
        let target = match fields.get("target") {
            None => None,
            Some(value) => Some(target_of(text(value)?)?),
        };
        let lane = Lane {
            id: LaneId(*id),
            name: text(fields.get("name")?)?.to_string(),
            target,
            muted: flag(fields.get("muted")?)?,
            locked: flag(fields.get("locked")?)?,
        };
        ordered.push((whole(fields.get("order")?)?, lane));
    }
    ordered.sort_by_key(|(order, lane)| (*order, lane.id));
    let mut lighting = LightingItem {
        lanes: ordered.into_iter().map(|(_, lane)| lane).collect(),
        clips: BTreeMap::new(),
    };
    for (id, fields) in &clips {
        let get = |field: &str| fields.get(field).copied();
        let num = |field: &str| real(get(field)?);
        let content = match text(get("content")?)? {
            "cue" => ClipContent::Cue {
                list: CueListId(whole(get("list")?)?),
                cue: CueId(whole(get("cue")?)?),
            },
            "look" => ClipContent::Look {
                look: text(get("name")?)?.to_string(),
            },
            "effect" => {
                let mut params = BTreeMap::new();
                for (field, value) in fields {
                    if let Some(param) = field.strip_prefix("param.") {
                        params.insert(param.to_string(), real(value)?);
                    }
                }
                let bars = match get("bars") {
                    None => None,
                    Some(value) => Some(real(value)?),
                };
                ClipContent::Effect {
                    effect: text(get("name")?)?.to_string(),
                    bars,
                    params,
                }
            }
            "preset" => ClipContent::Preset {
                kind: preset_named(text(get("preset")?)?)?,
                name: text(get("name")?)?.to_string(),
            },
            "item" => ClipContent::Item {
                item: ItemId(whole(get("item")?)?),
            },
            _ => return None,
        };
        let loop_beats = match get("loop_beats") {
            None => None,
            Some(value) => Some(real(value)?),
        };
        let clip = Clip {
            id: ClipId(*id),
            lane: LaneId(u32::try_from(whole(get("lane")?)?).ok()?),
            start: num("start")?,
            length: num("length")?,
            content,
            offset: num("offset")?,
            fade_in: num("fade_in")?,
            fade_out: num("fade_out")?,
            speed: num("speed")?,
            phase: num("phase")?,
            intensity: num("intensity")?,
            blend: blend_named(text(get("blend")?)?)?,
            priority: u8::try_from(whole(get("priority")?)?).ok()?,
            looped: flag(get("looped")?)?,
            loop_beats,
            muted: flag(get("muted")?)?,
        };
        if lighting.lane(clip.lane).is_none() || clip.check().is_err() {
            return None;
        }
        lighting.clips.insert(clip.id, clip);
    }
    Some(lighting)
}
