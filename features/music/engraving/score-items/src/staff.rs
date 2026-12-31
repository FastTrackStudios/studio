//! A MIDI item as a staff's input: its notes and notation in ticks from the
//! item's start, its keys, and the bars it spans, each with its meter and
//! where it starts and ends in seconds from the item's start (the tempo
//! map's, so the engraving's barlines fall on the arrangement's grid
//! through every tempo and meter change).

use midi_item::{Body, MidiItem, Notation, Note, NoteId, TICKS_PER_QUARTER, Written};
use spelling::Spelling;
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

use crate::instrument::Instrument;

/// A note where it's written (as it sounds, unless its notation says
/// otherwise), in ticks from the item's start.
#[derive(Debug, Clone, PartialEq)]
pub struct StaffNote {
    pub id: NoteId,
    pub start: i64,
    pub length: i64,
    pub pitch: u8,
    pub spelling: Option<Spelling>,
    pub notation: Vec<Notation>,
}

impl StaffNote {
    /// `note` as `notation` says it's written.
    pub fn of(id: NoteId, note: &Note, notation: &[Notation]) -> StaffNote {
        let written = Written::of(note, notation);
        StaffNote {
            id,
            start: written.start,
            length: written.length,
            pitch: note.pitch,
            spelling: note.spelling,
            notation: notation.to_vec(),
        }
    }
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
    /// A chord chart's staff (the Master Rhythm): its Keyflow text, and
    /// for each bar the written bar that plays there (its section's index
    /// in the chart, its own in the section; none: a count-in). Empty for a
    /// part of notes.
    pub chart: Vec<Option<(usize, usize)>>,
    pub chart_text: Option<std::sync::Arc<str>>,
}

/// The shortest bar a staff has, ticks: a 64th note. Shorter is a sliver
/// a tempo point leaves at a barline, left out.
pub const SLIVER: i64 = TICKS_PER_QUARTER / 16;

