//! A staff's notes as the part is written: the score model the engraver
//! lays out. Each bar of the item a measure; each voice's notes grouped
//! into chords, cut at the barlines with ties, written as the note values
//! (dotted or not, in a tuplet where the item says so) that add up to them;
//! the gaps rests (the first voice's: a voice above it only shows its
//! notes); transposing instruments written at their interval, spelt in
//! their written key; the item's notation as articulations, slurs,
//! dynamics, words and hairpins.

use std::collections::{BTreeMap, BTreeSet};

use finale_import::score::model::{
    AttrChange, BarStyle, Chord, Direction, DirectionKind, Event, Measure, Note, NoteTypeValue, Part, Rest, Score, Step, WrittenDuration,
    WrittenPitch,
};
use midi_item::{Notation, NotationKind, NoteId, TICKS_PER_QUARTER};
use spelling::{KeySignature, Letter, Spelling};

use crate::staff::{Staff, StaffNote};

/// The shortest note value written, ticks (a 64th); starts and lengths
/// are moved to it.
const GRID: i64 = TICKS_PER_QUARTER / 16;

/// Note values longest first, ticks, each with its type and dots.
const VALUES: [(i64, NoteTypeValue, u8); 13] = [
    (TICKS_PER_QUARTER * 6, NoteTypeValue::Whole, 1),
    (TICKS_PER_QUARTER * 4, NoteTypeValue::Whole, 0),
    (TICKS_PER_QUARTER * 3, NoteTypeValue::Half, 1),
    (TICKS_PER_QUARTER * 2, NoteTypeValue::Half, 0),
    (TICKS_PER_QUARTER * 3 / 2, NoteTypeValue::Quarter, 1),
    (TICKS_PER_QUARTER, NoteTypeValue::Quarter, 0),
    (TICKS_PER_QUARTER * 3 / 4, NoteTypeValue::Eighth, 1),
    (TICKS_PER_QUARTER / 2, NoteTypeValue::Eighth, 0),
    (TICKS_PER_QUARTER * 3 / 8, NoteTypeValue::Sixteenth, 1),
    (TICKS_PER_QUARTER / 4, NoteTypeValue::Sixteenth, 0),
    (TICKS_PER_QUARTER * 3 / 16, NoteTypeValue::ThirtySecond, 1),
    (TICKS_PER_QUARTER / 8, NoteTypeValue::ThirtySecond, 0),
    (TICKS_PER_QUARTER / 16, NoteTypeValue::SixtyFourth, 0),
];

/// `ticks` as note values that add up to it, longest first; a dotted value
/// only where it starts on a beat of its own undotted value (`at`, ticks
/// into the bar), so a syncopation reads as tied notes, not a dotted one
/// across the beat.
pub fn values_of(ticks: i64, at: i64) -> Vec<(i64, NoteTypeValue, u8)> {
    let mut out = Vec::new();
    let (mut left, mut at) = (ticks, at);
    while left >= GRID {
        let Some(value) = VALUES
            .iter()
            .find(|(len, _, dots)| *len <= left && (*dots == 0 || at % (len * 2 / 3) == 0))
        else {
            break;
        };
        out.push(*value);
        left -= value.0;
        at += value.0;
    }
    out
}

/// What a note's notation says of how it's written.
#[derive(Default)]
struct Marks {
    voice: u32,
    staff: Option<u8>,
    tuplet: Option<(u8, u8)>,
    slur_start: bool,
    slur_stop: bool,
    articulations: Vec<String>,
    dynamics: Vec<String>,
    words: Vec<String>,
}

