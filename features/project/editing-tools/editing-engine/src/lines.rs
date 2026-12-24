//! Where a group's events belong: the lines a quantize sends them to and a
//! judging measures them from. A line of the grid, swung when asked;
//! played where a groove track plays it; or, to the written part, the
//! event's own written note.

use std::collections::BTreeMap;

use editing::{ClassLabel, EditGroup, PlanStep, RequestError, STRAIGHT, Settings, Song, Target};
use media::MediaStoreRef;
use time::{Beats, Seconds};
use track::TrackId;

use crate::{audio, written};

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
}

/// The grid step of a whole note's division, in beats (quarter notes).
pub fn step(grid: u32) -> f64 {
    4.0 / f64::from(grid.max(1))
}

/// The grid line nearest `at`, the second of each two put at `swing`
/// percent of the two; with how far the lines are apart there, s.
fn grid_line(song: &Song, grid: u32, swing: f64, at: f64) -> (f64, f64) {
    let step = step(grid);
    let beats = song.tempo.beats_at(Seconds(at)).0;
    let seconds = |beats: f64| song.tempo.seconds_at(Beats(beats)).0;
    let apart = seconds(beats + step) - at;
    // A triplet grid has no pairs to swing.
    if swing <= STRAIGHT || !grid.is_power_of_two() {
        return (seconds((beats / step).round() * step), apart);
    }
    let pair = (beats / (2.0 * step)).floor() * 2.0 * step;
    let line = [pair, pair + 2.0 * step * swing / 100.0, pair + 2.0 * step]
        .into_iter()
        .min_by(|a, b| (a - beats).abs().total_cmp(&(b - beats).abs()))
        .unwrap_or(beats);
    (seconds(line), apart)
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
fn plays(media: &MediaStoreRef, song: &Song, track: TrackId) -> Result<Vec<f64>, RequestError> {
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
    let heard = audio::hear(media, &items, (0.0, end))?;
    let scan = hits_dsp::gate::Scan::of(&heard.samples, heard.rate);
    let (attacks, _) = hits_dsp::bleed::confident(&heard.samples, &scan, 5.0, 0.0);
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
        Ok(Lines { grooves, written })
    }

    /// The line `at` belongs to with `settings` on `grid`, for an event of
    /// `class`; none where the settings have none for it (no written note
    /// near).
    #[must_use]
    pub fn of(&self, song: &Song, settings: &Settings, grid: u32, class: &ClassLabel, at: f64) -> Option<f64> {
        if settings.target == Target::Reference {
            let note = nearest(self.written.get(class)?, at)?;
            return ((note - at).abs() * 1000.0 <= settings.window_ms).then_some(note);
        }
        let (line, apart) = grid_line(song, grid, settings.swing, at);
        let reach = GROOVE_REACH.min(apart / 3.0);
        let grooved = settings
            .groove
            .and_then(|track| nearest(self.grooves.get(&track)?, line))
            .filter(|played| (played - line).abs() <= reach);
        Some(grooved.unwrap_or(line))
    }
}
