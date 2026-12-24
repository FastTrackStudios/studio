//! The reads an agent edits from: compact, complete, and under an MCP
//! answer's cap (about 100 KB). Old `engine-edit/src/edit_reads.rs` at
//! `6985ad98f`, its pure part, with its tests.
//!
//! - The event list (old `HITS_LIST`): `playing`, `bars`, each event's
//!   `take`, and `compact` — one header and a row per event.
//! - Bars (old `DRUMS_BARS`): which bar holds a time.
//! - Slices (old `SLICES_LIST`): a slice's speed, flagged when drawn out or
//!   squeezed.
//! - A quantize's detail ([`SpanDetail`]): every move, the events held and
//!   why, and the zones that held them.
//! - The zones (old `ZONES_LIST`): the protect zones apart from the fills.

use editing::request::EventFilter;
use editing::{Flag, Heard, Origin, Zone, ZoneId, ZoneKind, ZoneOrigin};
use serde::Serialize;
use serde_json::{Value, json};

// ── the event list ────────────────────────────────────────────────────

/// One event as a list says it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EventRow {
    pub id: String,
    pub class: String,
    /// The take it was played in: its pass (`260907_1321-01`).
    pub take: String,
    /// When it was played, project seconds, as recorded.
    pub time: f64,
    /// Where the song plays it now; none when no slice plays it.
    pub now: Option<f64>,
    /// Bar and beat where it plays now (as recorded when it plays nowhere).
    pub bar: i32,
    pub beat: f64,
    pub peak_db: f64,
    pub confidence: f64,
    /// `both`, `key` (old `trigger`) or `signal` (old `mic`); empty for a
    /// hand-placed one.
    pub heard: String,
    /// `ghost`, `pair` (old `flam`), `bleed`, `unsure`, `false-double`.
    pub flags: Vec<String>,
    /// `auto`, `manual` or `approved`.
    pub origin: String,
    pub note: String,
}

impl EventRow {
    /// Where it plays now, else where it was recorded.
    #[must_use]
    pub fn at(&self) -> f64 {
        self.now.unwrap_or(self.time)
    }
}

/// A page of events, as objects.
#[derive(Serialize)]
struct ListPage {
    total: u32,
    offset: u32,
    hits: Vec<EventRow>,
}

/// The columns of a compact event list.
pub const EVENT_COLS: [&str; 10] = ["id", "class", "take", "time", "now", "bar", "beat", "peak_db", "heard", "flags"];

/// The most events a page holds: objects, rows.
const MOST_OBJECTS: u32 = 500;
const MOST_ROWS: u32 = 2_000;

/// `x` to `places` decimals, for an answer that stays small.
fn round(x: f64, places: i32) -> f64 {
    let k = 10_f64.powi(places);
    (x * k).round() / k
}

/// The words a flag is listed under, old first.
fn flag_words(flag: Flag) -> &'static [&'static str] {
    match flag {
        Flag::Ghost => &["ghost"],
        Flag::Pair => &["pair", "flam"],
        Flag::Bleed => &["bleed"],
        Flag::Unsure => &["unsure"],
        Flag::FalseDouble => &["false-double"],
    }
}

/// The words a source is listed under, old too.
fn heard_words(heard: Heard) -> &'static [&'static str] {
    match heard {
        Heard::Both => &["both"],
        Heard::Key => &["key", "trigger"],
        Heard::Signal => &["signal", "mic"],
        Heard::Unknown => &[""],
    }
}

fn origin_word(origin: Origin) -> &'static str {
    match origin {
        Origin::Auto => "auto",
        Origin::Manual => "manual",
        Origin::Approved => "approved",
    }
}

/// Whether `h` is one `f` asks for.
#[must_use]
pub fn wanted(f: &EventFilter, h: &EventRow) -> bool {
    let (from, to) = f.span.map_or((f64::NEG_INFINITY, f64::INFINITY), |s| (s.from, s.to));
    let bars = f.bars.map(|(a, b)| (a.min(b), a.max(b)));
    h.at() >= from
        && h.at() <= to
        && (f.classes.is_empty() || f.classes.iter().any(|c| c.as_str() == h.class))
        && (!f.playing || h.now.is_some())
        && bars.is_none_or(|(first, last)| h.bar >= first && h.bar <= last)
        && f.take.as_ref().is_none_or(|t| h.take.eq_ignore_ascii_case(t.trim()))
        && f.flag
            .is_none_or(|flag| h.flags.iter().any(|x| flag_words(flag).iter().any(|w| x.eq_ignore_ascii_case(w))))
        && f.origin.is_none_or(|o| h.origin.eq_ignore_ascii_case(origin_word(o)))
        && f.heard
            .is_none_or(|w| heard_words(w).iter().any(|word| h.heard.eq_ignore_ascii_case(word)))
}

