//! Where a song's places are, for the agents' lenses (`signal-lens`,
//! `song-notes-lens`): a place asked for as a section by name and its nth,
//! a bar and beat, or seconds, turned into seconds by the song's tempo map;
//! and a second read back as its section, bar and beat. One conversion in
//! both directions, so what is read is where it is written (the same one
//! `lighting-lens` uses).

use architect_surface::{Class, Fault, Retry, Surface};
use marker::Region;
use project::ProjectState;
use serde_json::{Value, json};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

/// A millisecond: closer than this, two times are the same (the reads
/// round seconds to three places).
pub const NEAR: f64 = 0.001;

/// `value` to three places, as the reads give seconds.
#[must_use]
pub fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The song as a lens reads it: its project, with the chart's sections laid
/// as regions on this copy (never written) when it has none; and where its
/// sections came from (`regions`, `chart` or `none`).
///
/// # Errors
///
/// The project doesn't read.
pub fn project_with_sections(inner: &dyn Surface) -> Result<(ProjectState, &'static str), Fault> {
    let value = inner.call("read.get_project", json!({}))?;
    let project: ProjectState =
        serde_json::from_value(value).map_err(|why| Fault::new(Class::Failed, format!("the project doesn't read: {why}")))?;
    if !project.marks.regions().is_empty() {
        return Ok((project, "regions"));
    }
    with_chart_sections(project, &inner.call("read.get_chart", json!({})).unwrap_or(Value::Null))
}

/// `project` with the sections of `chart` (`read.get_chart`'s answer) laid
/// as regions when it has none of its own; and where its sections came from.
///
/// # Errors
///
/// The chart's sections don't lay on the song.
pub fn with_chart_sections(project: ProjectState, chart: &Value) -> Result<(ProjectState, &'static str), Fault> {
    if !project.marks.regions().is_empty() {
        return Ok((project, "regions"));
    }
    let regions = chart_regions(&project.tempo, chart);
    if regions.is_empty() {
        return Ok((project, "none"));
    }
    let mut laid = project;
    for region in regions {
        laid = laid
            .apply(&project::ProjectAction::Marker(marker::MarkerAction::AddRegion { region }))
            .map_err(|why| Fault::new(Class::Failed, format!("the chart's sections don't lay as regions: {why}")))?;
    }
    Ok((laid, "chart"))
}

fn chart_regions(tempo: &TempoMap, chart: &Value) -> Vec<Region> {
    let count_in = chart["count_in"].as_i64().unwrap_or(0) as i32;
    let at_bar = |bar: i32| seconds_of_bar(tempo, bar.max(1), 1.0);
    chart["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(n, section)| {
            let first = section["first_bar"].as_i64()? as i32 + count_in;
            let bars = section["bars"].as_i64()? as i32;
            (bars > 0).then(|| Region {
                id: marker::MarkId(1_000_000 + n as u64),
                start: at_bar(first),
                end: at_bar(first + bars),
                name: section["name"].as_str().unwrap_or("Section").to_owned(),
                color: None,
                lane: None,
                number: None,
            })
        })
        .collect()
}

