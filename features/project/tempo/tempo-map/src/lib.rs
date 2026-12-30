//! The tempo map: where the tempo and the time signature change, and how
//! seconds become beats and bars. Values and pure functions, so the engine,
//! the ruler, an importer and every test count bars the same way.
//!
//! - [`TempoMap`]: the song's tempo and meter, and its [`TempoPoint`]s in
//!   time order. Before the first point the map's own tempo and meter hold.
//! - [`TempoAction`]: everything anyone can do to it, and
//!   [`TempoMap::apply`]: what each does, and when it's refused.
//! - [`TempoMap::beats_at`], [`TempoMap::seconds_at`],
//!   [`TempoMap::bar_at`], [`TempoMap::seconds_at_bar`]: the conversions,
//!   ported from the old engine's `TempoMapEngine`
//!   (`daw-proto/src/tempo_map/engine.rs` at `6985ad98f`, carried until
//!   now by the `rpp` crate's facade, which now uses this one).
//!
//! Points sit at times in seconds, as REAPER's do: changing an earlier
//! tempo leaves a later point at its time (it lands on another beat).
//! Beats are quarter notes; a bar holds `numerator × 4 / denominator` of them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod laid_out;
mod maths;

use alloc::vec::Vec;
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Beats, Seconds};

pub use laid_out::Stretch;

/// The slowest tempo a point may have, in quarter notes a minute: REAPER's.
pub const MIN_BPM: f64 = 1.0;
/// The fastest: REAPER's.
pub const MAX_BPM: f64 = 960.0;
/// Two points closer than this, in seconds, are at the same time (the old
/// engine's `SAME_TIME_SECONDS` and the facade's `EPSILON`).
pub const SAME_TIME: f64 = 1e-9;

/// A meter: `numerator` beats of a `denominator` note to the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct TimeSignature {
    pub numerator: u32,
    pub denominator: u32,
}

impl TimeSignature {
    pub const COMMON: TimeSignature = TimeSignature::new(4, 4);

    pub const fn new(numerator: u32, denominator: u32) -> TimeSignature {
        TimeSignature { numerator, denominator }
    }

    /// Quarter notes in one of its beats: 1 for 4/4, ½ for 6/8.
    pub fn beat_length(self) -> f64 {
        4.0 / f64::from(self.denominator.max(1))
    }

    /// Quarter notes in one bar: 4 for 4/4, 3 for 6/8.
    pub fn bar_length(self) -> f64 {
        f64::from(self.numerator.max(1)) * self.beat_length()
    }

    /// Neither part may be zero (`TimeSignature::try_new` in the old
    /// facade), and REAPER stores both in 16 bits (`65536 × den + num`).
    fn is_valid(self) -> bool {
        (1..=u16::MAX as u32).contains(&self.numerator) && (1..=u16::MAX as u32).contains(&self.denominator)
    }
}

impl Default for TimeSignature {
    fn default() -> TimeSignature {
        TimeSignature::COMMON
    }
}

/// How the tempo goes from one point to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TempoShape {
    /// The point's tempo holds until the next point: a step.
    #[default]
    Hold,
    /// The tempo goes in a straight line to the next point's.
    Linear,
    /// A curve bent by the point's `tension`: REAPER's bezier, approximated
    /// as the old engine did.
    Bezier,
}

impl TempoShape {
    /// REAPER's `PT` shape number: 0 linear, 1 square, 5 bezier; none is
    /// square, anything else linear (`TempoShape::from_reaper_shape`).
    pub fn from_reaper(shape: Option<i32>) -> TempoShape {
        match shape {
            Some(0) => TempoShape::Linear,
            Some(5) => TempoShape::Bezier,
            Some(1) | None => TempoShape::Hold,
            Some(_) => TempoShape::Linear,
        }
    }

    /// Back to REAPER's number.
    pub fn to_reaper(self) -> i32 {
        match self {
            TempoShape::Linear => 0,
            TempoShape::Hold => 1,
            TempoShape::Bezier => 5,
        }
    }
}

