//! A lighting item in an item's fields, one per fact, so two people
//! editing two clips (or two fields of one) both keep their change:
//!
//! ```text
//! lane.<id>.name  .order  .target  .muted  .locked  .column  .attributes
//! clip.<id>.lane  .start  .length  .offset  .fade_in  .fade_out  .speed
//!          .phase .intensity .blend .priority .looped .loop_beats .muted
//!          .content (cue|look|effect|preset|item|press|step)
//!          .env.<level|size|rate|offset> .pin.item .pin.at .pin.length
//!          .list .step (go|go_to|release) .cue | .list .cue | .name | .name .bars .param.<p> | .preset .name | .item | .entry
//!          .colour .position .beam .level .fx.<i>.name .fx.<i>.bars
//!          .fx.<i>.param.<p> (a preset of kind set)  .target .tracks
//!          .fan.fade.from .fan.fade.to .fan.delay.from .fan.delay.to .fan.tricks
//! ```
//!
//! An effect's MAtricks (a clip's own, or `fx.<i>.` before each for a
//! set's): `.tricks .trick_preset .timing.phase_x.from .timing.phase_x.to`
//! (and `phase_y`, `phase_z`, `speed`) `.timing.direction`.
//!
//! A chain of tricks is text, the tricks separated by `,`: `block 2`,
//! `group 2`, `wings 2`, `shuffle 7`, `shift -1`, `reverse`, `mirror`,
//! `invert pan` (`tilt`, `pan_tilt`, `all`), `pick 2`, `pick 0 of 3`,
//! `on y (wings 2)`; the empty
//! text is the empty chain. A direction is `forward`, `reverse`, `bounce`,
//! `build` or `negative`.
//!
//! An envelope is text, its points separated by `;`: `0 1; 4 0.5 bezier 0.3`
//! (beats from the clip's start, the value, then the shape and tension of
//! the curve on from there, left out for a straight line).
//!
//! A target is text: `group:Movers`, `role:Wash`, `fixtures:1,2,3`,
//! `tag:Bars`, `union(role:Wash|role:Back)`, `half(x<0;role:Wash)` (the
//! comparison one of `<`, `<=`, `>`, `>=`).

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use item::{ItemId, KindData, KindValue};
use show::{CueId, CueListId};

use crate::{
    Attributes, Blend, Clip, ClipContent, ClipFan, ClipId, ClipParam, Direction, EffectRef, FromTo, Invert, InvertScope, Lane, LaneId,
    LightingItem, ListStep, Palettes, Pin, Side, Target, TimingOverride, Trick, preset_name, preset_named,
};

fn target_text(target: &Target) -> String {
    match target {
        Target::Group(name) => format!("group:{name}"),
        Target::Role(name) => format!("role:{name}"),
        Target::Tag(name) => format!("tag:{name}"),
        Target::Fixtures(chans) => {
            let list: Vec<String> = chans.iter().map(ToString::to_string).collect();
            format!("fixtures:{}", list.join(","))
        }
        Target::Union(all) => {
            let list: Vec<String> = all.iter().map(target_text).collect();
            format!("union({})", list.join("|"))
        }
        Target::Half { of, axis, cmp, at } => {
            let axis = match axis {
                patch::Axis::X => "x",
                patch::Axis::Y => "y",
                patch::Axis::Z => "z",
            };
            let cmp = match cmp {
                patch::Cmp::Lt => "<",
                patch::Cmp::Le => "<=",
                patch::Cmp::Gt => ">",
                patch::Cmp::Ge => ">=",
            };
            format!("half({axis}{cmp}{at};{})", target_text(of))
        }
    }
}

