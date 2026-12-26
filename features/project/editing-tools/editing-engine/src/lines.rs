//! Where a group's events belong: the lines a quantize sends them to and a
//! judging measures them from. A line of the grid, swung when asked;
//! played where a groove track plays it; or, to the written part, the
//! event's own written note; or, to the section's groove, its slot's line.

use std::collections::BTreeMap;

use editing::{ClassLabel, EditGroup, Event, PlanStep, RequestError, STRAIGHT, Settings, Song, Target, Where};
use media::MediaStoreRef;
use tempo_map::BarPosition;
use time::{Beats, Seconds};
use track::TrackId;

use crate::{audio, cut::Base, pattern::Pattern, written};

/// How far from a grid line a groove track may play it, s, and no further
/// than a third of the way to the next.
const GROOVE_REACH: f64 = 0.045;
/// How a groove track's attacks are heard when it is audio.
const GROOVE_RETRIG: f64 = 0.050;

/// What the lines are read from, loaded once for a request.
#[derive(Default)]
pub struct Lines {
    /// When each groove track plays, by time.
    grooves: BTreeMap<TrackId, Vec<f64>>,
    /// When each class is written, by time.
    written: BTreeMap<ClassLabel, Vec<f64>>,
    /// The planner's answer for the events as recorded.
    pub planned: Option<editing::plan::Plan>,
    /// The sections' own grooves, by whether a slot may be a triplet's.
    patterns: BTreeMap<bool, Pattern>,
}

/// Whether the groove's slots may be on triplets: only where the grid is
/// one or is swung. A straight grid's late player is late, not in triplets.
fn triplets(settings: &Settings) -> bool {
    !settings.grid.is_power_of_two() || settings.swing > STRAIGHT
}

/// The grid step of a whole note's division, in beats (quarter notes).
pub fn step(grid: u32) -> f64 {
    4.0 / f64::from(grid.max(1))
}

/// Where the bar over `beats` starts, and the next one, in beats: a bar cut
/// short by a meter change ends there.
fn bar_over(song: &Song, beats: f64) -> (f64, f64) {
    let bar = song.tempo.bar_at_beats(Beats(beats)).bar;
    let start = |bar| {
        let at = BarPosition {
            bar,
            beat: 1,
            fraction: 0.0,
        };
        song.tempo.beats_at_bar(at).0
    };
    (start(bar), start(bar + 1))
}

/// The bars over `beats` (sorted) that start off the lines, `step` apart, of
/// the bar before: after one of 7/8, or where the meter changes off a beat.
pub(crate) fn counted_anew(song: &Song, step: f64, beats: &[f64]) -> Vec<f64> {
    let (Some(first), Some(last)) = (beats.first(), beats.last()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut start, mut next) = bar_over(song, *first);
    // The last hit may be ahead of the bar it's in.
    while next > start && next <= last + step {
        let steps = (next - start) / step;
        if (steps - steps.round()).abs() > 1e-6 {
            out.push(next);
        }
        (start, next) = bar_over(song, next + 1e-6);
    }
    out
}

/// The line nearest `beats` of a grid whose lines are `step` apart from each
/// bar's start: 7/8 has an eighth less, and the bar after it starts on one.
pub(crate) fn line_in_bar(song: &Song, step: f64, beats: f64) -> f64 {
    let (start, next) = bar_over(song, beats);
    let line = start + ((beats - start) / step).round() * step;
    let nearer = |other: f64| (other - beats).abs() < (line - beats).abs();
    if line > next || (next > start && nearer(next)) {
        next
    } else {
        line
    }
}

/// The grid line nearest `at`, the second of each two put at `swing`
/// percent of the two; with how far the lines are apart there, s.
pub(crate) fn grid_line(song: &Song, grid: u32, swing: f64, at: f64) -> (f64, f64) {
    let step = step(grid);
    let beats = song.tempo.beats_at(Seconds(at)).0;
    let seconds = |beats: f64| song.tempo.seconds_at(Beats(beats)).0;
    let apart = seconds(beats + step) - at;
    // A triplet grid has no pairs to swing.
    if swing <= STRAIGHT || !grid.is_power_of_two() {
        return (seconds(line_in_bar(song, step, beats)), apart);
    }
    let (start, next) = bar_over(song, beats);
    let pair = start + ((beats - start) / (2.0 * step)).floor() * 2.0 * step;
    let line = [pair, pair + 2.0 * step * swing / 100.0, pair + 2.0 * step, next]
        .into_iter()
        .filter(|line| *line <= next.max(start))
        .min_by(|a, b| (a - beats).abs().total_cmp(&(b - beats).abs()))
        .unwrap_or(beats);
    (seconds(line), apart)
}

/// A slot's `line` with the grid's swing: where it is a pair's second (a
/// half to three quarters of the way through, all a swing can say), put
/// where the swing has it.
fn swung(song: &Song, grid: u32, swing: f64, line: f64) -> f64 {
    if swing <= STRAIGHT || !grid.is_power_of_two() {
        return line;
    }
    let pair = 2.0 * step(grid);
    // A hair on: a line on the pair's start is that pair's.
    let beats = song.tempo.beats_at(Seconds(line)).0 + 1e-6;
    let (bar, _) = bar_over(song, beats);
    let start = bar + ((beats - bar) / pair).floor() * pair;
    if (0.5..=0.751).contains(&((beats - start) / pair)) {
        song.tempo.seconds_at(Beats(start + pair * swing / 100.0)).0
    } else {
        line
    }
}

