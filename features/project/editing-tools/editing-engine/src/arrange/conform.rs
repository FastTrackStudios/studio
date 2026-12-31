//! What's played put on the song's beats. The beats are found in everything
//! selected heard together (`tempo_detect`), each takes the song's next
//! beat, and every item is stretched by the one map from the first to the
//! second: mics stay in phase and items that meet still do.

use audio_item::warp::Warp;
use item::{Item, ItemAction, StretchMarker};
use item_editing::{ArrangeError, Edited, On, Played, SHORTEST, Spot, Tight, pin_place, reached, unpinnable};
use project::ProjectState;
use tempo_detect::{
    audio::{Audio, RATE, resample},
    features::Features,
    track::{TrackParams, on_a_hit, pulse, snap},
};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

use super::{as_recorded, is_audio, listen, nothing, spot};
use crate::EditingEngine;

/// The fewest beats that say how fast something is played.
const FEWEST: usize = 4;
/// The slowest and fastest anything is played by it: past these, it's
/// another tempo that's meant.
const SPEEDS: (f64, f64) = (0.5, 2.0);
/// A beat this near the song's is on it, seconds.
const ON_IT: f64 = 0.001;

/// Where each beat is and where it goes, song seconds, both rising.
struct Map(Vec<(f64, f64)>);

impl Map {
    /// Where what's heard at `at` goes. Before the first beat and after the
    /// last it goes along with that beat.
    fn at(&self, at: f64) -> f64 {
        let after = self.0.partition_point(|(from, _)| *from <= at);
        match (after.checked_sub(1).map(|n| self.0[n]), self.0.get(after)) {
            (Some((a, to_a)), Some((b, to_b))) => to_a + (at - a) * (to_b - to_a) / (b - a),
            (Some((a, to_a)), None) => to_a + (at - a),
            (None, Some((b, to_b))) => to_b - (b - at),
            (None, None) => at,
        }
    }

    fn within(&self, at: f64) -> bool {
        let (first, last) = (self.0.first(), self.0.last());
        first.zip(last).is_some_and(|(first, last)| (first.0..=last.0).contains(&at))
    }
}

/// One beat of the song in quarters: a dotted one where eighths go by three.
fn beat_length(tempo: &TempoMap, at: f64) -> f64 {
    let meter = tempo.signature_at(Seconds(at));
    if meter.denominator == 8 && meter.numerator % 3 == 0 {
        1.5
    } else {
        meter.beat_length()
    }
}

/// The song's beat after `at` beats, in quarters.
fn next_beat(tempo: &TempoMap, beats: f64) -> f64 {
    beats + beat_length(tempo, tempo.seconds_at(Beats(beats)).0)
}

/// The beat of the song nearest `at`, quarters from its start: the bar
/// `at` is in and the beats of it.
fn nearest_beat(tempo: &TempoMap, at: f64) -> f64 {
    let length = beat_length(tempo, at);
    let meter = tempo.signature_at(Seconds(at));
    let bar = tempo.bar_at(Seconds(at));
    let into = (f64::from(bar.beat - 1) + bar.fraction) * meter.beat_length();
    let start = tempo.beats_at(Seconds(at)).0 - into;
    // Past the bar's last beat it's the next bar's first.
    start + ((into / length).round() * length).min(meter.bar_length())
}

/// The song's beats for `played`, one for each: from the one nearest the
/// first of them.
fn grid(tempo: &TempoMap, played: &[f64]) -> Vec<f64> {
    let first = played.first().copied().unwrap_or(0.0).max(0.0);
    std::iter::successors(Some(nearest_beat(tempo, first)), |beats| Some(next_beat(tempo, *beats)))
        .map(|beats| tempo.seconds_at(Beats(beats)).0)
        .take(played.len())
        .collect()
}

impl EditingEngine {
    pub(super) fn conform(
        &self,
        project: &ProjectState,
        to: &mut Edited,
        on: &On,
        near: Option<f64>,
        strength: f64,
    ) -> Result<(), ArrangeError> {
        let items: Vec<Item> = reached(project, on)?.into_iter().filter(is_audio).collect();
        let (from, until) = items.iter().fold((f64::INFINITY, 0.0_f64), |(from, until), item| {
            (from.min(item.position), until.max(item.end()))
        });
        let span = (from.max(on.span().0), until.min(on.span().1));
        let Some(track) = items.first().map(|item| item.track).filter(|_| span.1 > span.0) else {
            return Err(ArrangeError::NothingThere);
        };
        let near = near.unwrap_or_else(|| project.tempo.tempo_at(Seconds(span.0)));
        if !(20.0..=400.0).contains(&near) {
            return Err(ArrangeError::OutOfRange {
                what: "a tempo".into(),
                value: near,
            });
        }
        let quarters = beat_length(&project.tempo, span.0);
        let played = self.beats_in(&items, span, near / quarters)?;
        let lines = grid(&project.tempo, &played.iter().map(|(at, _)| *at).collect::<Vec<_>>());
        for (n, pair) in played.windows(2).enumerate() {
            let speed = (pair[1].0 - pair[0].0) / (lines[n + 1] - lines[n]);
            if !(SPEEDS.0..=SPEEDS.1).contains(&speed) {
                return Err(nothing(&format!(
                    "it would play {speed:.2} times as fast: say roughly how fast it was played"
                )));
            }
        }
        let strength = strength.clamp(0.0, 1.0);
        let map = Map(played
            .iter()
            .zip(&lines)
            .map(|((at, _), line)| (*at, at + (line - at) * strength))
            .collect());
        // Two ends of one item can't be left behind by the rest of it.
        for item in &items {
            if let Some(why) = refused(item) {
                return Err(nothing(&format!("item {}: {why}", item.id.0)));
            }
        }
        for item in &items {
            conformed(to, item, &map)?;
        }
        report(to, track, &played, &lines, &map, quarters);
        Ok(())
    }