fn marks_of(notation: &[Notation]) -> Marks {
    let mut marks = Marks {
        voice: 1,
        ..Marks::default()
    };
    let number = |n: &Notation, i: usize| n.values.get(i).and_then(|v| v.parse::<u32>().ok());
    for n in notation {
        match (n.kind, n.name.as_str()) {
            (NotationKind::Custom, "score.voice") => marks.voice = number(n, 0).unwrap_or(1).max(1),
            (NotationKind::Custom, "score.staff") => marks.staff = number(n, 0).map(|s| s.clamp(1, 2) as u8),
            (NotationKind::Custom, "score.tuplet") => {
                if let (Some(actual), Some(normal)) = (number(n, 0), number(n, 1))
                    && actual > 0
                    && normal > 0
                {
                    marks.tuplet = Some((actual as u8, normal as u8));
                }
            }
            (NotationKind::Custom, "score.slur") => match n.values.first().map(String::as_str) {
                Some("start") => marks.slur_start = true,
                Some("stop") => marks.slur_stop = true,
                _ => {}
            },
            (NotationKind::Articulation | NotationKind::Ornament, name) => marks.articulations.push(
                match name {
                    "marcato" => "strong-accent",
                    "portato" => "detached-legato",
                    "trill" => "trill-mark",
                    other => other,
                }
                .to_owned(),
            ),
            (NotationKind::Dynamic, name) => marks.dynamics.push(name.to_owned()),
            (NotationKind::Text, words) => marks.words.push(words.to_owned()),
            _ => {}
        }
    }
    marks
}

/// The concert key in force at `tick`.
fn key_at(staff: &Staff, tick: i64) -> KeySignature {
    let (sharps, minor) = staff
        .keys
        .iter()
        .take_while(|(at, _, _)| *at <= tick)
        .last()
        .or(staff.keys.first())
        .map_or((0, false), |(_, sharps, minor)| (*sharps, *minor));
    KeySignature::from_sharps(i32::from(sharps), minor)
}

/// The written key at `tick`: the concert one moved by the instrument's
/// interval; none on a percussion staff (its lines are sounds, not pitches).
fn written_key_at(staff: &Staff, tick: i64) -> KeySignature {
    if staff.instrument.clefs[0] == Some(crate::instrument::StaffClef::Percussion) {
        return KeySignature::from_sharps(0, false);
    }
    key_at(staff, tick).transposed(staff.instrument.written)
}

/// How a note is written: its spelling (as given, moved by the
/// instrument's interval; else as its written key spells it) and octave.
fn written_pitch(staff: &Staff, note: &StaffNote) -> WrittenPitch {
    let interval = staff.instrument.written;
    let midi = (i32::from(note.pitch) + interval.semitones).clamp(0, 127);
    let spelling = match note.spelling {
        Some(given) if given.names(note.pitch) => given.transposed(interval),
        _ => written_key_at(staff, note.start).spell(midi as u8),
    };
    let spelling = if spelling.names(midi as u8) {
        spelling
    } else {
        Spelling::plain(midi as u8, true)
    };
    let octave = (midi - spelling.letter.natural() - i32::from(spelling.accidental)).div_euclid(12) - 1;
    let step = match spelling.letter {
        Letter::C => Step::C,
        Letter::D => Step::D,
        Letter::E => Step::E,
        Letter::F => Step::F,
        Letter::G => Step::G,
        Letter::A => Step::A,
        Letter::B => Step::B,
    };
    WrittenPitch {
        step,
        alter: spelling.accidental,
        octave: octave as i8,
    }
}

/// Notes that sound together in one voice: one stem.
struct Group<'s> {
    start: i64,
    end: i64,
    staff: u8,
    voice: u32,
    tuplet: Option<(u8, u8)>,
    notes: Vec<&'s StaffNote>,
    marks: Marks,
}

fn snap(tick: i64) -> i64 {
    (tick as f64 / GRID as f64).round() as i64 * GRID
}

/// A triplet's notes move to the triplet grid rather than the 64th's.
fn snap_in(tick: i64, tuplet: Option<(u8, u8)>) -> i64 {
    match tuplet {
        Some((actual, normal)) if actual != normal => {
            let unit = GRID * i64::from(normal) * 4 / i64::from(actual).max(1);
            ((tick as f64 / unit as f64).round() as i64) * unit
        }
        _ => snap(tick),
    }
}

