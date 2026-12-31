//! A song's tempo map taken from its own recording.
//!
//! [`listen`] finds the beats in the song's own tracks (`tempo_detect`), in
//! the meters its chart says, bar by bar, when it has one. It answers with
//! the places bar 1 may be, the best first, each with what speaks for it.
//! Bar 1 is a guess until somebody says it: [`Heard::lay`] takes the beat
//! they confirmed and gives the one step that lays the map, with
//! `SONGSTART` on that beat, where the confirmation is kept.
//!
//! - **The recording stays where it is.** What comes before bar 1 is filled
//!   with a bar (or as many as it takes) at the tempo that ends it on bar 1.
//!   Items that keep their beats follow the map; audio in time doesn't move.
//!   Where the chart laid the song and nobody has changed its tempo since, the
//!   chart's sections, keys and items go to the same bars of the new map,
//!   and what is before bar 1 is written in the chart as its count-in: a
//!   chart's bars are the song's from there, wherever it's read.
//! - **What to go by** ([`Report::checks`]): the snare says nothing in a
//!   groove that never plays 2 and 4, and a kick on every beat says nothing
//!   about bar 1. Each check says whether it applies here, and why not.
//! - **Where the chart and the recording part** ([`Report::differences`]) is
//!   told as a fact, never as a fault: a fade that outlasts the written
//!   ending is both right. The map follows the recording; the chart keeps
//!   its ending.
#![forbid(unsafe_code)]
#![allow(clippy::cast_precision_loss, reason = "counts of beats and bars, all small")]

#[cfg(test)]
mod tests;

use chart::{ChartAction, HeaderField};
use item::ItemAction;
use marker::{MarkId, Marker, MarkerAction};
use midi_conventions::Role;
use project::{ProjectAction, ProjectState};
use serde::Serialize;
use song_key::{KeyChange, SongKeyAction};
use tempo_detect::{
    analysis::{self, Analysis, Options},
    features::Features,
    map::TempoMap,
    meter::{Meter, MeterChange},
    track::TrackParams,
};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use time::Seconds;

/// The rate the stems are given at, samples a second.
pub const RATE: u32 = tempo_detect::audio::RATE;

/// How near a beat a kick has to be to be on it, seconds.
const ON_IT: f64 = 0.04;
/// A share of the bars this much larger says something.
const TELLING: f64 = 0.2;
/// A stem this quiet over a bar isn't in it, dB.
const SOUNDING_DB: f64 = -50.0;

/// The stem a track named `name` is part of: a kit piece, the bass, or
/// itself. None for one that isn't the band's (a click, a guide, a cue).
#[must_use]
pub fn stem_of(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).collect();
    let says = |list: &[&str]| {
        words
            .iter()
            .any(|word| list.contains(word) || list.contains(&word.trim_end_matches('s')))
    };
    if says(&[
        "click",
        "guide",
        "cue",
        "talkback",
        "count",
        "metronome",
        "timecode",
        "ltc",
        "reference",
    ]) {
        return None;
    }
    let hat = lower.contains("hihat") || lower.contains("hi-hat") || lower.contains("hi hat") || says(&["hat", "hh"]);
    let drum = says(&["drum", "kit"]);
    let piece = if says(&["kick", "kik", "bd"]) || (drum && says(&["bass"])) {
        "Kick"
    } else if says(&["snare", "snr", "sn"]) {
        "Snare"
    } else if hat {
        "Hi-Hat"
    } else if says(&["tom", "floor", "rack"]) {
        "Toms"
    } else if says(&[
        "cymbal", "crash", "crashe", "ride", "splash", "china", "overhead", "oh", "ohl", "ohr",
    ]) {
        "Cymbals"
    } else if drum || says(&["room", "perc", "percussion"]) {
        "Drums Other"
    } else if says(&["bass"]) {
        "Bass"
    } else {
        return Some(name.trim().to_owned());
    };
    Some(piece.to_owned())
}

/// What a song's chart says of its time.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub bpm: f64,
    pub meter: Meter,
    pub changes: Vec<MeterChange>,
    /// Its bars as played, the count-in left out.
    pub bars: usize,
}

const fn meter_of(signature: TimeSignature) -> Meter {
    Meter::new(signature.numerator, signature.denominator)
}