/// One event as a compact row, in [`EVENT_COLS`]' order.
#[must_use]
pub fn event_row(h: &EventRow) -> Value {
    json!([
        h.id,
        h.class,
        h.take,
        round(h.time, 4),
        h.now.map(|n| round(n, 4)),
        h.bar,
        round(h.beat, 3),
        round(h.peak_db, 1),
        h.heard,
        h.flags.join(","),
    ])
}

/// The page `f` asks for of `all` (every event, in time order): objects,
/// or with `compact` a header and rows. `next` is the offset of the page
/// after, when there is one.
///
/// # Errors
/// The page would not serialise.
pub fn list_page(f: &EventFilter, all: Vec<EventRow>) -> Result<String, String> {
    let picked: Vec<EventRow> = all.into_iter().filter(|h| wanted(f, h)).collect();
    let total = u32::try_from(picked.len()).unwrap_or(u32::MAX);
    let offset = f.offset;
    let limit = if f.compact {
        f.limit.unwrap_or(1_000).min(MOST_ROWS)
    } else {
        f.limit.unwrap_or(100).min(MOST_OBJECTS)
    };
    let page = picked
        .into_iter()
        .skip(usize::try_from(offset).unwrap_or(usize::MAX))
        .take(usize::try_from(limit).unwrap_or(usize::MAX));
    let next = offset.saturating_add(limit).lt(&total).then(|| offset.saturating_add(limit));
    if f.compact {
        let rows: Vec<Value> = page.map(|h| event_row(&h)).collect();
        return Ok(json!({
            "total": total,
            "offset": offset,
            "next": next,
            "cols": EVENT_COLS,
            "rows": rows,
        })
        .to_string());
    }
    serde_json::to_string(&ListPage {
        total,
        offset,
        hits: page.collect(),
    })
    .map_err(|e| e.to_string())
}

// ── bars ──────────────────────────────────────────────────────────────

/// One bar's span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSpan {
    pub bar: i32,
    pub start: f64,
    pub end: f64,
}

/// The bar holding `t` (the bars in order); `None` outside them all.
#[must_use]
pub fn bar_of(bars: &[BarSpan], t: f64) -> Option<usize> {
    let i = bars.partition_point(|b| b.end <= t);
    bars.get(i).filter(|b| t >= b.start).map(|_| i)
}

/// How near a written note an event is that note's, seconds.
pub const NOTE_WINDOW: f64 = 0.06;

// ── slices ────────────────────────────────────────────────────────────

/// A slice slower than this, or faster than [`FASTEST`], is flagged.
pub const SLOWEST: f64 = 0.8;
pub const FASTEST: f64 = 1.25;

/// A point where a slice's playback meets its recording: `position` in
/// the slice's playback time, `source_position` in the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub position: f64,
    pub source_position: f64,
}

/// One slice's speed: its rate, and through its markers the slowest and
/// fastest of its stretches. (A drawn piece is two items now, each with
/// its own rate; markers are what an imported item may still carry.)
#[must_use]
pub fn speeds(play_rate: f64, markers: &[Marker]) -> (f64, f64, f64) {
    let rate = if play_rate > 0.0 { play_rate } else { 1.0 };
    let (mut lo, mut hi) = (rate, rate);
    for w in markers.windows(2) {
        let (Some(a), Some(b)) = (w.first(), w.get(1)) else {
            continue;
        };
        let dt = b.position - a.position;
        if dt <= 1e-9 {
            continue;
        }
        let r = (b.source_position - a.source_position) / dt;
        lo = lo.min(r);
        hi = hi.max(r);
    }
    (rate, lo, hi)
}

/// `slow`, `fast`, or nothing: how a slice's speeds read.
#[must_use]
pub fn speed_flag((_, lo, hi): (f64, f64, f64)) -> &'static str {
    if lo < SLOWEST {
        "slow"
    } else if hi > FASTEST {
        "fast"
    } else {
        ""
    }
}

// ── a quantize's detail ───────────────────────────────────────────────

/// A table: a header and a row of numbers each.
#[derive(Default, Debug, Clone, PartialEq, Serialize)]
pub struct Columns {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<f64>>,
}

/// The events held for one reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldGroup {
    pub why: String,
    pub count: u32,
    /// Each held event: `time`, `bar`, `beat` (where it plays).
    pub hits: Columns,
}

/// A zone that held events.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZoneHeld {
    pub id: ZoneId,
    pub kind: String,
    pub start: f64,
    pub end: f64,
    pub note: String,
    pub hits: u32,
}

/// What one span of a quantize moved and held, complete.
#[derive(Default, Debug, Clone, PartialEq, Serialize)]
pub struct SpanDetail {
    /// Every move: `time`, `bar`, `beat`, `to`, `off_ms` (target minus
    /// event), `shift_ms` (how far it moves, strength applied).
    pub moves: Columns,
    pub held: Vec<HeldGroup>,
    pub zones_held: Vec<ZoneHeld>,
}