/// `staff`'s notes grouped into stems: by staff and voice, those starting
/// together one chord (its length the shortest of them).
fn groups(staff: &Staff) -> Vec<Group<'_>> {
    let two = staff.instrument.staves() == 2;
    let mut by: BTreeMap<(u8, u32, i64), Group<'_>> = BTreeMap::new();
    for note in &staff.notes {
        let marks = marks_of(&note.notation);
        let on = marks.staff.filter(|_| two).unwrap_or(if two && note.pitch < 60 { 2 } else { 1 });
        let start = snap_in(note.start, marks.tuplet);
        let end = snap_in(note.start + note.length, marks.tuplet).max(start + GRID);
        let group = by.entry((on, marks.voice, start)).or_insert_with(|| Group {
            start,
            end,
            staff: on,
            voice: marks.voice,
            tuplet: marks.tuplet,
            notes: Vec::new(),
            marks: Marks {
                voice: marks.voice,
                ..Marks::default()
            },
        });
        group.end = group.end.min(end);
        group.notes.push(note);
        let into = &mut group.marks;
        into.slur_start |= marks.slur_start;
        into.slur_stop |= marks.slur_stop;
        into.articulations.extend(marks.articulations);
        into.dynamics.extend(marks.dynamics);
        into.words.extend(marks.words);
    }
    let mut out: Vec<Group<'_>> = by.into_values().collect();
    // In one voice, a stem ends where the next begins.
    for i in 1..out.len() {
        let (before, after) = out.split_at_mut(i);
        let (last, next) = (before.last_mut().expect("one before"), &after[0]);
        if (last.staff, last.voice) == (next.staff, next.voice) && last.end > next.start {
            last.end = next.start.max(last.start + GRID);
        }
    }
    for group in &mut out {
        group.notes.sort_by_key(|note| note.pitch);
        group.marks.articulations.sort();
        group.marks.articulations.dedup();
    }
    out
}

/// One measure's events and directions, built bar by bar.
struct Building {
    measures: Vec<Measure>,
}

/// The score the engraver lays out: [`score`] with each staff's voices on
/// one rhythm, since a staff is drawn with one. Where two voices differ, a
/// note held through another's start is written as notes tied together.
pub fn drawn(staff: &Staff) -> Score {
    let mut score = score(staff);
    let staves = staff.instrument.staves();
    for measure in score.parts.iter_mut().flat_map(|part| &mut part.measures) {
        for on in 1..=staves {
            on_one_rhythm(measure, on);
        }
    }
    score
}