/// `text` split at `sep` where no parenthesis is open.
fn split_top(text: &str, sep: char) -> Vec<&str> {
    let (mut depth, mut from, mut parts) = (0_i32, 0, Vec::new());
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                parts.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

fn target_of(text: &str) -> Option<Target> {
    if let Some(inner) = text.strip_prefix("union(").and_then(|t| t.strip_suffix(')')) {
        return split_top(inner, '|')
            .into_iter()
            .map(target_of)
            .collect::<Option<Vec<_>>>()
            .map(Target::Union);
    }
    if let Some(inner) = text.strip_prefix("half(").and_then(|t| t.strip_suffix(')')) {
        let (plane, of) = inner.split_once(';')?;
        let mut chars = plane.chars();
        let axis = match chars.next()? {
            'x' => patch::Axis::X,
            'y' => patch::Axis::Y,
            'z' => patch::Axis::Z,
            _ => return None,
        };
        let rest = chars.as_str();
        let (cmp, at) = if let Some(at) = rest.strip_prefix("<=") {
            (patch::Cmp::Le, at)
        } else if let Some(at) = rest.strip_prefix(">=") {
            (patch::Cmp::Ge, at)
        } else if let Some(at) = rest.strip_prefix('<') {
            (patch::Cmp::Lt, at)
        } else {
            (patch::Cmp::Gt, rest.strip_prefix('>')?)
        };
        return Some(Target::Half {
            of: alloc::boxed::Box::new(target_of(of)?),
            axis,
            cmp,
            at: at.parse().ok()?,
        });
    }
    let (kind, rest) = text.split_once(':')?;
    match kind {
        "group" => Some(Target::Group(rest.to_string())),
        "role" => Some(Target::Role(rest.to_string())),
        "tag" => Some(Target::Tag(rest.to_string())),
        "fixtures" if rest.is_empty() => Some(Target::Fixtures(Vec::new())),
        "fixtures" => rest
            .split(',')
            .map(|n| n.parse().ok())
            .collect::<Option<Vec<_>>>()
            .map(Target::Fixtures),
        _ => None,
    }
}

fn blend_name(blend: Blend) -> &'static str {
    match blend {
        Blend::Ltp => "ltp",
        Blend::Htp => "htp",
        Blend::Add => "add",
        Blend::Subtract => "subtract",
        Blend::Multiply => "multiply",
        Blend::Mask => "mask",
    }
}

fn blend_named(name: &str) -> Option<Blend> {
    [Blend::Ltp, Blend::Htp, Blend::Add, Blend::Subtract, Blend::Multiply, Blend::Mask]
        .into_iter()
        .find(|b| blend_name(*b) == name)
}

#[expect(clippy::as_conversions, clippy::cast_precision_loss, reason = "ids and indices are far below 2^52")]
fn number(n: u64) -> KindValue {
    KindValue::Number(n as f64)
}

/// A whole, non-negative number stored as a float.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked whole and in range first"
)]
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

fn axis_name(axis: patch::Axis) -> &'static str {
    match axis {
        patch::Axis::X => "x",
        patch::Axis::Y => "y",
        patch::Axis::Z => "z",
    }
}

fn axis_named(name: &str) -> Option<patch::Axis> {
    [patch::Axis::X, patch::Axis::Y, patch::Axis::Z]
        .into_iter()
        .find(|a| axis_name(*a) == name)
}

fn invert_name(invert: Invert) -> &'static str {
    match invert {
        Invert::Pan => "pan",
        Invert::Tilt => "tilt",
        Invert::PanTilt => "pan_tilt",
        Invert::All => "all",
    }
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Near => "near",
        Side::Far => "far",
    }
}

fn scope_name(scope: InvertScope) -> &'static str {
    match scope {
        InvertScope::Relative => "relative",
        InvertScope::Absolute => "absolute",
        InvertScope::Both => "both",
    }
}

fn invert_named(name: &str) -> Option<Invert> {
    [Invert::Pan, Invert::Tilt, Invert::PanTilt, Invert::All]
        .into_iter()
        .find(|i| invert_name(*i) == name)
}

fn trick_text(trick: &Trick) -> String {
    match trick {
        Trick::Block(n) => format!("block {n}"),
        Trick::Group(n) => format!("group {n}"),
        Trick::Wings(n) => format!("wings {n}"),
        Trick::Shuffle(seed) => format!("shuffle {seed}"),
        Trick::Shift(n) => format!("shift {n}"),
        Trick::Reverse => "reverse".to_string(),
        Trick::Mirror => "mirror".to_string(),
        Trick::Invert(style) => format!("invert {}", invert_name(*style)),
        Trick::InvertWith { style, side, scope } => {
            format!("invert {} {} {}", invert_name(*style), side_name(*side), scope_name(*scope))
        }
        Trick::ShuffleLines(seed) => format!("shuffle_lines {seed}"),
        Trick::Width(n) => format!("width {n}"),
        Trick::PerLine => "per_line".to_string(),
        Trick::OnAxis(axis, inner) => format!("on {} ({})", axis_name(*axis), trick_text(inner)),
        Trick::Pick { index, of: None } => format!("pick {index}"),
        Trick::Pick { index, of: Some(of) } => format!("pick {index} of {of}"),
    }
}