/// The nearest line of `grid` to `at`, unswung.
#[must_use]
pub fn straight(song: &Song, grid: u32, at: f64) -> f64 {
    grid_line(song, grid, STRAIGHT, at).0
}

/// The time in `list` (by time) nearest `at`.
fn nearest(list: &[f64], at: f64) -> Option<f64> {
    let after = list.partition_point(|l| *l < at);
    [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter_map(|i| list.get(i).copied())
        .min_by(|x, y| (x - at).abs().total_cmp(&(y - at).abs()))
}

/// When `track` plays: its notes when it is written, else its attacks.
pub(crate) fn plays(media: &MediaStoreRef, song: &Song, track: TrackId) -> Result<Vec<f64>, RequestError> {
    let notes = written::notes(song, track);
    if !notes.is_empty() {
        let mut times: Vec<f64> = notes.iter().map(|n| n.time).collect();
        times.dedup_by(|a, b| (*a - *b).abs() < 0.002);
        return Ok(times);
    }
    let items = song.heard_items(track);
    let Some(end) = items.iter().map(item::Item::end).max_by(f64::total_cmp) else {
        return Ok(Vec::new());
    };
    let heard = audio::hear(media, &audio::chosen(song, &items), (0.0, end))?;
    let scan = hits_dsp::gate::Scan::of(&heard.samples, heard.rate);
    let attacks = if edit_classes_dsp::kit::is_percussion(&song.tracks, track) {
        // Played over: its soft strokes are the groove as its accents are.
        hits_dsp::bleed::alone(&heard.samples, &scan, 5.0, 0.0)
    } else {
        hits_dsp::bleed::confident(&heard.samples, &scan, 5.0, 0.0).0
    };
    let mut times: Vec<f64> = attacks
        .into_iter()
        .map(|at| heard.time(hits_dsp::attack::attack_start(&heard.samples, heard.rate, at)))
        .collect();
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| *a - *b < GROOVE_RETRIG);
    Ok(times)
}

impl Lines {
    /// What `settings` (a request's, and each of its plan steps') need read.
    ///
    /// # Errors
    ///
    /// A groove track whose media can't be read; no written part where the
    /// target is one.
    pub fn read(media: &MediaStoreRef, song: &Song, group: &EditGroup, base: &Settings, plan: &[PlanStep]) -> Result<Lines, RequestError> {
        let every: Vec<Settings> = plan.iter().map(|s| base.with(&s.settings)).chain([base.clone()]).collect();
        let mut grooves = BTreeMap::new();
        for track in every.iter().filter_map(|s| s.groove) {
            if song.tracks.get(track).is_none() {
                return Err(RequestError::NoSuchTrack { track });
            }
            if let std::collections::btree_map::Entry::Vacant(free) = grooves.entry(track) {
                free.insert(plays(media, song, track)?);
            }
        }
        let written = if every.iter().any(|s| s.target == Target::Reference) {
            written::by_class(song, group)?
        } else {
            BTreeMap::new()
        };
        let planned = if every.iter().any(|s| s.target == Target::Planned) && !group.events.is_empty() {
            // As recorded: the same plan whatever has been edited since.
            let settings = editing::plan::Settings {
                plan_fills: base.fills != editing::Fills::Skip,
                ..Default::default()
            };
            Some(written::plan(song, group, &Where::everywhere(), &settings, Base::Recorded)?.1)
        } else {
            None
        };
        let mut patterns = BTreeMap::new();
        for triplets in every.iter().filter(|s| s.target == Target::Pattern).map(triplets) {
            patterns.entry(triplets).or_insert_with(|| Pattern::read(song, group, triplets));
        }
        Ok(Lines {
            grooves,
            written,
            planned,
            patterns,
        })
    }

    /// The groove `settings` quantize to; none when their target is another.
    #[must_use]
    pub fn pattern(&self, settings: &Settings) -> Option<&Pattern> {
        match settings.target {
            Target::Pattern => self.patterns.get(&triplets(settings)),
            Target::Guided | Target::Reference | Target::Grid | Target::Planned => None,
        }
    }

    /// The line `event` belongs to with `settings` on `grid`; none where
    /// they have none for it (no written note near; it rides another).
    #[must_use]
    pub fn of(&self, song: &Song, settings: &Settings, grid: u32, event: &Event) -> Option<f64> {
        let (class, at) = (&event.class, event.at);
        if settings.target == Target::Planned {
            let line = *self.planned.as_ref()?.targets.get(&event.id.0)?;
            return Some(self.grooved(song, settings, grid, line).unwrap_or(line));
        }
        if settings.target == Target::Reference {
            let note = nearest(self.written.get(class)?, at)?;
            return ((note - at).abs() * 1000.0 <= settings.window_ms).then_some(note);
        }
        let line = match self.pattern(settings).and_then(|p| p.line(event)) {
            Some(slot) => swung(song, grid, settings.swing, slot),
            None => grid_line(song, grid, settings.swing, at).0,
        };
        Some(self.grooved(song, settings, grid, line).unwrap_or(line))
    }

    /// Where the groove track plays `line`, when it plays near it.
    fn grooved(&self, song: &Song, settings: &Settings, grid: u32, line: f64) -> Option<f64> {
        let (_, apart) = grid_line(song, grid, STRAIGHT, line);
        let reach = GROOVE_REACH.min(apart / 3.0);
        nearest(self.grooves.get(&settings.groove?)?, line).filter(|played| (played - line).abs() <= reach)
    }
}
