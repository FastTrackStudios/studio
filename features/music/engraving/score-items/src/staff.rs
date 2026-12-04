//! A MIDI item as a staff's input: its notes and notation in ticks from the
//! item's start, its keys, and the bars it spans, each with its meter and
//! where it starts and ends in seconds from the item's start (the tempo
//! map's, so the engraving's barlines fall on the arrangement's grid
//! through every tempo and meter change).

use midi_item::{Body, MidiItem, Notation, TICKS_PER_QUARTER};
use spelling::Spelling;
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

use crate::instrument::Instrument;

/// A note as it sounds, in ticks from the item's start.
#[derive(Debug, Clone, PartialEq)]
pub struct StaffNote {
    pub start: i64,
    pub length: i64,
    pub pitch: u8,
    pub spelling: Option<Spelling>,
    pub notation: Vec<Notation>,
}

/// One bar the item spans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// The bar's number in the song, from 1.
    pub number: i32,
    /// Where it starts and how long it is, in ticks from the item's start
    /// (the first may start before the item).
    pub start: i64,
    pub length: i64,
    /// Its meter: beats and the beat's note value.
    pub meter: (u32, u32),
    /// Where it starts and ends, seconds from the item's start.
    pub seconds: (f64, f64),
}

/// What a MIDI item's staff is engraved from.
#[derive(Debug, Clone, PartialEq)]
pub struct Staff {
    /// The track's name, as the staff is labelled.
    pub name: String,
    pub instrument: Instrument,
    pub bars: Vec<Bar>,
    pub notes: Vec<StaffNote>,
    /// Concert key signatures, by tick: sharps (negative: flats) and minor.
    pub keys: Vec<(i64, i8, bool)>,
    /// Notation at places, on no note (dynamics, words, hairpins).
    pub places: Vec<(i64, Notation)>,
    /// How long the item is, seconds.
    pub seconds: f64,
}

impl Staff {
    /// `midi`, an item at `position` seconds lasting `length`, on a track
    /// named `track`, its bars from `tempo`.
    pub fn of_item(midi: &MidiItem, (position, length): (f64, f64), tempo: &TempoMap, track: &str) -> Staff {
        let tpq = TICKS_PER_QUARTER as f64;
        let begin = tempo.beats_at(Seconds(position)).0;
        let end = tempo.beats_at(Seconds(position + length)).0;
        let tick_of = |beats: f64| ((beats - begin) * tpq).round() as i64;
        let seconds_of = |beats: f64| tempo.seconds_at(Beats(beats)).0 - position;
        let mut bars = Vec::new();
        let mut number = tempo.bar_at_beats(Beats(begin)).bar;
        loop {
            let start = tempo.beats_at_bar(BarPosition { bar: number, beat: 1, fraction: 0.0 }).0;
            if start >= end - 1e-6 {
                break;
            }
            let next = tempo.beats_at_bar(BarPosition { bar: number + 1, beat: 1, fraction: 0.0 }).0;
            let signature = tempo.signature_at(Seconds(tempo.seconds_at(Beats(start)).0 + 1e-6));
            bars.push(Bar {
                number,
                start: tick_of(start),
                length: tick_of(next) - tick_of(start),
                meter: (u32::from(signature.numerator), u32::from(signature.denominator)),
                seconds: (seconds_of(start), seconds_of(next)),
            });
            number += 1;
            if bars.len() > 4096 {
                break;
            }
        }
        let notes: Vec<StaffNote> = midi
            .notes
            .iter()
            .filter(|(_, note)| !note.muted)
            .map(|(id, note)| StaffNote { start: note.start, length: note.length, pitch: note.pitch, spelling: note.spelling, notation: midi.notation.get(id).cloned().unwrap_or_default() })
            .collect();
        let mut keys = Vec::new();
        let mut places = Vec::new();
        for event in midi.events.values() {
            match &event.body {
                Body::Key { sharps, minor } => keys.push((event.at, *sharps, *minor)),
                Body::Notation { notation } => places.push((event.at, notation.clone())),
                _ => {}
            }
        }
        keys.sort_by_key(|(at, _, _)| *at);
        places.sort_by_key(|(at, _)| *at);
        let pitches: Vec<u8> = notes.iter().map(|note| note.pitch).collect();
        Staff { name: track.to_owned(), instrument: Instrument::for_track(track, &pitches), bars, notes, keys, places, seconds: length }
    }
}