/// Where bar `bar`, beat `beat` (from 1, with its fraction) is, in seconds:
/// the exact inverse of [`place_of`], found by searching the beats for where
/// that place begins.
#[must_use]
pub fn seconds_of_bar(tempo: &TempoMap, bar: i32, beat: f64) -> f64 {
    let wanted = (bar.max(1), beat.max(1.0));
    let reached = |beats: f64| {
        let at = tempo.bar_at_beats(Beats(beats));
        (at.bar, f64::from(at.beat) + at.fraction) >= (wanted.0, wanted.1 - 1e-9)
    };
    let guess = tempo
        .beats_at_bar(tempo_map::BarPosition {
            bar: wanted.0,
            beat: wanted.1.floor() as i32,
            fraction: wanted.1.fract(),
        })
        .0;
    let (mut low, mut high) = (0.0_f64, guess.max(1.0) * 2.0 + 64.0);
    while !reached(high) {
        high *= 2.0;
    }
    for _ in 0..80 {
        let middle = (low + high) / 2.0;
        if reached(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    tempo.seconds_at(Beats(high)).0
}

/// Where `at` seconds is: its seconds, bar, beat in the bar (from 1, with
/// its fraction: 2.5 is the and of two) and quarter-note beats.
#[must_use]
pub fn place_of(tempo: &TempoMap, at: f64) -> Value {
    let (bar, beat) = bar_and_beat(tempo, at);
    json!({ "seconds": round(at), "bar": bar, "beat": beat, "beats": round(tempo.beats_at(Seconds(at)).0) })
}

/// The bar `at` seconds is in, and the beat of it (from 1, with its fraction).
#[must_use]
pub fn bar_and_beat(tempo: &TempoMap, at: f64) -> (i32, f64) {
    let bar = tempo.bar_at(Seconds(at + 1e-9));
    let beat = f64::from(bar.beat) + bar.fraction;
    let beat = if (beat - beat.round()).abs() < 1e-6 {
        beat.round()
    } else {
        round(beat)
    };
    (bar.bar, beat)
}

/// The section `at` seconds is in, by name and which of that name it is
/// (the 2nd Chorus is `("Chorus", 2)`), and where it starts and ends.
#[must_use]
pub fn section_at(project: &ProjectState, at: f64) -> Option<(String, usize, f64, f64)> {
    let regions = project.marks.regions();
    let found = regions
        .iter()
        .filter(|region| region.start <= at + NEAR && at + NEAR < region.end)
        .max_by(|a, b| a.start.total_cmp(&b.start))?;
    let same = |region: &&Region| region.name.trim().to_lowercase() == found.name.trim().to_lowercase();
    let nth = regions.iter().filter(same).take_while(|region| region.id != found.id).count() + 1;
    Some((found.name.clone(), nth, found.start, found.end))
}

/// Where `at` starts, in seconds: `{"section": "Chorus", "nth": 2}`,
/// `{"bar": 33, "beat": 2.5}` (beat from 1; 1 when not given) or
/// `{"seconds": 30.5}`.
///
/// # Errors
///
/// `at` is none of these, or names a section the song hasn't.
pub fn start_of(project: &ProjectState, at: &Value, op: &str) -> Result<f64, Fault> {
    if let Some(name) = at["section"].as_str() {
        let nth = at["nth"].as_u64().unwrap_or(1).max(1) as usize;
        let wanted = name.trim().to_lowercase();
        let found = project
            .marks
            .regions()
            .iter()
            .filter(|region| region.name.trim().to_lowercase() == wanted)
            .nth(nth - 1);
        return found.map(|region| region.start).ok_or_else(|| {
            let names: Vec<String> = project.marks.regions().iter().map(|region| region.name.clone()).collect();
            Fault::new(
                Class::NotFound,
                format!("there's no section {name} (number {nth}); the sections are: {}", names.join(", ")),
            )
            .with_see(["signal.song"])
            .with_retry(Retry::AfterReading)
        });
    }
    if let Some(bar) = at["bar"].as_i64() {
        let beat = at["beat"].as_f64().unwrap_or(1.0).max(1.0);
        return Ok(seconds_of_bar(&project.tempo, bar.max(1) as i32, beat));
    }
    if let Some(seconds) = at["seconds"].as_f64() {
        return Ok(seconds.max(0.0));
    }
    Err(Fault::bad_arguments(
        op,
        "`at` is {\"section\": \"Chorus\", \"nth\": 2}, {\"bar\": 33, \"beat\": 1} or {\"seconds\": 30.5}",
    ))
}

/// The place `at` seconds is, with its section: what every read says of a time.
#[must_use]
pub fn described(project: &ProjectState, at: f64) -> Value {
    let mut place = place_of(&project.tempo, at);
    if let Some((name, nth, _, _)) = section_at(project, at) {
        place["section"] = json!(name);
        place["nth"] = json!(nth);
    }
    place
}