/// The voices of `measure` on staff `on` made one, if they differ.
fn on_one_rhythm(measure: &mut Measure, on: u8) {
    let chords: Vec<Chord> = measure
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) if chord.staff == on => Some(chord.clone()),
            _ => None,
        })
        .collect();
    let rhythm = |voice: u32| -> Vec<(u32, u32)> {
        let own = chords.iter().filter(|chord| chord.voice == voice);
        own.map(|chord| (chord.tick, chord.duration)).collect()
    };
    let voices: BTreeSet<u32> = chords.iter().map(|chord| chord.voice).collect();
    let Some(first) = voices.first().copied() else { return };
    if voices.iter().all(|voice| rhythm(*voice) == rhythm(first)) {
        return;
    }
    let mut times: Vec<u32> = chords.iter().flat_map(|chord| [chord.tick, chord.tick + chord.duration]).collect();
    times.sort_unstable();
    times.dedup();
    let mut events: Vec<Event> = Vec::new();
    let mut silent = 0;
    for span in times.windows(2) {
        let (from, to) = (span[0], span[1]);
        let sounding: Vec<&Chord> = chords
            .iter()
            .filter(|chord| chord.tick <= from && chord.tick + chord.duration >= to)
            .collect();
        if sounding.is_empty() {
            continue;
        }
        if from > silent {
            rest_events(&mut events, (i64::from(silent), i64::from(from - silent)), (on, first));
        }
        silent = to;
        // Written in the tuplet of one that starts or is held here.
        let tuplet = sounding.iter().find_map(|chord| chord.written.tuplet);
        for piece in pieces_of((i64::from(from), i64::from(to - from)), tuplet) {
            let mut chord = Chord {
                notes: Vec::new(),
                slur_start: false,
                slur_stop: false,
                articulations: Default::default(),
                ..sounding[0].clone()
            };
            (chord.tick, chord.duration, chord.voice, chord.written) = (piece.tick as u32, piece.sounding as u32, first, piece.written);
            for source in &sounding {
                let (starts, ends) = (
                    source.tick == chord.tick,
                    source.tick + source.duration == chord.tick + chord.duration,
                );
                chord.notes.extend(source.notes.iter().map(|note| Note {
                    tie_stop: note.tie_stop || !starts,
                    tie_start: note.tie_start || !ends,
                    ..note.clone()
                }));
                if starts {
                    chord.slur_start |= source.slur_start;
                    chord.articulations.extend(source.articulations.iter().cloned());
                }
                chord.slur_stop |= ends && source.slur_stop;
            }
            chord.notes.sort_by_key(|note| note.pitch.midi());
            events.push(Event::Chord(chord));
        }
    }
    if silent < measure.len_ticks {
        rest_events(&mut events, (i64::from(silent), i64::from(measure.len_ticks - silent)), (on, first));
    }
    measure.events.retain(|event| match event {
        Event::Chord(chord) => chord.staff != on,
        Event::Rest(rest) => rest.staff != on,
    });
    measure.events.extend(events);
    measure.events.sort_by_key(|event| (event.voice(), event.tick()));
}

/// The notes written at `tick` of bar `bar` on staff `on`, lowest first:
/// what a notehead the engraver drew there is.
pub fn notes_at(staff: &Staff, (bar, tick): (usize, u32), on: u8) -> Vec<NoteId> {
    let Some(bar) = staff.bars.get(bar) else { return Vec::new() };
    let at = bar.start + i64::from(tick);
    let mut notes: Vec<(i32, NoteId)> = groups(staff)
        .iter()
        .filter(|group| group.staff == on && group.start.max(bar.start) <= at && at < group.end)
        .flat_map(|group| &group.notes)
        .map(|note| (height_of(&written_pitch(staff, note)), note.id))
        .collect();
    notes.sort_unstable();
    notes.into_iter().map(|(_, id)| id).collect()
}

/// How high a written note is, in letters from C of octave 0.
fn height_of(pitch: &WrittenPitch) -> i32 {
    let letter = match pitch.step {
        Step::C => 0,
        Step::D => 1,
        Step::E => 2,
        Step::F => 3,
        Step::G => 4,
        Step::A => 5,
        Step::B => 6,
    };
    i32::from(pitch.octave) * 7 + letter
}

/// How high `note` of `staff` is written, in letters from C of octave 0.
pub fn height(staff: &Staff, note: &StaffNote) -> i32 {
    height_of(&written_pitch(staff, note))
}

/// The pitch that sounds for a note written `height` letters above C of
/// octave 0 at `tick`, with the accidental its key gives that letter.
/// None past the ends of the keyboard.
pub fn pitch_at(staff: &Staff, height: i32, tick: i64) -> Option<u8> {
    let letter = Letter::at(height);
    let accidental = written_key_at(staff, tick).accidental_on(letter);
    let written = (height.div_euclid(7) + 1) * 12 + letter.natural() + i32::from(accidental);
    u8::try_from(written - staff.instrument.written.semitones)
        .ok()
        .filter(|pitch| *pitch < 128)
}