/// A place where the tempo, and perhaps the meter, changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TempoPoint {
    /// Where, in seconds from the start.
    pub at: f64,
    /// The tempo from here, in quarter notes a minute.
    pub bpm: f64,
    /// The meter from here, when it changes here. A meter change starts a bar.
    #[serde(default)]
    pub signature: Option<TimeSignature>,
    /// How the tempo goes from here to the next point.
    #[serde(default)]
    pub shape: TempoShape,
    /// For a bezier: −1 to 1, how it bends. Straight at 0.
    #[serde(default)]
    pub tension: f64,
}

impl TempoPoint {
    /// A step to `bpm` at `at` seconds, the meter unchanged.
    pub fn new(at: f64, bpm: f64) -> TempoPoint {
        TempoPoint {
            at,
            bpm,
            signature: None,
            shape: TempoShape::Hold,
            tension: 0.0,
        }
    }

    fn check(&self) -> Result<(), TempoError> {
        if !(self.at >= 0.0 && self.at.is_finite()) {
            return Err(TempoError::BeforeTheStart { at: self.at });
        }
        check_bpm(self.bpm)?;
        if let Some(signature) = self.signature {
            check_signature(signature)?;
        }
        if !(-1.0..=1.0).contains(&self.tension) {
            return Err(TempoError::TensionOutOfRange { tension: self.tension });
        }
        Ok(())
    }
}

fn check_bpm(bpm: f64) -> Result<(), TempoError> {
    if (MIN_BPM..=MAX_BPM).contains(&bpm) {
        Ok(())
    } else {
        Err(TempoError::TempoOutOfRange { bpm })
    }
}

fn check_signature(signature: TimeSignature) -> Result<(), TempoError> {
    if signature.is_valid() {
        Ok(())
    } else {
        Err(TempoError::BadSignature { signature })
    }
}

/// A place in bars: REAPER's `measure.beat.fraction`, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BarPosition {
    /// The bar, from 1.
    pub bar: i32,
    /// The beat in the bar, from 1, in the meter's own beats (eighths in 6/8).
    pub beat: i32,
    /// How far through that beat, 0 to 1.
    pub fraction: f64,
}

impl BarPosition {
    /// `ticks` into bar `bar`, whose beat is `beat` ticks long.
    #[must_use]
    pub fn in_bar(bar: i32, ticks: u32, beat: u32) -> Self {
        let beat = beat.max(1);
        Self {
            bar,
            beat: i32::try_from(ticks / beat).unwrap_or(i32::MAX - 1) + 1,
            fraction: f64::from(ticks % beat) / f64::from(beat),
        }
    }

    /// Its hundredths of a beat, 0 to 99, rounded down.
    #[must_use]
    pub fn hundredths(&self) -> u32 {
        // A fraction meant as 0.29 is a hair under it in binary.
        (self.fraction * 100.0 + 1e-6).clamp(0.0, 99.0) as u32
    }
}

/// `4.2.25`: the bar, the beat, and hundredths of that beat, rounded down.
/// The one way Session and Keyflow write a position.
impl fmt::Display for BarPosition {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}.{}.{:02}", self.bar, self.beat, self.hundredths())
    }
}

/// A point held across edits of a live map. Loaded points start with the
/// bits of their (unique, non-negative) time. New points get a separate
/// sequence so deleting and replacing a point cannot retarget a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempoPointId(u64);

/// The song's tempo and meter, and every change of them. Read from JSON
/// through [`TempoMap::from_points`], so it's always in order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Description")]
pub struct TempoMap {
    /// The tempo before the first point, in quarter notes a minute.
    pub bpm: f64,
    /// The meter before the first point that sets one.
    pub signature: TimeSignature,
    /// In time order, no two at the same time.
    #[serde(default)]
    points: Vec<TempoPoint>,
    #[serde(skip)]
    ids: Vec<TempoPointId>,
    #[serde(skip)]
    serial: u64,
}

// Gesture identity is local to this map, outside the song format.
impl PartialEq for TempoMap {
    fn eq(&self, other: &Self) -> bool {
        self.bpm == other.bpm && self.signature == other.signature && self.points == other.points
    }
}

/// A tempo map as JSON, before it's put in order.
#[derive(Deserialize, JsonSchema)]
struct Description {
    bpm: f64,
    signature: TimeSignature,
    #[serde(default)]
    points: Vec<TempoPoint>,
}

