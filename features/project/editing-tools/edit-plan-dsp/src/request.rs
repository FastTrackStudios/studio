//! Building a plan request and saying its answer: the pure parts of old
//! Studio's `DRUMS_PLAN` (`engine-edit/src/drum_plan.rs` at `6985ad98f`),
//! without the song reading. The host reads the group's playing events,
//! the written part, the bars, sections and zones; these turn them into a
//! [`PlanRequest`] and the [`Plan`] into its compact answer.

use std::collections::{BTreeMap, HashMap};

use editing::PlanRequest;
use editing::plan::{Heard, Note, Plan, PlayedEvent, Reason, Section};
use serde_json::{Value as Json, json};

use crate::note_map::{WrittenNote, learn_map};

/// How far before a span's start an event still belongs to it (a pickup
/// played early), seconds (`drum_plan.rs:34`).
pub const LEAD_IN: f64 = 0.060;
/// The written part's notes are mapped to the class whose events land
/// this near them (`drum_plan.rs:37`).
pub const MAP_WINDOW: f64 = 0.060;
/// The separator before an event id's take key (`hits.rs:759` `TAKE_TAG`).
pub const TAKE_TAG: char = '~';
/// The flag word of a second detection of one stroke (`hit_flags.rs:25`).
pub const FALSE_DOUBLE: &str = "false-double";

/// A playing event as the host reads it.
#[derive(Clone, Debug)]
pub struct Detected {
    pub id: String,
    pub class: String,
    pub time: f64,
    pub peak_db: f64,
    /// Heard by its class's key track (old `from_trigger`).
    pub from_key: bool,
    /// Heard by a signal track (old `from_mic`).
    pub from_signal: bool,
    pub ghost: bool,
    pub bleed: bool,
    /// One of a pair (old `flam`).
    pub pair: bool,
    pub unsure: bool,
    pub false_double: bool,
}

/// The span to plan: the named sections' (first to last), else
/// `from`/`to`, else everything.
///
/// # Errors
///
/// A section named that the song hasn't, with the ones it has.
pub fn span_of(sections: &[Section], names: &[String], from: Option<f64>, to: Option<f64>) -> Result<(f64, f64), String> {
    if !names.is_empty() {
        let chosen: Vec<&Section> = sections
            .iter()
            .filter(|s| names.iter().any(|n| n.eq_ignore_ascii_case(&s.name)))
            .collect();
        if chosen.len() != names.len() {
            let known: Vec<&str> = sections.iter().map(|s| s.name.as_str()).collect();
            return Err(format!("no such section among {known:?}"));
        }
        let lo = chosen.iter().map(|s| s.from).fold(f64::INFINITY, f64::min);
        let hi = chosen.iter().map(|s| s.to).fold(f64::NEG_INFINITY, f64::max);
        return Ok((lo, hi));
    }
    Ok((from.unwrap_or(f64::NEG_INFINITY), to.unwrap_or(f64::INFINITY)))
}

/// The take an event is from: its id's code after `~`.
#[must_use]
pub fn take_of(id: &str) -> &str {
    id.rsplit_once(TAKE_TAG).map_or("", |(_, t)| t)
}

/// The events that play in `span` (from a little before its start), as
/// the contract has them. A pair is flagged `pair` (the planner reads the
/// old `flam` too).
#[must_use]
pub fn played_in(played: &[Detected], span: (f64, f64)) -> Vec<PlayedEvent> {
    played
        .iter()
        .filter(|h| h.time >= span.0 - LEAD_IN && h.time < span.1)
        .map(|h| {
            let flags = [
                (h.ghost, "ghost"),
                (h.pair, "pair"),
                (h.bleed, "bleed"),
                (h.unsure, "unsure"),
                (h.false_double, FALSE_DOUBLE),
            ]
            .into_iter()
            .filter(|(yes, _)| *yes)
            .map(|(_, f)| f.to_owned())
            .collect();
            PlayedEvent {
                id: h.id.clone(),
                class: h.class.clone(),
                take: take_of(&h.id).to_owned(),
                time: h.time,
                peak_db: h.peak_db,
                heard: match (h.from_key, h.from_signal) {
                    (true, true) => Heard::Both,
                    (true, false) => Heard::Key,
                    (false, true) => Heard::Signal,
                    (false, false) => Heard::Unknown,
                },
                flags,
            }
        })
        .collect()
}