fn trick_of(text: &str) -> Option<Trick> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("on ") {
        let (axis, inner) = rest.split_once(' ')?;
        let inner = inner.trim().strip_prefix('(')?.strip_suffix(')')?;
        return Some(Trick::OnAxis(axis_named(axis)?, alloc::boxed::Box::new(trick_of(inner)?)));
    }
    let (word, arg) = text.split_once(' ').map_or((text, ""), |(w, a)| (w, a.trim()));
    Some(match word {
        "block" => Trick::Block(arg.parse().ok()?),
        "group" => Trick::Group(arg.parse().ok()?),
        "wings" => Trick::Wings(arg.parse().ok()?),
        "shuffle" => Trick::Shuffle(arg.parse().ok()?),
        "shift" => Trick::Shift(arg.parse().ok()?),
        "reverse" if arg.is_empty() => Trick::Reverse,
        "mirror" if arg.is_empty() => Trick::Mirror,
        "pick" => match arg.split_once(" of ") {
            Some((index, of)) => Trick::Pick {
                index: index.trim().parse().ok()?,
                of: Some(of.trim().parse().ok()?),
            },
            None => Trick::Pick {
                index: arg.parse().ok()?,
                of: None,
            },
        },
        "shuffle_lines" => Trick::ShuffleLines(arg.parse().ok()?),
        "width" => Trick::Width(arg.parse().ok()?),
        "per_line" if arg.is_empty() => Trick::PerLine,
        "invert" => match arg.split_whitespace().collect::<alloc::vec::Vec<_>>().as_slice() {
            [style] => Trick::Invert(invert_named(style)?),
            [style, side, scope] => Trick::InvertWith {
                style: invert_named(style)?,
                side: [Side::Near, Side::Far].into_iter().find(|s| side_name(*s) == *side)?,
                scope: [InvertScope::Relative, InvertScope::Absolute, InvertScope::Both]
                    .into_iter()
                    .find(|s| scope_name(*s) == *scope)?,
            },
            _ => return None,
        },
        _ => return None,
    })
}

fn tricks_text(tricks: &[Trick]) -> String {
    let all: Vec<String> = tricks.iter().map(trick_text).collect();
    all.join(", ")
}

fn tricks_of(text: &str) -> Option<Vec<Trick>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    split_top(text, ',').into_iter().map(trick_of).collect()
}

fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Forward => "forward",
        Direction::Reverse => "reverse",
        Direction::Bounce => "bounce",
        Direction::Build => "build",
        Direction::Negative => "negative",
    }
}

fn direction_named(name: &str) -> Option<Direction> {
    [
        Direction::Forward,
        Direction::Reverse,
        Direction::Bounce,
        Direction::Build,
        Direction::Negative,
    ]
    .into_iter()
    .find(|d| direction_name(*d) == name)
}

/// An effect's MAtricks: its tricks, its trick preset, its timing.
type Matricks = (Option<Vec<Trick>>, Option<String>, TimingOverride);

/// The fields an effect's MAtricks are stored in, named without the
/// clip's (or the set's effect's) prefix.
fn matricks_fields(tricks: Option<&Vec<Trick>>, trick_preset: Option<&String>, timing: &TimingOverride) -> Vec<(String, KindValue)> {
    let mut out = Vec::new();
    if let Some(tricks) = tricks {
        out.push(("tricks".to_string(), KindValue::Text(tricks_text(tricks))));
    }
    if let Some(preset) = trick_preset {
        out.push(("trick_preset".to_string(), KindValue::Text(preset.clone())));
    }
    let TimingOverride {
        phase_x,
        phase_y,
        phase_z,
        speed,
        direction,
    } = timing;
    for (name, value) in [("phase_x", phase_x), ("phase_y", phase_y), ("phase_z", phase_z), ("speed", speed)] {
        if let Some(FromTo { from, to }) = value {
            out.push((format!("timing.{name}.from"), KindValue::Number(*from)));
            out.push((format!("timing.{name}.to"), KindValue::Number(*to)));
        }
    }
    if let Some(direction) = direction {
        out.push((
            "timing.direction".to_string(),
            KindValue::Text(direction_name(*direction).to_string()),
        ));
    }
    out
}