impl From<Description> for TempoMap {
    fn from(description: Description) -> TempoMap {
        TempoMap::from_points(description.bpm, description.signature, description.points)
    }
}

impl Default for TempoMap {
    /// 120 in 4/4, with no changes: what a new song starts with.
    fn default() -> TempoMap {
        TempoMap::constant(120.0, TimeSignature::COMMON)
    }
}

impl TempoMap {
    /// One tempo and one meter throughout.
    pub fn constant(bpm: f64, signature: TimeSignature) -> TempoMap {
        TempoMap {
            bpm,
            signature,
            points: Vec::new(),
            ids: Vec::new(),
            serial: 0,
        }
    }

    /// The map to play from whatever a merged document or an importer
    /// holds: points sorted by time, and of two at one time the later in
    /// the list kept (a step written as the tempo left and the tempo taken:
    /// `build_dynamic_from_time_bpm` in the old transport engine). Tempos
    /// out of range are brought into it, a point before the start goes to
    /// the start, and a bad meter or tension is dropped. Nothing is refused.
    pub fn from_points(bpm: f64, signature: TimeSignature, points: impl IntoIterator<Item = TempoPoint>) -> TempoMap {
        let tidy_bpm = |bpm: f64| if bpm.is_nan() { 120.0 } else { bpm.clamp(MIN_BPM, MAX_BPM) };
        let mut kept: Vec<TempoPoint> = Vec::new();
        for mut point in points {
            if !point.at.is_finite() {
                continue;
            }
            point.at = point.at.max(0.0);
            point.bpm = tidy_bpm(point.bpm);
            point.signature = point.signature.filter(|signature| signature.is_valid());
            if !(-1.0..=1.0).contains(&point.tension) {
                point.tension = 0.0;
            }
            kept.push(point);
        }
        // Stable, so of points at one time the list's order is kept.
        kept.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut points: Vec<TempoPoint> = Vec::with_capacity(kept.len());
        for point in kept {
            match points.last_mut() {
                Some(last) if point.at - last.at < SAME_TIME => *last = point,
                _ => points.push(point),
            }
        }
        TempoMap {
            bpm: tidy_bpm(bpm),
            signature: if signature.is_valid() { signature } else { TimeSignature::COMMON },
            ids: points.iter().map(|point| TempoPointId(point.at.abs().to_bits())).collect(),
            serial: 0,
            points,
        }
    }

    /// The changes, in time order.
    pub fn points(&self) -> &[TempoPoint] {
        &self.points
    }

    fn index_at(&self, at: f64) -> Option<usize> {
        let i = self.points.partition_point(|point| at - point.at >= SAME_TIME);
        self.points.get(i).filter(|point| (point.at - at).abs() < SAME_TIME).map(|_| i)
    }

    fn point_mut(&mut self, index: u32) -> Result<&mut TempoPoint, TempoError> {
        self.points.get_mut(index as usize).ok_or(TempoError::NoSuchPoint { index })
    }

    /// The handle to keep while an edit is in progress.
    pub fn point_id(&self, index: usize) -> Option<TempoPointId> {
        self.ids.get(index).copied()
    }

    /// Resolve the handle on release. A deleted point has no index.
    pub fn point_index(&self, id: TempoPointId) -> Option<usize> {
        self.ids.iter().position(|other| *other == id)
    }

    fn insert(&mut self, point: TempoPoint) {
        self.serial += 1;
        self.insert_as(point, TempoPointId((1 << 63) | self.serial));
    }

    fn insert_as(&mut self, point: TempoPoint, id: TempoPointId) {
        let at = self.points.partition_point(|other| other.at < point.at);
        self.points.insert(at, point);
        self.ids.insert(at, id);
    }

