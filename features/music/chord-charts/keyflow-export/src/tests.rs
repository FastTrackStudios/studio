//! Every chart written out and read back, the files looked into, and (with
//! MuseScore installed) opened in MuseScore. Every chart is made up; the four
//! fixtures are keyflow-lang's own.

mod charts;
mod midi;
mod musescore;
mod musicxml;
mod round_trip;

use chord_chart::Chart;
use keyflow_lang::text::chart::parse_chart;

use super::*;

fn chart(text: &str) -> Chart {
    parse_chart(text).unwrap_or_else(|why| panic!("the made-up chart reads: {why}\n{text}"))
}

/// The MusicXML of `text`.
fn xml(text: &str) -> String {
    String::from_utf8(export(&chart(text), Format::MusicXml).bytes).expect("MusicXML is text")
}