/// The written part's notes in `span`, each as its class's: by `map`
/// (class → pitch) where given, else learned ([`learn_map`]) with one pitch
/// per class — the mapped pitch with the most notes (a cymbal written on
/// every kick maps to the kick too, but has fewer notes).
#[must_use]
pub fn mapped_notes(notes: &[WrittenNote], hits: &[PlayedEvent], map: &HashMap<String, u8>, span: (f64, f64)) -> Vec<Note> {
    let by_pitch: BTreeMap<u8, String> = if map.is_empty() {
        let mut times: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for h in hits {
            times.entry(h.class.clone()).or_default().push(h.time);
        }
        let classes: Vec<(String, Vec<f64>)> = times
            .into_iter()
            .map(|(p, mut t)| {
                t.sort_by(f64::total_cmp);
                (p, t)
            })
            .collect();
        let mut best: BTreeMap<String, (usize, u8)> = BTreeMap::new();
        for m in learn_map(notes, &classes, MAP_WINDOW) {
            if let Some(class) = m.class {
                let e = best.entry(class).or_insert((0, m.pitch));
                if m.notes > e.0 {
                    *e = (m.notes, m.pitch);
                }
            }
        }
        best.into_iter().map(|(class, (_, pitch))| (pitch, class)).collect()
    } else {
        map.iter().map(|(class, pitch)| (*pitch, class.clone())).collect()
    };
    notes
        .iter()
        .filter(|n| n.time >= span.0 - LEAD_IN - 0.1 && n.time < span.1 + 0.1)
        .filter_map(|n| {
            by_pitch.get(&n.pitch).map(|class| Note {
                time: n.time,
                class: class.clone(),
                velocity: n.velocity,
            })
        })
        .collect()
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

/// `(bar, beat, fraction)` as the owner writes it: `118.4.25`.
#[must_use]
pub fn bar_beat((bar, beat, frac): (i32, i32, f64)) -> String {
    let hundredths = (frac * 100.0).round() as i32;
    let (beat, hundredths) = if hundredths >= 100 { (beat + 1, 0) } else { (beat, hundredths) };
    format!("{bar}.{beat}.{hundredths:02}")
}

/// The plan as an apply takes it.
#[must_use]
pub fn apply_shape(plan: &Plan) -> Json {
    json!({
        "targets": plan.targets,
        "remove": plan.remove,
        "delete": plan.delete,
        "rides": plan.rides,
    })
}

/// A reason's kind, its id or grid left out: `rides`, `fill-grid`, …
#[must_use]
pub const fn kind(reason: &Reason) -> &'static str {
    match reason {
        Reason::Midi => "midi",
        Reason::Grid => "grid",
        Reason::DoubleRun => "double-run",
        Reason::Rides(_) => "rides",
        Reason::Grace(_) => "flam-grace",
        Reason::FillGrid(_) => "fill-grid",
        Reason::Kept => "kept",
        Reason::FalseDouble => "false-double",
        Reason::SeamDouble => "seam-double",
    }
}

/// The answer, compact: well under the MCP's 100 KB for a whole song (the
/// per-event columns and the apply shape only when asked).
#[must_use]
pub fn compact(plan: &Plan, request: &PlanRequest, at: &dyn Fn(f64) -> String, targets: bool, detail: bool) -> Json {
    let mut reasons: BTreeMap<&str, u32> = BTreeMap::new();
    for h in &plan.hits {
        *reasons.entry(kind(&h.reason)).or_default() += 1;
    }
    let doubts: Vec<Json> = plan
        .doubts
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "class": d.class,
                "at": at(d.time),
                "candidates": [round(d.candidates[0], 6), round(d.candidates[1], 6)],
                "to": [at(d.candidates[0]), at(d.candidates[1])],
                "why": d.why,
            })
        })
        .collect();
    let mut by_bar: BTreeMap<i32, [Option<f64>; 2]> = BTreeMap::new();
    for l in &plan.leans {
        by_bar.entry(l.bar).or_default()[usize::from(l.half.min(1))] = Some(l.lean);
    }
    let lo = request.hits.iter().map(|h| h.time).fold(f64::INFINITY, f64::min);
    let hi = request.hits.iter().map(|h| h.time).fold(f64::NEG_INFINITY, f64::max);
    let in_span = |bar: i32| {
        request
            .bars
            .iter()
            .any(|b| b.bar == bar && (request.hits.is_empty() || (b.at <= hi && b.at + f64::from(b.beats) * b.beat >= lo)))
    };
    let leans: Vec<Json> = by_bar
        .iter()
        .filter(|(b, _)| in_span(**b))
        .map(|(b, [l0, l1])| json!([b, l0.map(|l| (l * 1000.0).round()), l1.map(|l| (l * 1000.0).round())]))
        .collect();
    let mut out = json!({
        "hits": plan.hits.len(),
        "targets": plan.targets.len(),
        "rides": plan.rides.len(),
        "remove": plan.remove,
        "delete": plan.delete,
        "reasons": reasons,
        "doubts": doubts,
        "leans": leans,
    });
    if targets {
        let mut shape = apply_shape(plan);
        if let Some(t) = shape.get_mut("targets").and_then(Json::as_object_mut) {
            for v in t.values_mut() {
                if let Some(x) = v.as_f64() {
                    *v = json!(round(x, 6));
                }
            }
        }
        out["apply"] = shape;
    }
    if detail {
        out["rows"] = json!({
            "id": plan.hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            "target": plan.hits.iter().map(|h| round(h.target, 6)).collect::<Vec<_>>(),
            "reason": plan.hits.iter().map(|h| h.reason.to_string()).collect::<Vec<_>>(),
            "confidence": plan.hits.iter().map(|h| round(h.confidence, 2)).collect::<Vec<_>>(),
        });
    }
    out
}

#[cfg(test)]
mod tests;