/// Why a quantize left an event where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Held {
    /// In a protect zone (old `Exception`).
    Protect,
    Fill,
    OutsideFills,
    WrittenFill,
    NoLine,
    NotLocked,
    Tolerance,
    SpanEdge,
}

impl Held {
    #[must_use]
    pub const fn why(self) -> &'static str {
        match self {
            Self::Protect => "protect zone",
            Self::Fill => "fill",
            Self::OutsideFills => "outside the fills (fills: Only)",
            Self::WrittenFill => "written fill: not in the chart",
            Self::NoLine => "no line in reach (window_ms, sure_ms)",
            Self::NotLocked => "not the locked class",
            Self::Tolerance => "within tolerance",
            Self::SpanEdge => "span edge: the next span's",
        }
    }

    /// Whether a zone holds it, so the zone is named.
    #[must_use]
    pub const fn by_zone(self) -> bool {
        matches!(self, Self::Protect | Self::Fill | Self::WrittenFill)
    }
}

/// What was read: the moves (position, time) and the held notes (time, how held).
type Reads<'a> = (&'a [(f64, f64)], &'a [(f64, Held)]);

/// The detail of a span from its decisions: `moves` (`(event, target)`),
/// `held` (`(event, why)`), at `place(t) -> (bar, beat)`, with `strength`;
/// the zones holding a zone-held event named from `zones`.
#[must_use]
pub fn detail((moves, held): Reads<'_>, strength: f64, zones: &[Zone], place: impl Fn(f64) -> (i32, f64)) -> SpanDetail {
    let rows = moves
        .iter()
        .map(|&(h, t)| {
            let (bar, beat) = place(h);
            vec![
                round(h, 4),
                f64::from(bar),
                round(beat, 3),
                round(t, 4),
                round((t - h) * 1e3, 1),
                round((t - h) * strength * 1e3, 1),
            ]
        })
        .collect();
    let mut groups: std::collections::BTreeMap<Held, Vec<Vec<f64>>> = std::collections::BTreeMap::new();
    let mut by_zone: std::collections::BTreeMap<ZoneId, u32> = std::collections::BTreeMap::new();
    for &(h, why) in held {
        let (bar, beat) = place(h);
        groups
            .entry(why)
            .or_default()
            .push(vec![round(h, 4), f64::from(bar), round(beat, 3)]);
        if why.by_zone() {
            let wanted = match why {
                Held::Protect => ZoneKind::Protect,
                _ => ZoneKind::Fill,
            };
            // The innermost zone of that kind holding it.
            if let Some(z) = zones
                .iter()
                .filter(|z| z.kind == wanted && z.origin != ZoneOrigin::Rejected)
                .filter(|z| h >= z.start - 0.1 && h < z.end)
                .min_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start)))
            {
                let n = by_zone.entry(z.id).or_default();
                *n = n.saturating_add(1);
            }
        }
    }
    let cols = |names: &[&str]| names.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>();
    SpanDetail {
        moves: Columns {
            cols: cols(&["time", "bar", "beat", "to", "off_ms", "shift_ms"]),
            rows,
        },
        held: groups
            .into_iter()
            .map(|(why, rows)| HeldGroup {
                why: why.why().to_owned(),
                count: u32::try_from(rows.len()).unwrap_or(u32::MAX),
                hits: Columns {
                    cols: cols(&["time", "bar", "beat"]),
                    rows,
                },
            })
            .collect(),
        zones_held: zones
            .iter()
            .filter_map(|z| {
                by_zone.get(&z.id).map(|n| ZoneHeld {
                    id: z.id,
                    kind: format!("{:?}", z.kind),
                    start: z.start,
                    end: z.end,
                    note: z.note.clone(),
                    hits: *n,
                })
            })
            .collect(),
    }
}

impl SpanDetail {
    /// Counts only: the tables emptied, how many each held kept.
    pub fn brief(&mut self) {
        self.moves.rows.clear();
        for g in &mut self.held {
            g.hits.rows.clear();
        }
    }
}

// ── the zones ─────────────────────────────────────────────────────────

/// The zones: the protect zones that hold, apart from the rest.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZonesOut {
    /// Protect zones (not turned down): every quantize leaves these as
    /// played, whatever is asked of the fills.
    pub exceptions: Vec<Zone>,
    /// The fills, grid zones, and protect zones turned down.
    pub zones: Vec<Zone>,
}

/// `zones` split into the protect zones that hold and the rest.
#[must_use]
pub fn zones_out(zones: Vec<Zone>) -> ZonesOut {
    let (exceptions, zones) = zones
        .into_iter()
        .partition(|z| z.kind == ZoneKind::Protect && z.origin != ZoneOrigin::Rejected);
    ZonesOut { exceptions, zones }
}

#[cfg(test)]
mod tests;