/// The part as it's written: a measure a bar of `staff`, each voice on its
/// own rhythm.
pub fn score(staff: &Staff) -> Score {
    let staves = staff.instrument.staves();
    let mut building = Building {
        measures: staff
            .bars
            .iter()
            .map(|bar| Measure {
                number: bar.number.to_string(),
                divisions: TICKS_PER_QUARTER as u32,
                len_ticks: bar.length.max(1) as u32,
                barline: BarStyle::Regular,
                ..Measure::default()
            })
            .collect(),
    };
    // Clef, key and meter where the item starts, and wherever they change.
    let mut last_key = None;
    let mut last_meter = None;
    for (i, bar) in staff.bars.iter().enumerate() {
        let key = written_key_at(staff, bar.start.max(0)).sharps() as i8;
        let mut change = AttrChange {
            tick: 0,
            divisions: Some(TICKS_PER_QUARTER as u32),
            ..AttrChange::default()
        };
        if i == 0 {
            change.staves = Some(staves);
            change.clefs = staff
                .instrument
                .clefs
                .iter()
                .enumerate()
                .filter_map(|(n, clef)| Some((n as u8 + 1, (*clef)?.model())))
                .collect();
        }
        if last_key != Some(key) {
            change.key_fifths = Some(key);
            last_key = Some(key);
        }
        if last_meter != Some(bar.meter) {
            change.time = Some(bar.meter);
            last_meter = Some(bar.meter);
        }
        building.measures[i].attributes.push(change);
    }
    let groups = groups(staff);
    // Each staff's first voice carries the rests.
    let first_voice: BTreeMap<u8, u32> = groups.iter().fold(BTreeMap::new(), |mut first, group| {
        let voice = first.entry(group.staff).or_insert(group.voice);
        *voice = (*voice).min(group.voice);
        first
    });
    for (b, bar) in staff.bars.iter().enumerate() {
        let (bar_start, bar_end) = (bar.start, bar.start + bar.length);
        let measure = &mut building.measures[b];
        for on in 1..=staves {
            let voice_one = first_voice.get(&on).copied().unwrap_or(1);
            let mut cursor = bar_start;
            let mut any = false;
            for group in groups.iter().filter(|g| g.staff == on && g.end > bar_start && g.start < bar_end) {
                let (from, to) = (group.start.max(bar_start), group.end.min(bar_end));
                if group.voice == voice_one {
                    if from > cursor {
                        rests(measure, (cursor - bar_start, from - cursor), (on, group.voice));
                    }
                    cursor = cursor.max(to);
                }
                any = true;
                chord_pieces(
                    staff,
                    measure,
                    group,
                    (from - bar_start, to - from),
                    (group.start < bar_start, group.end > bar_end),
                );
            }
            if !any {
                measure.events.push(Event::Rest(Rest {
                    tick: 0,
                    duration: bar.length.max(1) as u32,
                    voice: voice_one,
                    staff: on,
                    written: WrittenDuration {
                        note_type: Some(NoteTypeValue::Whole),
                        dots: 0,
                        tuplet: None,
                    },
                    measure_rest: true,
                }));
            } else if cursor < bar_end {
                rests(measure, (cursor - bar_start, bar_end - cursor), (on, voice_one));
            }
        }
        // Notation at places in this bar, on the top staff.
        for (at, notation) in staff.places.iter().filter(|(at, _)| *at >= bar_start && *at < bar_end) {
            let tick = (*at - bar_start) as u32;
            let kind = match (notation.kind, notation.name.as_str()) {
                (NotationKind::Dynamic, name) => Some(DirectionKind::Dynamic(name.to_owned())),
                (NotationKind::Text, words) => Some(DirectionKind::Words(words.to_owned())),
                (NotationKind::Custom, "score.wedge") => match notation.values.first().map(String::as_str) {
                    Some("crescendo") => Some(DirectionKind::WedgeStart { crescendo: true }),
                    Some("diminuendo") => Some(DirectionKind::WedgeStart { crescendo: false }),
                    Some("stop") => Some(DirectionKind::WedgeStop),
                    _ => None,
                },
                _ => None,
            };
            if let Some(kind) = kind {
                measure.directions.push(Direction { tick, kind });
            }
        }
        measure.events.sort_by_key(|event| (event.voice(), event.tick()));
        measure.directions.sort_by_key(|direction| direction.tick);
    }
    Score {
        parts: vec![Part {
            id: "P1".into(),
            name: staff.name.clone(),
            abbreviation: None,
            staves,
            transpose: None,
            measures: building.measures,
        }],
        ..Score::default()
    }
}