    /// The beats of `items` heard together over `span`, near `bpm` of them a
    /// minute: when, and whether something is struck there.
    fn beats_in(&self, items: &[Item], span: (f64, f64), bpm: f64) -> Result<Vec<(f64, bool)>, ArrangeError> {
        let recorded: Vec<Item> = items.iter().map(as_recorded).collect();
        let heard = listen(&self.media, &recorded, span)?;
        let audio = resample(
            &Audio {
                rate: heard.rate.round() as u32,
                samples: heard.samples,
            },
            RATE,
        );
        // Whatever it is, what's struck in it is what carries the beat.
        let features = Features::of([("Kick".to_owned(), audio.samples)]);
        let params = TrackParams {
            bpm,
            reach: 0.06,
            ..TrackParams::default()
        };
        let found = pulse(&features, &params);
        if found.beats.len() < FEWEST || !found.on_hit.iter().any(|hit| *hit) {
            return Err(nothing("no steady beat is heard in them"));
        }
        let (beats, sources) = snap(&found.beats, &features.kit_hits(), &params);
        let mut beats: Vec<(f64, bool)> = beats
            .iter()
            .zip(&sources)
            .map(|(at, source)| (span.0 + at, on_a_hit(source)))
            .filter(|(at, _)| (span.0..=span.1).contains(at))
            .collect();
        beats.dedup_by(|b, a| b.0 - a.0 < 0.05);
        Ok(beats)
    }
}

fn refused(item: &Item) -> Option<&'static str> {
    if item.reversed {
        Some("it plays backwards")
    } else {
        unpinnable(item)
    }
}

/// `item` where `map` puts it, stretched as it says. Markers it had keep
/// their sound.
fn conformed(to: &mut Edited, item: &Item, map: &Map) -> Result<(), ArrangeError> {
    let (start, end) = (map.at(item.position).max(0.0), map.at(item.end()));
    let warp = Warp::of(item);
    let beats = map.0.iter().map(|(at, _)| *at).filter(|at| *at > item.position && *at < item.end());
    let edges = [item.position, item.end()].into_iter().filter(|at| map.within(*at));
    let old = item.stretch_markers.iter().map(|marker| pin_place(item, marker));
    // A beat before what's near it: it's where something is heard.
    let mut places: Vec<f64> = Vec::new();
    for at in beats.chain(old).chain(edges) {
        if places.iter().all(|other| (other - at).abs() >= SHORTEST) {
            places.push(at);
        }
    }
    places.sort_by(f64::total_cmp);
    for index in (0..item.stretch_markers.len()).rev() {
        to.make(ItemAction::RemoveStretchMarker {
            id: item.id,
            index: index as u32,
        })?;
    }
    // Trimmed at its end only, so that its content starts where it did.
    let length = end - map.at(item.position);
    if (length - item.length).abs() > 1e-9 {
        to.trim(item.id, item.position, item.position + length)?;
    }
    let now = to.item(item.id).unwrap_or_else(|| item.clone());
    if start != item.position {
        to.shift(&now, start)?;
    }
    if start > map.at(item.position) {
        to.trim(item.id, start, end.max(start + SHORTEST))?;
    }
    for at in places {
        to.make(ItemAction::AddStretchMarker {
            id: item.id,
            marker: StretchMarker::new((map.at(at) - start) * item.rate, warp.at(at - item.position)),
        })?;
    }
    Ok(())
}

fn report(to: &mut Edited, track: track::TrackId, played: &[(f64, bool)], lines: &[f64], map: &Map, quarters: f64) {
    let off = |at: f64, line: f64| (at - line).abs() * 1e3;
    let count = played.len() as f64;
    let mut tight = Tight {
        notes: played.len() as u32,
        moved: 0,
        before_ms: 0.0,
        after_ms: 0.0,
        worst_ms: 0.0,
        unsure: 0,
    };
    for ((at, struck), line) in played.iter().zip(lines) {
        let goes = map.at(*at);
        tight.moved += u32::from((goes - at).abs() > ON_IT);
        tight.unsure += u32::from(!struck);
        tight.before_ms += off(*at, *line) / count;
        tight.after_ms += off(goes, *line) / count;
        tight.worst_ms = tight.worst_ms.max(off(goes, *line));
        to.report.spots.push(Spot {
            to: Some(goes),
            ..spot(track, "beat", (*at, *at), if *struck { 1.0 } else { 0.3 })
        });
    }
    // Over four beats at a time: one late stroke is no change of tempo.
    let mut speeds: Vec<f64> = played
        .windows(5)
        .map(|beats| 4.0 * quarters * 60.0 / (beats[4].0 - beats[0].0))
        .collect();
    if speeds.is_empty() {
        speeds = played.windows(2).map(|beats| quarters * 60.0 / (beats[1].0 - beats[0].0)).collect();
    }
    speeds.sort_by(f64::total_cmp);
    if let (Some(slowest), Some(fastest)) = (speeds.first(), speeds.last()) {
        to.report.tempo = Some(Played {
            bpm: speeds[speeds.len() / 2],
            slowest: *slowest,
            fastest: *fastest,
        });
    }
    to.report.tightness = Some(tight);
}