/// Whether `field` is one [`matricks_fields`] writes.
fn is_matricks(field: &str) -> bool {
    matches!(field, "tricks" | "trick_preset") || field.starts_with("timing.")
}

/// An effect's MAtricks read back through `get` (a field by its name
/// without the prefix); `None` when one is the wrong type or doesn't read.
fn matricks_of<'v>(get: &dyn Fn(&str) -> Option<&'v KindValue>) -> Option<Matricks> {
    let tricks = match get("tricks") {
        None => None,
        Some(value) => Some(tricks_of(text(value)?)?),
    };
    let trick_preset = match get("trick_preset") {
        None => None,
        Some(value) => Some(text(value)?.to_string()),
    };
    let from_to = |name: &str| -> Option<Option<FromTo>> {
        match (get(&format!("timing.{name}.from")), get(&format!("timing.{name}.to"))) {
            (None, None) => Some(None),
            (Some(from), Some(to)) => Some(Some(FromTo {
                from: real(from)?,
                to: real(to)?,
            })),
            _ => None,
        }
    };
    let timing = TimingOverride {
        phase_x: from_to("phase_x")?,
        phase_y: from_to("phase_y")?,
        phase_z: from_to("phase_z")?,
        speed: from_to("speed")?,
        direction: match get("timing.direction") {
            None => None,
            Some(value) => Some(direction_named(text(value)?)?),
        },
    };
    Some((tricks, trick_preset, timing))
}

fn fan_fields(fan: &ClipFan) -> Vec<(String, KindValue)> {
    let ClipFan { fade, delay, tricks } = fan;
    let mut out = Vec::new();
    for (name, FromTo { from, to }) in [("fade", fade), ("delay", delay)] {
        out.push((format!("fan.{name}.from"), KindValue::Number(*from)));
        out.push((format!("fan.{name}.to"), KindValue::Number(*to)));
    }
    out.push(("fan.tricks".to_string(), KindValue::Text(tricks_text(tricks))));
    out
}