/// The bars from `begin` to `end` quarter notes on `tempo`, ticks and
/// seconds from `position` seconds.
fn bars_of(tempo: &TempoMap, (position, length): (f64, f64)) -> Vec<Bar> {
    let tpq = TICKS_PER_QUARTER as f64;
    let begin = tempo.beats_at(Seconds(position)).0;
    let end = tempo.beats_at(Seconds(position + length)).0;
    let tick_of = |beats: f64| ((beats - begin) * tpq).round() as i64;
    let seconds_of = |beats: f64| tempo.seconds_at(Beats(beats)).0 - position;
    let mut bars = Vec::new();
    let mut number = tempo.bar_at_beats(Beats(begin)).bar;
    loop {
        let start = tempo
            .beats_at_bar(BarPosition {
                bar: number,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        if start >= end - 1e-6 {
            break;
        }
        let next = tempo
            .beats_at_bar(BarPosition {
                bar: number + 1,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        // A sliver, not a bar: a tempo point that sets the meter again a
        // hair past a barline (a song's start a few microseconds after its
        // count-in's end) leaves one no one reads.
        if tick_of(next) - tick_of(start) < SLIVER {
            number += 1;
            continue;
        }
        let signature = tempo.signature_at(Seconds(tempo.seconds_at(Beats(start)).0 + 1e-6));
        bars.push(Bar {
            number,
            start: tick_of(start),
            length: tick_of(next) - tick_of(start),
            meter: (signature.numerator, signature.denominator),
            seconds: (seconds_of(start), seconds_of(next)),
        });
        number += 1;
        if bars.len() > 4096 {
            break;
        }
    }
    bars
}

impl Staff {
    /// `midi`, an item at `position` seconds lasting `length`, on a track
    /// named `track`, its bars from `tempo`.
    pub fn of_item(midi: &MidiItem, (position, length): (f64, f64), tempo: &TempoMap, track: &str) -> Staff {
        let bars = bars_of(tempo, (position, length));
        let notes: Vec<StaffNote> = midi
            .notes
            .iter()
            .filter(|(_, note)| !note.muted)
            .map(|(id, note)| StaffNote::of(*id, note, midi.notation.get(id).map_or(&[][..], Vec::as_slice)))
            .collect();
        let pitches: Vec<u8> = notes.iter().map(|note| note.pitch).collect();
        Staff {
            bars,
            notes,
            seconds: length,
            ..Staff::blank(midi, Instrument::for_track(track, &pitches), track)
        }
    }

    /// `midi`'s keys and its notation on no note, for `instrument` on a
    /// track named `track`: a staff with no bars and no notes yet.
    pub fn blank(midi: &MidiItem, instrument: Instrument, track: &str) -> Staff {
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
        Staff {
            name: track.to_owned(),
            instrument,
            bars: Vec::new(),
            notes: Vec::new(),
            keys,
            places,
            seconds: 0.0,
            chart: Vec::new(),
            chart_text: None,
        }
    }

    /// The chord chart `text` as a Master Rhythm staff, for its item at
    /// `position` seconds lasting `length` on a track named `track`:
    /// `played` is each bar the chart plays, where it starts (quarter notes
    /// on `tempo`) and the written bar it is (section, bar in it).
    pub fn of_chart(
        text: std::sync::Arc<str>,
        played: &[(f64, usize, usize)],
        (position, length): (f64, f64),
        tempo: &TempoMap,
        track: &str,
    ) -> Staff {
        let bars = bars_of(tempo, (position, length));
        let chart = bars
            .iter()
            .map(|bar| {
                let at = tempo.beats_at(Seconds(position + bar.seconds.0)).0;
                played
                    .iter()
                    .find(|(start, _, _)| (start - at).abs() < 1e-3)
                    .map(|(_, section, measure)| (*section, *measure))
            })
            .collect();
        Staff {
            name: track.to_owned(),
            instrument: Instrument::plain(crate::instrument::StaffClef::Treble),
            bars,
            notes: Vec::new(),
            keys: Vec::new(),
            places: Vec::new(),
            seconds: length,
            chart,
            chart_text: Some(text),
        }
    }

    /// Whether it's a chord chart's staff.
    pub fn is_chart(&self) -> bool {
        !self.chart.is_empty()
    }

    /// Bars `from` to `to` (not including it) as a staff of their own, from
    /// the first's start: what a long item is engraved in, a piece at a
    /// time. A note held into the first bar starts there; the key in force
    /// there is its key.
    #[must_use]
    pub fn window(&self, from: usize, to: usize) -> Staff {
        let to = to.min(self.bars.len());
        let from = from.min(to);
        let Some(first) = self.bars.get(from) else {
            return Staff {
                bars: Vec::new(),
                notes: Vec::new(),
                places: Vec::new(),
                chart: Vec::new(),
                ..self.clone()
            };
        };
        let (base, base_seconds) = (first.start, first.seconds.0);
        let end = self.bars[to - 1].start + self.bars[to - 1].length;
        let bars: Vec<Bar> = self.bars[from..to]
            .iter()
            .map(|bar| Bar {
                start: bar.start - base,
                seconds: (bar.seconds.0 - base_seconds, bar.seconds.1 - base_seconds),
                ..*bar
            })
            .collect();
        let notes = self
            .notes
            .iter()
            .filter(|note| note.start < end && note.start + note.length > base)
            .map(|note| {
                let start = note.start.max(base);
                StaffNote {
                    start: start - base,
                    length: note.start + note.length - start,
                    ..note.clone()
                }
            })
            .collect();
        let mut keys: Vec<(i64, i8, bool)> = self
            .keys
            .iter()
            .rfind(|(at, _, _)| *at <= base)
            .map(|(_, sharps, minor)| (0, *sharps, *minor))
            .into_iter()
            .collect();
        keys.extend(
            self.keys
                .iter()
                .filter(|(at, _, _)| *at > base && *at < end)
                .map(|(at, sharps, minor)| (at - base, *sharps, *minor)),
        );
        let places = self
            .places
            .iter()
            .filter(|(at, _)| *at >= base && *at < end)
            .map(|(at, notation)| (at - base, notation.clone()))
            .collect();
        let chart = if self.chart.is_empty() {
            Vec::new()
        } else {
            self.chart[from..to].to_vec()
        };
        let seconds = bars.last().map_or(0.0, |bar| bar.seconds.1);
        Staff {
            name: self.name.clone(),
            instrument: self.instrument,
            bars,
            notes,
            keys,
            places,
            seconds,
            chart,
            chart_text: self.chart_text.clone(),
        }
    }
}