    /// The map after `action`, or why it's refused.
    pub fn apply(&self, action: &TempoAction) -> Result<TempoMap, TempoError> {
        let mut next = self.clone();
        match action {
            TempoAction::SetTempoAt { at, bpm } => {
                TempoPoint::new(*at, *bpm).check()?;
                match self.index_at(*at) {
                    Some(index) => next.points[index].bpm = *bpm,
                    None if *at < SAME_TIME => next.bpm = *bpm,
                    None => next.insert(TempoPoint::new(*at, *bpm)),
                }
            }
            TempoAction::AddTempoPoint { point } => {
                point.check()?;
                if self.index_at(point.at).is_some() {
                    return Err(TempoError::PointExists { at: point.at });
                }
                next.insert(*point);
            }
            TempoAction::RemoveTempoPoint { index } => {
                next.point_mut(*index)?;
                next.points.remove(*index as usize);
                next.ids.remove(*index as usize);
            }
            TempoAction::MoveTempoPoint { index, at } => {
                let mut point = *next.point_mut(*index)?;
                point.at = *at;
                point.check()?;
                if self.index_at(*at).is_some_and(|other| other != *index as usize) {
                    return Err(TempoError::PointExists { at: *at });
                }
                next.points.remove(*index as usize);
                let id = next.ids.remove(*index as usize);
                next.insert_as(point, id);
            }
            TempoAction::SetPointTempo { index, bpm } => {
                check_bpm(*bpm)?;
                next.point_mut(*index)?.bpm = *bpm;
            }
            TempoAction::SetPointSignature { index, signature } => {
                if let Some(signature) = signature {
                    check_signature(*signature)?;
                }
                next.point_mut(*index)?.signature = *signature;
            }
            TempoAction::SetPointShape { index, shape, tension } => {
                let point = next.point_mut(*index)?;
                point.shape = *shape;
                point.tension = *tension;
                point.check()?;
            }
            TempoAction::SetSongTempo { bpm } => {
                check_bpm(*bpm)?;
                next.bpm = *bpm;
            }
            TempoAction::SetSongSignature { signature } => {
                check_signature(*signature)?;
                next.signature = *signature;
            }
            TempoAction::ReplaceTempoMap { bpm, signature, points } => {
                check_bpm(*bpm)?;
                check_signature(*signature)?;
                for point in points {
                    point.check()?;
                }
                for pair in points.windows(2) {
                    if (pair[1].at - pair[0].at).abs() < SAME_TIME {
                        return Err(TempoError::PointExists { at: pair[1].at });
                    }
                }
                next = TempoMap::from_points(*bpm, *signature, points.iter().copied());
                next.serial = self.serial;
                for (point, id) in next.points.iter().zip(&mut next.ids) {
                    if let Some(i) = self.index_at(point.at) {
                        *id = self.ids[i];
                    } else {
                        next.serial += 1;
                        *id = TempoPointId((1 << 63) | next.serial);
                    }
                }
            }
        }
        Ok(next)
    }
}

// ── the conversions, ported from `TempoMapEngine` ───────────────────────

impl TempoMap {
    /// The tempo at `at`, in quarter notes a minute: along a ramp, where
    /// the ramp has got to. (The old engine's `tempo_at` gave the last
    /// point's tempo even inside a ramp; the ruler and the click want the
    /// tempo that's playing.)
    pub fn tempo_at(&self, at: Seconds) -> f64 {
        let seconds = at.0;
        let after = self.points.partition_point(|point| point.at <= seconds);
        let Some(start) = after.checked_sub(1).map(|n| &self.points[n]) else {
            return self.bpm;
        };
        let Some(end) = self.points.get(after) else { return start.bpm };
        let span = end.at - start.at;
        if span <= SAME_TIME {
            return start.bpm;
        }
        let u = ((seconds - start.at) / span).clamp(0.0, 1.0);
        match start.shape {
            TempoShape::Hold => start.bpm,
            TempoShape::Linear => start.bpm + (end.bpm - start.bpm) * u,
            TempoShape::Bezier => start.bpm + (end.bpm - start.bpm) * bezier_bias(u, start.tension),
        }
    }

    /// The meter at `at`.
    pub fn signature_at(&self, at: Seconds) -> TimeSignature {
        self.points
            .iter()
            .filter(|point| point.at <= at.0)
            .filter_map(|point| point.signature)
            .next_back()
            .unwrap_or(self.signature)
    }