/// The meter of every bar of the chart in `text`, as it's played. None when
/// it doesn't read as a chart with bars.
#[must_use]
pub fn written(text: &str) -> Option<Written> {
    let layout = chart_apply::layout(text).ok()?;
    let start = layout.tempo.beats_at(Seconds(layout.song_start)).0;
    let meters: Vec<Meter> = layout
        .bars
        .iter()
        .filter(|bar| bar.at > start - 1e-6)
        // A hair in: on the bar line itself a change may read as the bar before.
        .map(|bar| {
            meter_of(
                layout
                    .tempo
                    .signature_at(Seconds(layout.tempo.seconds_at(time::Beats(bar.at + 1e-3)).0)),
            )
        })
        .collect();
    let changes = (1..meters.len())
        .filter(|&bar| meters[bar] != meters[bar - 1])
        .map(|bar| MeterChange {
            bar: u32::try_from(bar + 1).unwrap_or(u32::MAX),
            meter: meters[bar],
        });
    Some(Written {
        bpm: layout.tempo.tempo_at(Seconds(layout.song_start)),
        meter: *meters.first()?,
        changes: changes.collect(),
        bars: meters.len(),
    })
}

/// A place bar 1 may be.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    /// The beat to give [`Heard::lay`].
    pub beat: usize,
    /// Where it is in the song, seconds.
    pub at: f64,
    /// How much speaks for it, 0 to about 1.
    pub score: f64,
    /// What does, in words.
    pub because: Vec<String>,
    /// The stems that play in the bar from it.
    pub heard: Vec<String>,
}

/// One way of telling whether the map is right.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub name: &'static str,
    /// Whether it says anything about this song.
    pub applies: bool,
    /// What it found, or why it doesn't apply.
    pub found: String,
}

/// The map as it would be laid, and how far to trust it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The beat bar 1 is on.
    pub bar_one: usize,
    /// Where that is in the song, seconds.
    pub at: f64,
    pub bars: usize,
    /// The slowest, the middle and the fastest bar, bpm.
    pub tempo: (f64, f64, f64),
    /// `4/4`, then `3/4 from bar 9`.
    pub meters: Vec<String>,
    /// Whether the meters are the chart's.
    pub meters_from_chart: bool,
    pub checks: Vec<Check>,
    /// Where the chart and the recording part, each a fact.
    pub differences: Vec<String>,
    /// The bars to listen to: `12 to 14: tempo jump`.
    pub look_at: Vec<String>,
}

/// A song's recording, listened to.
#[derive(Debug, Clone)]
pub struct Heard {
    features: Features,
    analysis: Analysis,
    written: Option<Written>,
}

/// Listens to `stems` (each named by [`stem_of`], from the song's start, at
/// [`RATE`]). `chart` is the song's chart; `bpm` its tempo, roughly, when
/// the chart hasn't one: it decides between half and double.
///
/// # Errors
///
/// In words: no drums or bass to hear a beat in, or too few beats.
pub fn listen(stems: impl IntoIterator<Item = (String, Vec<f32>)>, chart: Option<&str>, bpm: Option<f64>) -> Result<Heard, String> {
    let features = Features::of(stems);
    let beats_in = |(name, _): &(&str, f64)| features.stem(name).is_some_and(|stem| stem.audible() && stem.envelope.is_some());
    if !tempo_detect::features::WEIGHTS.iter().any(|weight| beats_in(weight)) {
        return Err("No drums or bass to hear the beat in. Name their tracks so (Kick, Snare, Hat, Bass)".into());
    }
    let written = chart.and_then(written);
    let known = bpm.or(written.as_ref().map(|written| written.bpm));
    let options = Options {
        track: TrackParams {
            bpm: known.filter(|bpm| (20.0..=400.0).contains(bpm)).unwrap_or(120.0),
            ..TrackParams::default()
        },
        meter: written.as_ref().map(|written| written.meter),
        changes: written.as_ref().map(|written| written.changes.clone()).unwrap_or_default(),
        no_repair: false,
    };
    let analysis = analysis::analyse(&features, &options);
    if analysis.candidates.is_empty() {
        return Err("Too few beats to find the bars by".into());
    }
    Ok(Heard {
        features,
        analysis,
        written,
    })
}

