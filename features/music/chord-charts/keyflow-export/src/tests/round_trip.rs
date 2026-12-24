//! Chart to MusicXML to chart: the same facts, and the same music.

use chart_midi::shape::{Feature, shape};
use chord_chart::Chart;

use super::{chart, charts::CASES};
use crate::{
    Format, export,
    harmony::Harmony,
    rhythm::Ticks,
    score::{Score, Tone},
};

/// The chart `text` comes back as after a trip through MusicXML, as text.
fn back(chart: &Chart) -> (String, Vec<String>) {
    let out = export(chart, Format::MusicXml);
    let read = keyflow_import::import("trip.musicxml", &out.bytes).unwrap_or_else(|why| panic!("the export reads: {why}"));
    (read.text, read.losses)
}

/// Every chord from when it's heard to when the next one is: a chord held or
/// struck again counts once, however it's written.
fn heard(score: &Score) -> Vec<(Ticks, Ticks, Harmony)> {
    let mut out: Vec<(Ticks, Ticks, Harmony)> = Vec::new();
    for bar in &score.bars {
        for sounding in &bar.chords {
            let harmony = Harmony::of(&sounding.chord.parsed, sounding.key).expect("a chord with a root");
            let (start, end) = (bar.at + sounding.start, bar.at + sounding.end);
            match out.last_mut() {
                Some(last) if last.2 == harmony && last.1 >= start => last.1 = end,
                _ => out.push((start, end, harmony)),
            }
        }
    }
    out
}

fn tunes<'s>(score: &'s Score) -> Vec<&'s Vec<Vec<Tone>>> {
    score.bars.iter().map(|bar| &bar.voices).collect()
}

fn words(score: &Score) -> Vec<(Ticks, usize, String, bool, bool)> {
    score
        .bars
        .iter()
        .flat_map(|bar| {
            bar.sung
                .iter()
                .map(|sung| (bar.at + sung.at, sung.verse, sung.text.clone(), sung.hyphen, sung.held))
        })
        .collect()
}

#[test]
fn every_chart_comes_back_from_musicxml_as_it_was() {
    let mut wrong = Vec::new();
    for case in CASES {
        let first = chart(case.text);
        let (text, losses) = back(&first);
        let again = chart(&text);
        let differs = shape(&first).differences(&shape(&again));
        let which: Vec<Feature> = differs.iter().map(|(feature, _)| *feature).collect();
        if which != case.differs || !losses.is_empty() {
            wrong.push(format!("== {}: {losses:?} {differs:#?}\n{text}", case.name));
        }
    }
    assert!(wrong.is_empty(), "{} of {} charts:\n{}", wrong.len(), CASES.len(), wrong.join("\n"));
}

#[test]
fn what_is_heard_is_the_same_however_it_is_written() {
    for case in CASES {
        let first = chart(case.text);
        let again = chart(&back(&first).0);
        let (first, again) = (Score::of(&first), Score::of(&again));
        assert_eq!(heard(&first), heard(&again), "{}: its chords", case.name);
        assert_eq!(tunes(&first), tunes(&again), "{}: its melodies", case.name);
        assert_eq!(words(&first), words(&again), "{}: its words", case.name);
    }
}

#[test]
fn a_second_trip_changes_nothing() {
    for case in CASES {
        let once = back(&chart(case.text)).0;
        let twice = back(&chart(&once)).0;
        assert_eq!(once, twice, "{}", case.name);
    }
}