    /// How many quarter notes have passed at `at`: the tempo integrated
    /// over time. 0 at and before the start.
    pub fn beats_at(&self, at: Seconds) -> Beats {
        let seconds = at.0;
        if seconds <= 0.0 {
            return Beats(0.0);
        }
        let Some(first) = self.points.first() else {
            return Beats(seconds * self.bpm / 60.0);
        };
        if seconds <= first.at {
            return Beats(seconds * self.bpm / 60.0);
        }
        let mut total = first.at * self.bpm / 60.0;
        for (n, start) in self.points.iter().enumerate() {
            let next = self.points.get(n + 1);
            let to = next.map_or(seconds, |next| next.at).min(seconds);
            if to <= start.at {
                continue;
            }
            total += match next {
                Some(end) => integrate(start, end, start.at, to),
                None => hold(start.bpm, start.at, to),
            };
            if seconds <= to + SAME_TIME {
                break;
            }
        }
        Beats(total)
    }

    /// Where `beats` quarter notes have passed, in seconds: the inverse of
    /// [`beats_at`](Self::beats_at). A ramp is solved by halving, 64 times.
    pub fn seconds_at(&self, beats: Beats) -> Seconds {
        let target = beats.0;
        if target <= 0.0 {
            return Seconds(0.0);
        }
        let Some(first) = self.points.first() else {
            return Seconds(target * 60.0 / self.bpm);
        };
        let before_first = first.at * self.bpm / 60.0;
        if target <= before_first + SAME_TIME {
            return Seconds(target * 60.0 / self.bpm);
        }
        let mut elapsed = before_first;
        for (n, start) in self.points.iter().enumerate() {
            let Some(end) = self.points.get(n + 1) else {
                return Seconds(start.at + (target - elapsed).max(0.0) * 60.0 / start.bpm);
            };
            if end.at <= start.at {
                continue;
            }
            let segment = integrate(start, end, start.at, end.at);
            if target <= elapsed + segment + SAME_TIME {
                return Seconds(solve(start, end, target - elapsed));
            }
            elapsed += segment;
        }
        let last = self.points.last().expect("the map has a point");
        Seconds(last.at + (target - elapsed).max(0.0) * 60.0 / last.bpm)
    }

    /// Where `at` is in bars and beats (`time_to_musical`).
    pub fn bar_at(&self, at: Seconds) -> BarPosition {
        self.bar_at_beats(self.beats_at(at))
    }

    /// Where `bar` is in seconds (`musical_to_time`).
    pub fn seconds_at_bar(&self, bar: BarPosition) -> Seconds {
        self.seconds_at(self.beats_at_bar(bar))
    }

    /// Where `beats` quarter notes is in bars (`quarter_notes_to_musical`).
    /// A meter change starts a new bar, even part-way through one. Exactly
    /// on such a change it's the new bar's first beat (the old engine said
    /// the last beat of the bar cut short, which [`beats_at_bar`]
    /// (Self::beats_at_bar) didn't agree with).
    pub fn bar_at_beats(&self, beats: Beats) -> BarPosition {
        let target = beats.0;
        if target <= 0.0 {
            return BarPosition {
                bar: 1,
                beat: 1,
                fraction: 0.0,
            };
        }
        let mut cursor = Cursor::new(self.signature);
        let mut previous = 0.0;
        let mut done = None;
        self.for_each_meter_change(|change, signature| {
            if change <= previous + SAME_TIME {
                cursor.change_meter(signature);
                return true;
            }
            cursor.advance(target.min(change) - previous);
            if target < change - SAME_TIME {
                done = Some(cursor.position());
                return false;
            }
            previous = change;
            cursor.change_meter(signature);
            true
        });
        if let Some(pos) = done {
            return pos;
        }
        cursor.advance(target - previous);
        cursor.position()
    }

    /// Where `bar` is in quarter notes (`musical_to_quarter_notes`).
    pub fn beats_at_bar(&self, bar: BarPosition) -> Beats {
        let target_bar = (bar.bar - 1).max(0);
        let target_beats = f64::from((bar.beat - 1).max(0)) + bar.fraction.max(0.0);
        let mut cursor = Cursor::new(self.signature);
        let mut previous = 0.0;
        let from_cursor =
            |cursor: &Cursor| f64::from(target_bar - cursor.bar) * cursor.bar_length + target_beats * cursor.beat_length - cursor.offset;
        let mut done = None;
        self.for_each_meter_change(|change, signature| {
            let offset = target_beats * cursor.beat_length;
            if target_bar < cursor.bar || (target_bar == cursor.bar && offset <= cursor.offset) {
                done = Some(Beats(previous));
                return false;
            }
            let segment = (change - previous).max(0.0);
            let wanted = from_cursor(&cursor);
            if wanted <= segment + SAME_TIME {
                done = Some(Beats(previous + wanted.max(0.0)));
                return false;
            }
            cursor.advance(segment);
            previous = change;
            cursor.change_meter(signature);
            true
        });
        if let Some(beats) = done {
            return beats;
        }
        Beats(previous + from_cursor(&cursor).max(0.0))
    }

