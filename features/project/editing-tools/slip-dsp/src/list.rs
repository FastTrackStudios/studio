//! Change lists: an edit written down so it can be replayed after the
//! events are found again, and bar.beat addresses.
//!
//! Event ids change with every detection run, so a list names each event by
//! what does not change: its class (`class`; an old list's `piece`), its
//! take (`take`, the id's code after `~`) and where it was recorded
//! (`recorded`, seconds). `to` is where it plays in the edit, `at` the same
//! as bar.beat (for a reader). [`match_list`] matches a list to the events
//! (±2 ms): a detected event the list does not have was a false detection
//! the edit took out, and is removed.
//!
//! Ported from `engine-edit/src/edit_list.rs` at `6985ad98f`, unchanged but
//! for the names; lists are written as [`FORMAT`] and the old
//! `studio.drum-edit/1` still reads ([`read`]).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::solve::Stroke;

/// The list format a list is written as.
pub const FORMAT: &str = "studio.edit-list/1";
/// Every format [`read`] accepts: this one and old Studio's
/// (`edit_list.rs:27`). The `editing` contract's `request::LIST_FORMATS`.
pub const FORMATS: [&str; 2] = ["studio.edit-list/1", "studio.drum-edit/1"];
/// How near its recorded time a detected event matches a list entry, s.
pub const MATCH: f64 = 0.002;
/// What ends an event id and begins its take's code.
pub const TAKE_TAG: char = '~';

/// One event of a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListHit {
    #[serde(alias = "piece")]
    pub class: String,
    /// The event id's take code (after `~`); empty for an id without one.
    pub take: String,
    pub recorded: f64,
    pub to: f64,
    #[serde(default)]
    pub at: String,
}

/// A section, for a reader.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListSection {
    pub name: String,
    pub from: f64,
    pub to: f64,
    #[serde(default)]
    pub bars: Vec<i32>,
}

/// The song's tempo where bar 1 starts, for a reader.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListTempo {
    pub bpm: f64,
    pub meter: String,
    pub bar_1_at: f64,
}

/// A change list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditList {
    pub format: String,
    #[serde(default)]
    pub song: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub made: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub tempo: Option<ListTempo>,
    #[serde(default)]
    pub sections: Vec<ListSection>,
    pub hits: Vec<ListHit>,
}

impl EditList {
    /// As the `editing` contract's change list.
    #[must_use]
    pub fn to_contract(&self) -> editing::request::ChangeList {
        editing::request::ChangeList {
            format: self.format.clone(),
            events: self
                .hits
                .iter()
                .map(|h| editing::request::ListedEvent {
                    class: editing::ClassLabel::new(h.class.clone()),
                    take: h.take.clone(),
                    recorded: h.recorded,
                    to: h.to,
                })
                .collect(),
        }
    }

    /// From the `editing` contract's change list.
    #[must_use]
    pub fn from_contract(list: &editing::request::ChangeList) -> EditList {
        EditList {
            format: list.format.clone(),
            song: String::new(),
            session: String::new(),
            made: String::new(),
            about: String::new(),
            tempo: None,
            sections: Vec::new(),
            hits: list
                .events
                .iter()
                .map(|e| ListHit {
                    class: e.class.0.clone(),
                    take: e.take.clone(),
                    recorded: e.recorded,
                    to: e.to,
                    at: String::new(),
                })
                .collect(),
        }
    }
}

/// Read a list from its JSON (old `edit_list.rs:84`, the file read the
/// caller's).
///
/// # Errors
/// Not JSON of the format, or names another.
pub fn read(bytes: &[u8]) -> Result<EditList, String> {
    let list: EditList = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !FORMATS.contains(&list.format.as_str()) {
        return Err(format!("format {:?}, not {FORMAT}", list.format));
    }
    Ok(list)
}

/// An event id's take code: what follows its `~`.
#[must_use]
pub fn take_of(id: &str) -> &str {
    id.rsplit_once(TAKE_TAG).map_or("", |(_, t)| t)
}