/// Rests filling `length` ticks from `at` into the bar.
fn rests(measure: &mut Measure, span: (i64, i64), on: (u8, u32)) {
    rest_events(&mut measure.events, span, on);
}

fn rest_events(events: &mut Vec<Event>, (at, length): (i64, i64), (staff, voice): (u8, u32)) {
    let mut tick = at;
    for (len, note_type, dots) in values_of(length, at) {
        events.push(Event::Rest(Rest {
            tick: tick as u32,
            duration: len as u32,
            voice,
            staff,
            written: WrittenDuration {
                note_type: Some(note_type),
                dots,
                tuplet: None,
            },
            measure_rest: false,
        }));
        tick += len;
    }
}

/// A group's part in one bar (`at` and `length` ticks into it), written as
/// note values tied together; tied in from the bar before and on to the
/// next where it crosses the barline. Its marks go on its first piece (an
/// ending slur on its last).
fn chord_pieces(staff: &Staff, measure: &mut Measure, group: &Group<'_>, (at, length): (i64, i64), (tied_in, tied_on): (bool, bool)) {
    let pitches: Vec<WrittenPitch> = group.notes.iter().map(|note| written_pitch(staff, note)).collect();
    let pieces = pieces_of((at, length), group.tuplet);
    let count = pieces.len();
    for (n, Value { tick, sounding, written }) in pieces.into_iter().enumerate() {
        let (first, last) = (n == 0, n + 1 == count);
        let tie_stop = !first || tied_in;
        let tie_start = !last || tied_on;
        let mut chord = Chord {
            tick: tick as u32,
            duration: sounding as u32,
            voice: group.voice,
            staff: group.staff,
            written,
            grace: false,
            notes: pitches
                .iter()
                .map(|pitch| Note {
                    pitch: *pitch,
                    tie_start,
                    tie_stop,
                    accidental: None,
                })
                .collect(),
            slur_start: first && !tied_in && group.marks.slur_start,
            slur_stop: last && !tied_on && group.marks.slur_stop,
            articulations: Default::default(),
            articulation_above: Default::default(),
        };
        if first && !tied_in {
            chord.articulations = group.marks.articulations.iter().cloned().collect();
            for dynamic in &group.marks.dynamics {
                measure.directions.push(Direction {
                    tick: tick as u32,
                    kind: DirectionKind::Dynamic(dynamic.clone()),
                });
            }
            for words in &group.marks.words {
                measure.directions.push(Direction {
                    tick: tick as u32,
                    kind: DirectionKind::Words(words.clone()),
                });
            }
        }
        measure.events.push(Event::Chord(chord));
    }
}

/// One of the note values a length is written as: where it starts in its
/// bar and how long it sounds, ticks.
struct Value {
    tick: i64,
    sounding: i64,
    written: WrittenDuration,
}

/// `length` ticks from `at` into a bar as note values, at least one; in a
/// tuplet, at their nominal values.
fn pieces_of((at, length): (i64, i64), tuplet: Option<(u8, u8)>) -> Vec<Value> {
    let (actual, normal) = tuplet.map_or((1, 1), |(a, n)| (i64::from(a).max(1), i64::from(n).max(1)));
    let mut values = values_of(length * actual / normal, at * actual / normal);
    if values.is_empty() {
        values.push((GRID, NoteTypeValue::SixtyFourth, 0));
    }
    let mut tick = at;
    let value = |(len, note_type, dots): (i64, NoteTypeValue, u8)| {
        let sounding = (len * normal / actual).max(1);
        let value = Value {
            tick,
            sounding,
            written: WrittenDuration {
                note_type: Some(note_type),
                dots,
                tuplet: tuplet.filter(|(a, n)| a != n),
            },
        };
        tick += sounding;
        value
    };
    values.into_iter().map(value).collect()
}

#[cfg(test)]
#[path = "written_tests.rs"]
mod tests;