/// A clip's fan from its fields: `Some(None)` when it has none.
fn fan_of<'v>(get: &dyn Fn(&str) -> Option<&'v KindValue>) -> Option<Option<ClipFan>> {
    let Some(tricks) = get("fan.tricks") else { return Some(None) };
    let from_to = |name: &str| {
        Some(FromTo {
            from: real(get(&format!("fan.{name}.from"))?)?,
            to: real(get(&format!("fan.{name}.to"))?)?,
        })
    };
    Some(Some(ClipFan {
        fade: from_to("fade")?,
        delay: from_to("delay")?,
        tricks: tricks_of(text(tricks)?)?,
    }))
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
        if let Some(column) = lane.column {
            put(k("column"), number(u64::from(column.0)));
        }
        if lane.attributes != Attributes::All {
            put(k("attributes"), KindValue::Text(attributes_name(lane.attributes).to_string()));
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
        if let Some(target) = &clip.target {
            put(k("target"), KindValue::Text(target_text(target)));
        }
        if clip.tracks {
            put(k("tracks"), KindValue::Flag(true));
        }
        if let Some(fan) = &clip.fan {
            for (field, value) in fan_fields(fan) {
                put(k(&field), value);
            }
        }
        for (param, points) in &clip.envelopes {
            put(k(&format!("env.{}", param.name())), KindValue::Text(points_text(points)));
        }
        if let Some(Pin { item, at, length }) = clip.pin {
            put(k("pin.item"), number(item.0));
            put(k("pin.at"), KindValue::Number(at));
            put(k("pin.length"), KindValue::Number(length));
        }
        let kind = match &clip.content {
            ClipContent::Step { list, step } => {
                put(k("list"), number(list.0));
                let name = match step {
                    ListStep::Go => "go",
                    ListStep::GoTo { cue } => {
                        put(k("cue"), number(cue.0));
                        "go_to"
                    }
                    ListStep::Release => "release",
                };
                put(k("step"), KindValue::Text(name.to_string()));
                "step"
            }
            ClipContent::Cue { list, cue } => {
                put(k("list"), number(list.0));
                put(k("cue"), number(cue.0));
                "cue"
            }
            ClipContent::Look { look } => {
                put(k("name"), KindValue::Text(look.clone()));
                "look"
            }
            ClipContent::Effect {
                effect,
                bars,
                params,
                tricks,
                trick_preset,
                timing,
            } => {
                put(k("name"), KindValue::Text(effect.clone()));
                if let Some(bars) = bars {
                    put(k("bars"), KindValue::Number(*bars));
                }
                for (param, value) in params {
                    put(k(&format!("param.{param}")), KindValue::Number(*value));
                }
                for (field, value) in matricks_fields(tricks.as_ref(), trick_preset.as_ref(), timing) {
                    put(k(&field), value);
                }
                "effect"
            }
            ClipContent::Preset { kind, name, palettes } => {
                put(k("preset"), KindValue::Text(preset_name(*kind).to_string()));
                put(k("name"), KindValue::Text(name.clone()));
                let Palettes {
                    colour,
                    position,
                    beam,
                    level,
                    direction,
                    nudge,
                    effects,
                } = palettes;
                for (field, v) in [("direction", direction), ("nudge", nudge)] {
                    if let Some(v) = v {
                        put(k(field), KindValue::Text(vec3_text(v)));
                    }
                }
                for (field, name) in [("colour", colour), ("position", position), ("beam", beam)] {
                    if let Some(name) = name {
                        put(k(field), KindValue::Text(name.clone()));
                    }
                }
                if let Some(level) = level {
                    put(k("level"), KindValue::Number(*level));
                }
                for (
                    i,
                    EffectRef {
                        effect,
                        bars,
                        params,
                        tricks,
                        trick_preset,
                        timing,
                    },
                ) in effects.iter().enumerate()
                {
                    put(k(&format!("fx.{i}.name")), KindValue::Text(effect.clone()));
                    if let Some(bars) = bars {
                        put(k(&format!("fx.{i}.bars")), KindValue::Number(*bars));
                    }
                    for (param, value) in params {
                        put(k(&format!("fx.{i}.param.{param}")), KindValue::Number(*value));
                    }
                    for (field, value) in matricks_fields(tricks.as_ref(), trick_preset.as_ref(), timing) {
                        put(k(&format!("fx.{i}.{field}")), value);
                    }
                }
                "preset"
            }
            ClipContent::Item { item } => {
                put(k("item"), number(item.0));
                "item"
            }
            ClipContent::Press { entry } => {
                put(k("entry"), KindValue::Text(entry.clone()));
                "press"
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
            column: match fields.get("column") {
                None => None,
                Some(value) => Some(playback::ColumnId(u32::try_from(whole(value)?).ok()?)),
            },
            attributes: match fields.get("attributes") {
                None => Attributes::All,
                Some(value) => attributes_named(text(value)?)?,
            },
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
                let (tricks, trick_preset, timing) = matricks_of(&get)?;
                ClipContent::Effect {
                    effect: text(get("name")?)?.to_string(),
                    bars,
                    params,
                    tricks,
                    trick_preset,
                    timing,
                }
            }
            "preset" => ClipContent::Preset {
                kind: preset_named(text(get("preset")?)?)?,
                name: text(get("name")?)?.to_string(),
                palettes: palettes_of(fields)?,
            },
            "item" => ClipContent::Item {
                item: ItemId(whole(get("item")?)?),
            },
            "press" => ClipContent::Press {
                entry: text(get("entry")?)?.to_string(),
            },
            "step" => ClipContent::Step {
                list: CueListId(whole(get("list")?)?),
                step: match text(get("step")?)? {
                    "go" => ListStep::Go,
                    "go_to" => ListStep::GoTo {
                        cue: CueId(whole(get("cue")?)?),
                    },
                    "release" => ListStep::Release,
                    _ => return None,
                },
            },
            _ => return None,
        };
        let target = match get("target") {
            None => None,
            Some(value) => Some(target_of(text(value)?)?),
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
            target,
            tracks: match get("tracks") {
                None => false,
                Some(value) => flag(value)?,
            },
            fan: fan_of(&get)?,
            envelopes: envelopes_of(fields)?,
            pin: match get("pin.item") {
                None => None,
                Some(value) => Some(Pin {
                    item: ItemId(whole(value)?),
                    at: num("pin.at")?,
                    length: num("pin.length")?,
                }),
            },
        };
        if lighting.lane(clip.lane).is_none() || clip.check().is_err() {
            return None;
        }
        lighting.clips.insert(clip.id, clip);
    }
    Some(lighting)
}

const FAMILIES: [Attributes; 5] = [
    Attributes::All,
    Attributes::Colour,
    Attributes::Position,
    Attributes::Beam,
    Attributes::Intensity,
];