/// What a list matched among the strokes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListMatch {
    /// Event id → where the list has it play.
    pub targets: BTreeMap<String, f64>,
    /// List entries no stroke matched.
    pub unmatched: Vec<ListHit>,
    /// Strokes no entry matched: removed.
    pub removed: Vec<String>,
}

/// Match `list` to `strokes` one to one: each entry to the stroke of its
/// class and take recorded nearest it, within [`MATCH`]; the nearest pairs
/// first, so two close events never swap.
#[must_use]
pub fn match_list(list: &EditList, strokes: &[Stroke]) -> ListMatch {
    // Strokes by (class, take), by recorded time.
    let mut by_key: BTreeMap<(String, &str), Vec<(f64, usize)>> = BTreeMap::new();
    for (k, s) in strokes.iter().enumerate() {
        by_key
            .entry((s.class.to_lowercase(), take_of(&s.id)))
            .or_default()
            .push((s.recorded, k));
    }
    for v in by_key.values_mut() {
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    // Every candidate pair within reach, nearest first.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (e, h) in list.hits.iter().enumerate() {
        let Some(cands) = by_key.get(&(h.class.to_lowercase(), h.take.as_str())) else {
            continue;
        };
        let from = cands.partition_point(|(t, _)| *t < h.recorded - MATCH);
        for (t, k) in cands.iter().skip(from) {
            if *t > h.recorded + MATCH {
                break;
            }
            pairs.push(((t - h.recorded).abs(), e, *k));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut used_e, mut used_k) = (HashSet::new(), HashSet::new());
    let mut out = ListMatch::default();
    for (_, e, k) in pairs {
        if used_e.contains(&e) || used_k.contains(&k) {
            continue;
        }
        used_e.insert(e);
        used_k.insert(k);
        if let (Some(h), Some(s)) = (list.hits.get(e), strokes.get(k)) {
            out.targets.insert(s.id.clone(), h.to);
        }
    }
    out.unmatched = list
        .hits
        .iter()
        .enumerate()
        .filter(|(e, _)| !used_e.contains(e))
        .map(|(_, h)| h.clone())
        .collect();
    out.removed = strokes
        .iter()
        .enumerate()
        .filter(|(k, _)| !used_k.contains(k))
        .map(|(_, s)| s.id.clone())
        .collect();
    out
}

// ── bar.beat ──────────────────────────────────────────────────────────

/// A bar.beat address: bar, beat (from 1) and the fraction of the beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarBeat {
    pub bar: i32,
    pub beat: i32,
    pub fraction: f64,
}

/// `118.4.25` → bar 118, beat 4, a quarter of it; `150.1` → bar 150 beat
/// 1; `8.3.444` → beat 3 and 0.444. The digits after the second dot are
/// a decimal fraction of the beat.
///
/// # Errors
/// Not `bar.beat[.fraction]`, or a beat below 1.
pub fn parse_at(text: &str) -> Result<BarBeat, String> {
    let bad = || format!("{text:?} is not bar.beat[.fraction] (118.4.25)");
    let mut parts = text.trim().splitn(3, '.');
    let bar: i32 = parts.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    let beat: i32 = match parts.next() {
        Some(b) => b.parse().map_err(|_| bad())?,
        None => 1,
    };
    let fraction = match parts.next() {
        Some(f) if !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()) => format!("0.{f}").parse::<f64>().map_err(|_| bad())?,
        Some(_) => return Err(bad()),
        None => 0.0,
    };
    if beat < 1 {
        return Err(bad());
    }
    Ok(BarBeat { bar, beat, fraction })
}

/// `bar`, `beat` and `fraction` written as [`parse_at`] reads them, the
/// fraction to a thousandth: `118.4.25`, `150.1`.
#[must_use]
pub fn format_at(bar: i32, beat: i32, fraction: f64) -> String {
    let thousandths = (fraction * 1_000.0).round();
    if thousandths <= 0.0 || thousandths >= 1_000.0 {
        return format!("{bar}.{beat}");
    }
    // In 1..1000 here: a whole number of thousandths.
    let digits = format!("{:03}", thousandths as u32);
    format!("{bar}.{beat}.{}", digits.trim_end_matches('0'))
}