    /// Visit each meter change in quarter notes without allocating; two at one
    /// place coalesce to the last. Stops early when `f` returns `false`.
    fn for_each_meter_change(&self, mut f: impl FnMut(f64, TimeSignature) -> bool) {
        let mut pending: Option<(f64, TimeSignature)> = None;
        for point in &self.points {
            let Some(signature) = point.signature else { continue };
            let at = self.beats_at(Seconds(point.at)).0;
            match &mut pending {
                Some((last, kept)) if (at - *last).abs() <= SAME_TIME => *kept = signature,
                Some((last, kept)) => {
                    let prev = (*last, *kept);
                    pending = Some((at, signature));
                    if !f(prev.0, prev.1) {
                        return;
                    }
                }
                None => pending = Some((at, signature)),
            }
        }
        if let Some((at, signature)) = pending {
            let _ = f(at, signature);
        }
    }
}

/// Quarter notes at a steady `bpm` from `from` to `to` seconds.
fn hold(bpm: f64, from: f64, to: f64) -> f64 {
    if to <= from { 0.0 } else { (to - from) * bpm / 60.0 }
}

/// Quarter notes between two points' times `from` and `to`, by the first's shape.
fn integrate(start: &TempoPoint, end: &TempoPoint, from: f64, to: f64) -> f64 {
    if to <= from {
        return 0.0;
    }
    let span = end.at - start.at;
    if span <= SAME_TIME {
        return hold(start.bpm, from, to);
    }
    let a = (from - start.at).clamp(0.0, span);
    let b = (to - start.at).clamp(0.0, span);
    let rise = end.bpm - start.bpm;
    let tempo_integral = match start.shape {
        TempoShape::Hold => return hold(start.bpm, from, to),
        _ if b <= a => 0.0,
        TempoShape::Linear => start.bpm * (b - a) + 0.5 * rise / span * (b * b - a * a),
        TempoShape::Bezier => {
            let (u, v) = (a / span, b / span);
            span * (start.bpm * (v - u) + rise * (bezier_area(v, start.tension) - bezier_area(u, start.tension)))
        }
    };
    tempo_integral / 60.0
}