fn attributes_name(attributes: Attributes) -> &'static str {
    match attributes {
        Attributes::All => "all",
        Attributes::Colour => "colour",
        Attributes::Position => "position",
        Attributes::Beam => "beam",
        Attributes::Intensity => "intensity",
    }
}

fn attributes_named(name: &str) -> Option<Attributes> {
    FAMILIES.into_iter().find(|a| attributes_name(*a) == name)
}

fn shape_name(shape: curve::Shape) -> &'static str {
    use curve::Shape;
    match shape {
        Shape::Linear => "linear",
        Shape::Square => "square",
        Shape::SlowStartEnd => "slow_start_end",
        Shape::FastStart => "fast_start",
        Shape::FastEnd => "fast_end",
        Shape::Bezier => "bezier",
    }
}

fn points_text(points: &[curve::Point]) -> String {
    let all: Vec<String> = points
        .iter()
        .map(|p| match (p.shape, p.tension) {
            (curve::Shape::Linear, 0.0) => format!("{} {}", p.at, p.value),
            (shape, tension) => format!("{} {} {} {tension}", p.at, p.value, shape_name(shape)),
        })
        .collect();
    all.join("; ")
}

fn points_of(text: &str) -> Option<Vec<curve::Point>> {
    text.split(';')
        .map(|point| {
            let mut parts = point.split_whitespace();
            let mut read = curve::Point::new(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            if let Some(name) = parts.next() {
                read.shape = (0..=5).map(curve::Shape::from_reaper).find(|s| shape_name(*s) == name)?;
                read.tension = parts.next()?.parse().ok()?;
            }
            parts.next().is_none().then_some(read)
        })
        .collect()
}

/// A clip's envelopes from its fields. One for a parameter this build
/// doesn't know moves nothing.
fn envelopes_of(fields: &BTreeMap<&str, &KindValue>) -> Option<BTreeMap<ClipParam, Vec<curve::Point>>> {
    let mut envelopes = BTreeMap::new();
    for (field, value) in fields {
        if let Some(param) = field.strip_prefix("env.").and_then(ClipParam::named) {
            envelopes.insert(param, points_of(text(value)?)?);
        }
    }
    Some(envelopes)
}

/// A point or direction as its field holds it: `x y z`.
fn vec3_text(v: &patch::Vec3) -> String {
    alloc::format!("{} {} {}", v.x, v.y, v.z)
}

fn vec3_of(text: &str) -> Option<patch::Vec3> {
    let mut parts = text.split_whitespace().map(|p| p.parse::<f64>().ok());
    let v = patch::Vec3 {
        x: parts.next()??,
        y: parts.next()??,
        z: parts.next()??,
    };
    parts.next().is_none().then_some(v)
}

/// A preset's palettes from its clip's fields (none for a single preset).
fn palettes_of(fields: &BTreeMap<&str, &KindValue>) -> Option<Palettes> {
    let get = |field: &str| fields.get(field).copied();
    let name = |field: &str| match get(field) {
        None => Some(None),
        Some(value) => text(value).map(|t| Some(t.to_string())),
    };
    let level = match get("level") {
        None => None,
        Some(value) => Some(real(value)?),
    };
    let mut effects: BTreeMap<usize, EffectRef> = BTreeMap::new();
    for (field, value) in fields {
        let Some(rest) = field.strip_prefix("fx.") else { continue };
        let (i, what) = rest.split_once('.')?;
        let entry = effects.entry(i.parse().ok()?).or_default();
        match what {
            "name" => entry.effect = text(value)?.to_string(),
            "bars" => entry.bars = Some(real(value)?),
            what if is_matricks(what) => {}
            _ => {
                entry.params.insert(what.strip_prefix("param.")?.to_string(), real(value)?);
            }
        }
    }
    for (i, entry) in &mut effects {
        let (tricks, trick_preset, timing) = matricks_of(&|field: &str| get(&format!("fx.{i}.{field}")))?;
        entry.tricks = tricks;
        entry.trick_preset = trick_preset;
        entry.timing = timing;
    }
    let vec3 = |field: &str| match get(field) {
        None => Some(None),
        Some(value) => vec3_of(text(value)?).map(Some),
    };
    Some(Palettes {
        colour: name("colour")?,
        position: name("position")?,
        beam: name("beam")?,
        level,
        direction: vec3("direction")?,
        nudge: vec3("nudge")?,
        effects: effects.into_values().collect(),
    })
}