fn words(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

fn counted(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

impl Heard {
    /// Where bar 1 may be, the likeliest first.
    #[must_use]
    pub fn places(&self) -> Vec<Place> {
        let place = |found: &tempo_detect::downbeat::Candidate| {
            let mut because = Vec::new();
            if found.counted > 1 {
                because.push(format!("{} counted before it", counted(found.counted, "beat")));
            } else if found.beats_before == 0 {
                because.push("the music starts here".to_owned());
            } else {
                because.push(format!("{} of music before it", counted(found.beats_before, "beat")));
            }
            let says = [
                (found.backbeat, "the snare is on the backbeat from here"),
                (found.low, "the kick and the bass are on it"),
                (found.changes, "the parts change on its bars"),
            ];
            because.extend(says.iter().filter(|(share, _)| *share > 0.7).map(|(_, why)| (*why).to_owned()));
            Place {
                beat: found.beat,
                at: found.time,
                score: found.score,
                because,
                heard: found.heard.clone(),
            }
        };
        self.analysis.candidates.iter().map(place).collect()
    }

    /// The map with bar 1 on `beat`.
    fn map(&self, beat: usize) -> Result<(Analysis, TempoMap), String> {
        let mut analysis = self.analysis.clone();
        analysis.set_bar1(beat)?;
        let map = analysis.map();
        if map.bars.is_empty() {
            return Err("No whole bar comes after that beat".into());
        }
        Ok((analysis, map))
    }

    /// The map with bar 1 on `beat`, measured.
    ///
    /// # Errors
    ///
    /// A beat the song doesn't have, or none after it.
    pub fn report(&self, beat: usize) -> Result<Report, String> {
        let (analysis, map) = self.map(beat)?;
        let found = analysis.evaluate(&self.features);
        let mut meters = vec![analysis.layout.meter.to_string()];
        let known = |change: &&MeterChange| change.bar as usize <= map.bars.len();
        meters.extend(
            analysis
                .layout
                .changes
                .iter()
                .filter(known)
                .map(|change| format!("{} from bar {}", change.meter, change.bar)),
        );
        let grid = found.grid_error.map_or_else(
            || Check {
                name: "Drum hits against the bars",
                applies: false,
                found: "No drum hits to measure by".into(),
            },
            |error| Check {
                name: "Drum hits against the bars",
                applies: found.on_hits > 0.3,
                found: format!(
                    "{:.1} ms off in the middle, {} of the beats have a hit",
                    error.median,
                    words(found.on_hits)
                ),
            },
        );
        Ok(Report {
            bar_one: beat,
            at: map.bars[0].time,
            bars: map.bars.len(),
            tempo: found.tempo,
            meters,
            meters_from_chart: self.written.is_some(),
            checks: vec![grid, snare(&found), self.kick(&map)],
            differences: self.differences(&map, found.tempo.1),
            look_at: found
                .flagged
                .iter()
                .map(|run| {
                    if run.from_bar == run.to_bar {
                        format!("{}: {}", run.from_bar, run.why)
                    } else {
                        format!("{} to {}: {}", run.from_bar, run.to_bar, run.why)
                    }
                })
                .collect(),
        })
    }

    /// Whether the kick is on the first beat of the bars more than on the
    /// others.
    fn kick(&self, map: &TempoMap) -> Check {
        let name = "Kick on the first beat";
        let no = |found: &str| Check {
            name,
            applies: false,
            found: found.into(),
        };
        let Some(kick) = self.features.stem("Kick").filter(|stem| stem.audible() && !stem.hits.is_empty()) else {
            return no("No kick of its own");
        };
        // Where a count has the hits: late by the same everywhere.
        let near = |at: f64| kick.hits.iter().any(|hit| (hit.time - at).abs() <= ON_IT);
        let (mut first, mut firsts, mut other, mut others) = (0_usize, 0_usize, 0_usize, 0_usize);
        for beat in map.grid() {
            let on = usize::from(near(beat.time));
            if beat.pulse == 0 {
                (first, firsts) = (first + on, firsts + 1);
            } else {
                (other, others) = (other + on, others + 1);
            }
        }
        let share = |on: usize, of: usize| on as f64 / of.max(1) as f64;
        let (first, other) = (share(first, firsts), share(other, others));
        if (first - other).abs() < TELLING {
            return no("The kick is on the other beats as often, so it doesn't say where bar 1 is");
        }
        Check {
            name,
            applies: true,
            found: format!("On {} of the bars, and {} of the other beats", words(first), words(other)),
        }
    }

    /// How many bars from bar 1 on have something playing.
    fn sounding(&self, map: &TempoMap) -> usize {
        let plays = |from: f64, to: f64| {
            let level = |stem: &tempo_detect::features::Stem| 20.0 * (stem.rms_between(from, to) + 1e-9).log10();
            self.features.stems.values().any(|stem| level(stem) > SOUNDING_DB)
        };
        let ends = map.downbeats();
        (0..map.bars.len())
            .rev()
            .find(|&bar| plays(ends[bar], ends.get(bar + 1).copied().unwrap_or(map.end)))
            .map_or(0, |bar| bar + 1)
    }

    fn differences(&self, map: &TempoMap, tempo: f64) -> Vec<String> {
        let Some(written) = &self.written else { return Vec::new() };
        let mut said = Vec::new();
        let played = self.sounding(map);
        let bars = |n: usize| counted(n, "bar");
        if played > written.bars {
            said.push(format!(
                "The recording goes on for {} after the chart's last ({} written, {played} played)",
                bars(played - written.bars),
                written.bars
            ));
        } else if played < written.bars {
            said.push(format!(
                "The chart goes on for {} after the recording ends ({} written, {played} played)",
                bars(written.bars - played),
                written.bars
            ));
        }
        if (tempo - written.bpm).abs() > 0.02 * written.bpm {
            said.push(format!("The chart says {:.0} bpm; the recording plays at {tempo:.1}", written.bpm));
        }
        let guess = self.analysis.meter_guess.meter;
        if written.changes.is_empty() && !written.meter.compound() && (guess.pulses() == 3) != (written.meter.pulses() % 3 == 0) {
            said.push(format!(
                "The chart is in {}; the drums and the bass repeat as in {guess}",
                written.meter
            ));
        }
        said
    }

    /// The actions, one step, that lay the map on `song` with bar 1 on
    /// `beat`, and keep that beat as `SONGSTART`.
    ///
    /// # Errors
    ///
    /// As [`Heard::report`].
    pub fn lay(&self, beat: usize, song: &ProjectState) -> Result<Vec<ProjectAction>, String> {
        let (_, map) = self.map(beat)?;
        let start = map.bars[0].time;
        let mut points: Vec<TempoPoint> = map
            .points()
            .into_iter()
            .map(|point| TempoPoint {
                signature: point.meter.map(|meter| TimeSignature::new(meter.numerator, meter.denominator)),
                ..TempoPoint::new(point.time, point.bpm)
            })
            .collect();
        // Bar 1 at the very start of the song: nothing to fill before it.
        let first = points.first_mut().ok_or("No bars")?;
        first.at = 0.0;
        let (bpm, signature) = (first.bpm, first.signature.unwrap_or(TimeSignature::COMMON));
        points.remove(0);
        let map = tempo_map::TempoMap::from_points(bpm, signature, points.iter().copied());
        let laid = TempoAction::ReplaceTempoMap { bpm, signature, points }.into();
        let is = |marker: &&Marker| marker.name.trim().eq_ignore_ascii_case(chart_apply::SONG_START);
        let there = song.marks.markers().iter().find(is);
        let mut steps = match there.filter(|_| laid_by_chart(song)) {
            Some(was) => {
                let bars = map.bar_at(Seconds(start + 1e-3)).bar - 1;
                let mut steps = counted_by_chart(song, bars)?;
                let song = song.apply_all(&steps).map_err(|why| why.to_string())?;
                steps.extend(carried(&song, was.at, &map, start, laid));
                steps
            }
            None => vec![laid],
        };
        let marker = match there {
            Some(marker) => MarkerAction::MoveMarker { id: marker.id, at: start },
            None => {
                let ids = song.marks.markers().iter().map(|marker| marker.id.0);
                let last = ids.chain(song.marks.regions().iter().map(|region| region.id.0)).max();
                MarkerAction::AddMarker {
                    marker: Marker::new(MarkId(last.unwrap_or(0) + 1), start, chart_apply::SONG_START),
                }
            }
        };
        steps.push(marker.into());
        Ok(steps)
    }
}

/// Whether the song's tempo is still as its chart laid it: then its sections,
/// its keys and the chart's own items are where the chart put them, and no
/// one has placed them against the recording.
fn laid_by_chart(song: &ProjectState) -> bool {
    let text = song.chart.text.as_deref();
    text.and_then(|text| chart_apply::layout(text).ok())
        .is_some_and(|layout| layout.tempo == song.tempo)
}

/// The song's chart with `bars` counted in before its bar 1. As it was with
/// more than a chart can say (over a minute of nothing before the song).
fn counted_by_chart(song: &ProjectState, bars: i32) -> Result<Vec<ProjectAction>, String> {
    let page = chart_editing::page(song, "");
    let bars = u32::try_from(bars).unwrap_or(0);
    if page.sections.is_empty() || page.count_in == bars || bars > 8 {
        return Ok(Vec::new());
    }
    let action = ChartAction::SetHeader {
        field: HeaderField::CountIn,
        value: bars.to_string(),
    };
    chart_editing::edit_song(song, &action).map_err(|why| why.to_string())
}

/// `laid` (the map `now`), and all the chart put on its bars taken to the
/// same bars of it: bar 1 was at `from` seconds and is at `to`.
fn carried(song: &ProjectState, from: f64, now: &tempo_map::TempoMap, to: f64, laid: ProjectAction) -> Vec<ProjectAction> {
    let (was_one, now_one) = (song.tempo.beats_at(Seconds(from)).0, now.beats_at(Seconds(to)).0);
    let place = |at: f64| {
        let beats = song.tempo.beats_at(Seconds(at)).0 - was_one + now_one;
        now.seconds_at(time::Beats(beats.max(0.0))).0
    };
    // What of the chart's count is before the song's start now.
    let start = song.tempo.seconds_at(time::Beats((was_one - now_one).max(0.0))).0;
    // The chart's own items have its count in them: from the song's start,
    // on the chart's own map.
    let chart = chart_editing::chart_text(song, "").and_then(|text| chart_apply::layout(&text).ok());
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for item in song.items.all() {
        let Some(role) = Role::of(&item.data).filter(|role| *role != Role::DrumHits) else {
            continue;
        };
        let end = item.position + item.length;
        if let (Role::Chart | Role::ChartPart, Some(chart)) = (role, &chart) {
            let place = |at: f64| now.seconds_at(chart.tempo.beats_at(Seconds(at))).0;
            let (id, start) = (item.id, place(item.position));
            after.push(
                ItemAction::MoveItem {
                    id,
                    track: item.track,
                    position: start,
                }
                .into(),
            );
            after.push(
                ItemAction::TrimItem {
                    id,
                    start,
                    end: place(end),
                }
                .into(),
            );
            continue;
        }
        if role == Role::Lyrics || end <= start {
            // Lines are sung where the recording has them.
            continue;
        }
        let id = item.id;
        let position = item.position.max(start);
        if position > item.position {
            before.push(ItemAction::TrimItem { id, start: position, end }.into());
        }
        let (position, end) = (place(position), place(end));
        after.push(
            ItemAction::MoveItem {
                id,
                track: item.track,
                position,
            }
            .into(),
        );
        after.push(ItemAction::TrimItem { id, start: position, end }.into());
    }
    let chart_s = |lane: Option<u32>| matches!(lane, None | Some(chart_apply::SONG_LANE | chart_apply::SECTIONS_LANE));
    for region in song.marks.regions().iter().filter(|region| chart_s(region.lane)) {
        let (start, end) = (place(region.start), place(region.end));
        after.push(MarkerAction::SetRegionBounds { id: region.id, start, end }.into());
    }
    let ends = |name: &str| {
        [chart_apply::SONG_END, chart_apply::END]
            .iter()
            .any(|end| name.trim().eq_ignore_ascii_case(end))
    };
    for marker in song.marks.markers().iter().filter(|marker| ends(&marker.name)) {
        let at = place(marker.at);
        after.push(MarkerAction::MoveMarker { id: marker.id, at }.into());
    }
    let changes: Vec<_> = song.key.changes().iter().filter(|change| change.at > 0.0).collect();
    after.extend(changes.iter().map(|change| SongKeyAction::RemoveKeyChange { at: change.at }.into()));
    after.extend(changes.iter().map(|change| {
        let change = KeyChange {
            at: place(change.at),
            key: change.key,
        };
        SongKeyAction::SetKeyChange { change }.into()
    }));
    before.push(laid);
    before.extend(after);
    before
}

/// Whether the snare is on the beats it's on in most songs.
fn snare(found: &tempo_detect::eval::Evaluation) -> Check {
    let name = "Snare on the backbeat";
    let says = found.phase_line.chars().filter(|c| matches!(c, '+' | 'X')).count();
    let applies = found.backbeat.is_some() && says * 2 >= found.bars.max(1);
    Check {
        name,
        applies,
        found: match (&found.backbeat, applies) {
            (Some(_), true) => format!("On {} of the bars that say", words(found.phase_on)),
            (Some(_), false) => "This groove doesn't keep the snare on 2 and 4, so it says nothing here".into(),
            (None, _) => "No snare of its own".into(),
        },
    }
}
