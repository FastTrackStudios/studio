//! What the clock says, from the song and the playhead and nothing else.

use progress_view_model::{Song, heading};
use project::ProjectState;
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;
use timeline::{Clock, FrameRate, RulerMode};

/// How positions are counted: the two lines' ways, the song's rate and the
/// window's frames a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counting {
    pub clock: Clock,
    pub sample_rate: u32,
    pub frames: FrameRate,
}

/// The section after this one, and how many bars start before it does (the
/// one playing now among them).
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    pub name: String,
    pub bars_left: u32,
}

/// The clock at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub main: String,
    pub second: String,
    /// Quarter notes a minute, two decimals at most: `120`, `92.5`.
    pub bpm: String,
    pub meter: String,
    /// The section playing, if one is.
    pub section: Option<String>,
    /// Its colour, as CSS.
    pub colour: String,
    pub next: Option<Next>,
}

/// The clock with the playhead at `seconds`.
pub fn read(song: &Song, tempo: &TempoMap, seconds: f64, counting: Counting) -> Reading {
    let line = |mode| position(tempo, seconds, mode, counting);
    let here = heading(song, seconds);
    let starts = here.next.as_ref().and_then(|_| next_start(song, seconds));
    let meter = tempo.signature_at(Seconds(seconds));
    Reading {
        main: line(counting.clock.main),
        second: line(counting.clock.second),
        bpm: short(tempo.tempo_at(Seconds(seconds))),
        meter: format!("{}/{}", meter.numerator, meter.denominator),
        section: here.current,
        colour: here.colour,
        next: here.next.zip(starts).map(|(name, at)| Next {
            name,
            bars_left: bars_left(tempo, seconds, at),
        }),
    }
}

/// The song's sections, as the progress bar has them.
pub fn sections(project: &ProjectState) -> Song {
    progress_view_model::song(project)
}

/// Where `seconds` is, counted as `mode` says.
fn position(tempo: &TempoMap, seconds: f64, mode: RulerMode, counting: Counting) -> String {
    match mode {
        RulerMode::Bars => tempo.bar_at(Seconds(seconds)).to_string(),
        RulerMode::Time | RulerMode::Frames | RulerMode::Samples => mode.label(seconds, counting.sample_rate, counting.frames),
    }
}

/// When the section [`heading`] calls next starts.
fn next_start(song: &Song, seconds: f64) -> Option<f64> {
    let after = progress_view_model::current(song, seconds)
        .and_then(|index| song.sections.get(index))
        .map_or(seconds, |section| section.start);
    song.sections.iter().map(|section| section.start).find(|start| *start > after)
}

/// How many bars start before `until`, the one `seconds` is in among them.
fn bars_left(tempo: &TempoMap, seconds: f64, until: f64) -> u32 {
    /// A place this close to a bar's line is on it.
    const ON_THE_LINE: f64 = 1e-3;
    let on = |at: f64| tempo.bar_at(Seconds(at + ON_THE_LINE));
    let (here, there) = (on(seconds), on(until));
    let line = tempo.seconds_at_bar(BarPosition {
        bar: there.bar,
        beat: 1,
        fraction: 0.0,
    });
    let part_way = i32::from(until - line.0 > ON_THE_LINE);
    u32::try_from(there.bar - here.bar + part_way).unwrap_or(0)
}

/// A tempo with no more decimals than it has, two at most.
fn short(bpm: f64) -> String {
    let said = format!("{bpm:.2}");
    said.trim_end_matches('0').trim_end_matches('.').to_owned()
}