/// The time between two points at which `beats` quarter notes have passed
/// since the first: exact for a hold, by halving for a ramp.
fn solve(start: &TempoPoint, end: &TempoPoint, beats: f64) -> f64 {
    if beats <= 0.0 {
        return start.at;
    }
    if start.shape == TempoShape::Hold {
        return start.at + beats * 60.0 / start.bpm;
    }
    let (mut low, mut high) = (start.at, end.at);
    for _ in 0..64 {
        let middle = (low + high) * 0.5;
        if integrate(start, end, start.at, middle) < beats {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) * 0.5
}

/// The bezier's steepness for a tension: the old engine's fit to REAPER.
fn bezier_power(tension: f64) -> f64 {
    let t = tension.clamp(-0.999_999, 0.999_999).abs();
    maths::powf((1.0 + t) / (1.0 - t), 0.85).clamp(1.0, 12.0)
}

/// How far a bezier ramp has got, 0 to 1, `u` of the way along it.
fn bezier_bias(u: f64, tension: f64) -> f64 {
    let a = bezier_power(tension);
    if tension >= 0.0 {
        maths::powf(u, a)
    } else {
        1.0 - maths::powf(1.0 - u, a)
    }
}

/// The area under [`bezier_bias`] from 0 to `u` (`bezier_shape_antiderivative`).
fn bezier_area(u: f64, tension: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    let a = bezier_power(tension);
    if tension >= 0.0 {
        maths::powf(u, a + 1.0) / (a + 1.0)
    } else {
        u + maths::powf(1.0 - u, a + 1.0) / (a + 1.0)
    }
}

/// Counting bars through meter changes (`MusicalCursor`).
#[derive(Clone, Copy)]
struct Cursor {
    /// Whole bars passed, from 0.
    bar: i32,
    /// Quarter notes into the bar.
    offset: f64,
    bar_length: f64,
    beat_length: f64,
}

impl Cursor {
    fn new(signature: TimeSignature) -> Cursor {
        Cursor {
            bar: 0,
            offset: 0.0,
            bar_length: signature.bar_length(),
            beat_length: signature.beat_length(),
        }
    }

    fn advance(&mut self, beats: f64) {
        if beats <= 0.0 {
            return;
        }
        let total = self.offset + beats;
        let bars = maths::floor(total / self.bar_length);
        self.bar += bars as i32;
        self.offset = total - bars * self.bar_length;
        if (self.bar_length - self.offset).abs() < SAME_TIME {
            self.bar += 1;
            self.offset = 0.0;
        }
    }

    fn change_meter(&mut self, signature: TimeSignature) {
        if self.offset > SAME_TIME {
            self.bar += 1;
            self.offset = 0.0;
        }
        self.bar_length = signature.bar_length();
        self.beat_length = signature.beat_length();
    }

    fn position(self) -> BarPosition {
        let beats = self.offset / self.beat_length;
        let whole = maths::floor(beats);
        BarPosition {
            bar: self.bar + 1,
            beat: whole as i32 + 1,
            fraction: beats - whole,
        }
    }
}

/// Everything anyone can do to the tempo map. As JSON an action is
/// `{"action": "set_tempo_at", "at": 12.5, "bpm": 96}`.
///
/// Covers the old `TEMPO_SET` (set_tempo_at), `TEMPO_MAP_SET`
/// (replace_tempo_map), `ARRANGE_TEMPO`'s edits (add, move, remove a
/// point, set its tempo or meter) and the TempoMap service's setters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TempoAction {
    /// Set the tempo at `at` seconds: the point there changes, or at the
    /// start the song's own tempo does, or a step is added there.
    SetTempoAt { at: f64, bpm: f64 },
    /// Add a tempo change. There mustn't be one at that time already.
    AddTempoPoint { point: TempoPoint },
    /// Take away the `index`th change (from 0, in time order).
    RemoveTempoPoint { index: u32 },
    /// Move the `index`th change to `at` seconds. Its index may change.
    MoveTempoPoint { index: u32, at: f64 },
    /// Set the `index`th change's tempo.
    SetPointTempo { index: u32, bpm: f64 },
    /// Set or clear the meter the `index`th change starts.
    SetPointSignature {
        index: u32,
        #[serde(default)]
        signature: Option<TimeSignature>,
    },
    /// Set how the tempo goes from the `index`th change to the next.
    SetPointShape {
        index: u32,
        shape: TempoShape,
        #[serde(default)]
        tension: f64,
    },
    /// Set the song's own tempo: what holds before the first change.
    SetSongTempo { bpm: f64 },
    /// Set the song's own meter.
    SetSongSignature { signature: TimeSignature },
    /// Replace the whole map: the song's tempo and meter, and every change.
    ReplaceTempoMap {
        bpm: f64,
        signature: TimeSignature,
        #[serde(default)]
        points: Vec<TempoPoint>,
    },
}

/// Why a tempo action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TempoError {
    #[error("a tempo of {bpm} is outside {MIN_BPM} to {MAX_BPM} bpm")]
    TempoOutOfRange { bpm: f64 },
    #[error("{}/{} isn't a meter: neither part can be 0", signature.numerator, signature.denominator)]
    BadSignature { signature: TimeSignature },
    #[error("{at} s is before the start of the song")]
    BeforeTheStart { at: f64 },
    #[error("there's no tempo change number {index}")]
    NoSuchPoint { index: u32 },
    #[error("there's already a tempo change at {at} s")]
    PointExists { at: f64 },
    #[error("a tension of {tension} is outside −1 to 1")]
    TensionOutOfRange { tension: f64 },
}

/// The JSON Schema of [`TempoAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TempoAction)
}

#[cfg(test)]
mod tests;
