//! A chart laid on an exact clock: every bar, what sounds in it and what is
//! written over it, each at its own tick.
//!
//! The chart's own lengths are rounded to a thousandth of a beat and have
//! its pushes and pulls worked into them; here every time is exact
//! ([`crate::rhythm`]) and a chord has both the beat it's written on and
//! where it's heard.

use std::collections::BTreeMap;

use chord_chart::chart::melody::{Melody, MelodyNote};
use chord_chart::chart::notations::{Hairpin, StaffText};
use chord_chart::chart::track::TrackType;
use chord_chart::chart::types::{ChordInstance, Measure, RhythmElement};
use chord_chart::chart::{ChartClef, Command, Feel, RoadSign};
use chord_chart::key::{DiatonicMode, ScaleMode};
use chord_chart::{Chart, ChartSection, ChordRhythm, Key, SectionType};
use spelling::{KeySignature, Spelling};

pub use crate::rhythm::{QUARTER, Ticks};
use crate::rhythm::{bar_length, compound, exact};

/// A chart on the clock.
pub struct Score<'c> {
    pub chart: &'c Chart,
    pub bars: Vec<Bar<'c>>,
    /// The tempo it starts at, in quarters a minute.
    pub tempo: Option<f64>,
    /// How many verses its lyrics have.
    pub verses: usize,
    /// What the chart has that no score can hold.
    pub losses: Vec<String>,
    /// What is written another way.
    pub notes: Vec<String>,
}

/// One bar.
#[derive(Debug)]
pub struct Bar<'c> {
    /// Its section, and its place there, from 0.
    pub section: usize,
    pub index: usize,
    pub measure: &'c Measure,
    /// The number printed at it: 1 is the first bar after the count-in.
    pub number: i64,
    pub counts_in: bool,
    /// Where it starts, from the chart's first bar.
    pub at: Ticks,
    pub length: Ticks,
    /// Its own: a pickup's is as short as it is.
    pub meter: (u8, u8),
    /// The one written at it: a pickup's is of the bars it leads into.
    pub shown: (u8, u8),
    /// Not one of the bars counted.
    pub pickup: bool,
    /// The section that opens with it.
    pub opens: Option<&'c ChartSection>,
    pub key: Option<&'c Key>,
    pub clef: ChartClef,
    /// Tempo changes in it: where, and the beats a minute.
    pub tempos: Vec<(Ticks, f64)>,
    /// The chords heard to start in it.
    pub chords: Vec<Sounding<'c>>,
    /// Its rhythm, end to end: a chord's strokes, rests and spaces.
    pub strokes: Vec<Stroke>,
    /// Its melody lanes.
    pub voices: Vec<Vec<Tone>>,
    /// Its words.
    pub sung: Vec<Sung>,
}

/// A chord where it's heard.
#[derive(Debug, Clone)]
pub struct Sounding<'c> {
    pub chord: &'c ChordInstance,
    pub key: Option<&'c Key>,
    /// Its own bar is written `%`, which may not be the bar it's heard in.
    pub simile: bool,
    /// From the start of the bar it's heard in.
    pub start: Ticks,
    /// Until the next one, or a rest: past the bar's end when it's held over it.
    pub end: Ticks,
}

/// What a stroke is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Chord,
    Rest,
    /// Nothing written: the time only.
    Space,
}

/// One written stroke of a bar's rhythm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stroke {
    pub start: Ticks,
    pub end: Ticks,
    pub kind: Kind,
    /// One of a chord's plain beats (`D //`), not a note value of its own.
    pub beat: bool,
    /// Held into the next stroke.
    pub tied: bool,
    /// The marks on it, where its chord starts.
    pub marks: Vec<Command>,
}

/// What a melody's note is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    /// Its pitches, the lowest written first.
    Pitches(Vec<(Spelling, u8)>),
    /// A rhythm slash.
    Slash,
    Rest,
    Space,
}

/// One note of a melody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tone {
    pub start: Ticks,
    pub end: Ticks,
    pub head: Head,
    pub tied_from: bool,
    pub tied: bool,
    /// The pitches it holds from the note before, and into the next: some
    /// of a chord's may be new, or stop.
    pub held_from: Vec<(Spelling, u8)>,
    pub held_on: Vec<(Spelling, u8)>,
    /// How many notes in the time of how many, when it's in a tuplet.
    pub tuplet: Option<(u8, u8)>,
    /// Tied, with no note after it to be tied to.
    pub rings: bool,
    pub slur_starts: bool,
    pub slur_stops: bool,
    /// A beam written by hand begins on it, and ends on it.
    pub beam: (bool, bool),
    pub marks: Vec<String>,
    /// A cue: another player's line, to read and not to play.
    pub cue: bool,
}

/// A syllable, or several words sung from one place.
#[derive(Debug, Clone, PartialEq)]
pub struct Sung {
    pub at: Ticks,
    /// Which verse, from 1.
    pub verse: usize,
    pub text: String,
    /// It goes on a word begun before it.
    pub continues: bool,
    /// The word goes on after it.
    pub hyphen: bool,
    /// Held: a line is drawn from it.
    pub held: bool,
    /// The last of its line.
    pub ends_line: bool,
}

/// The beat a tempo counts in `meter`: a dotted quarter in 6/8, 9/8 and
/// 12/8, else a quarter.
#[must_use]
pub const fn beat(meter: (u8, u8)) -> Ticks {
    if compound(meter) { QUARTER * 3 / 2 } else { QUARTER }
}

/// `key`'s signature, and MusicXML's word for its mode.
#[must_use]
pub fn signature(key: &Key) -> Option<(i8, &'static str)> {
    let tonic = Spelling::parse(&key.root().name)?;
    let major = KeySignature::new(tonic, false).sharps();
    let (name, from_major) = match key.mode {
        ScaleMode::Diatonic(DiatonicMode::Ionian) => ("major", 0),
        ScaleMode::Diatonic(DiatonicMode::Dorian) => ("dorian", -2),
        ScaleMode::Diatonic(DiatonicMode::Phrygian) => ("phrygian", -4),
        ScaleMode::Diatonic(DiatonicMode::Lydian) => ("lydian", 1),
        ScaleMode::Diatonic(DiatonicMode::Mixolydian) => ("mixolydian", -1),
        ScaleMode::Diatonic(DiatonicMode::Locrian) => ("locrian", -5),
        ScaleMode::Diatonic(DiatonicMode::Aeolian) | ScaleMode::HarmonicMinor(_) | ScaleMode::MelodicMinor(_) => ("minor", -3),
    };
    i8::try_from((major + from_major).clamp(-7, 7)).ok().map(|fifths| (fifths, name))
}

impl<'c> Score<'c> {
    /// `chart` on the clock.
    #[must_use]
    pub fn of(chart: &'c Chart) -> Score<'c> {
        let mut score = Score {
            chart,
            bars: bars(chart),
            tempo: chart.opening_tempo().map(|tempo| tempo.bpm),
            verses: 0,
            losses: Vec::new(),
            notes: Vec::new(),
        };
        score.place_keys();
        score.place_tempos();
        score.place_chords();
        score.place_melodies();
        score.place_lyrics();
        score
    }

    /// The bar `index` of section `section`, or the next one there is.
    fn bar_from(&self, section: usize, index: usize) -> Option<usize> {
        self.bars.iter().position(|bar| (bar.section, bar.index) >= (section, index))
    }

    fn place_keys(&mut self) {
        let mut changes: BTreeMap<usize, &'c Key> = BTreeMap::new();
        for change in &self.chart.key_changes {
            let place = change.position.total_duration;
            let index = usize::try_from(place.measure).unwrap_or(0);
            if let Some(bar) = self.bar_from(change.section_index, index) {
                changes.insert(bar, &change.to_key);
                if place.beat > 0 {
                    self.notes.push(format!(
                        "The change to {} inside bar {} is written at the bar's start",
                        change.to_key.name(),
                        self.bars[bar].number
                    ));
                }
            }
        }
        let mut key = self.chart.initial_key.as_ref();
        for (at, bar) in self.bars.iter_mut().enumerate() {
            key = changes.get(&at).copied().or(key);
            bar.key = key;
        }
    }

    fn place_tempos(&mut self) {
        for change in &self.chart.tempo_changes {
            let place = change.position.total_duration;
            let index = usize::try_from(place.measure).unwrap_or(0);
            let Some(mut bar) = self.bar_from(change.section_index, index) else {
                continue;
            };
            let meter = self.bars[bar].meter;
            let mut at = 0;
            // Written after its bar's last beat, it's the next bar's.
            if (self.bars[bar].section, self.bars[bar].index) == (change.section_index, index) {
                at = exact(f64::from(place.beat) + f64::from(place.subdivision) / 1000.0) * 4 / i64::from(meter.1);
                if at >= self.bars[bar].length {
                    (bar, at) = (bar + 1, 0);
                }
            }
            if let Some(bar) = self.bars.get_mut(bar) {
                bar.tempos.push((at, change.to_tempo.bpm));
            }
        }
    }

    fn place_chords(&mut self) {
        let mut strokes: Vec<Stroke> = Vec::new();
        let mut chords: Vec<Sounding<'c>> = Vec::new();
        let written = chart_midi::written_bars(self.chart);
        for (k, bar) in self.bars.iter().enumerate() {
            let sounds = chart_midi::sounds(self.chart, &written, k);
            let ends: Vec<Ticks> = sounds.iter().skip(1).map(|next| exact(next.written)).chain([bar.length]).collect();
            for ((element, heard), end) in bar.measure.rhythm_elements.iter().zip(&sounds).zip(ends) {
                let place = Place {
                    written: bar.at + exact(heard.written),
                    written_end: bar.at + end,
                    start: (bar.at + exact(heard.start)).max(0),
                    end: bar.at + exact(heard.end),
                };
                match element {
                    RhythmElement::Chord(chord) if chord.full_symbol == "s" => strokes.push(silence(&place, Kind::Space)),
                    RhythmElement::Rest(rest) => {
                        let mut stroke = silence(&place, Kind::Rest);
                        stroke.marks.extend(rest.fermata.then_some(Command::Fermata));
                        strokes.push(stroke);
                    }
                    RhythmElement::Space(_) => strokes.push(silence(&place, Kind::Space)),
                    RhythmElement::Chord(chord) => {
                        chords.push(Sounding {
                            chord,
                            key: self.chart.key_of(bar.section, bar.index, chord),
                            simile: bar.measure.simile,
                            start: place.start,
                            end: place.end,
                        });
                        strike(chord, &place, bar.meter, &mut strokes);
                    }
                }
            }
        }
        self.give_strokes(strokes);
        for sounding in chords {
            let bar = self.bars.partition_point(|bar| bar.at <= sounding.start).saturating_sub(1);
            if let Some(bar) = self.bars.get_mut(bar) {
                bar.chords.push(Sounding {
                    start: sounding.start - bar.at,
                    end: sounding.end - bar.at,
                    ..sounding
                });
            }
        }
        for bar in &mut self.bars {
            bar.chords.sort_by_key(|sounding| sounding.start);
        }
    }

    /// Each bar's strokes: cut at the barlines, end to end.
    fn give_strokes(&mut self, mut strokes: Vec<Stroke>) {
        strokes.sort_by_key(|stroke| stroke.start);
        // A rest gives way to the push after it.
        for at in 1..strokes.len() {
            let next = strokes[at].start;
            let before = &mut strokes[at - 1];
            before.end = before.end.min(next.max(before.start));
        }
        for bar in &mut self.bars {
            let (from, to) = (bar.at, bar.at + bar.length);
            let mut at = 0;
            let first = strokes.partition_point(|stroke| stroke.end <= from);
            for stroke in strokes[first.min(strokes.len())..].iter().take_while(|stroke| stroke.start < to) {
                let (start, end) = ((stroke.start - from).max(at), stroke.end.min(to) - from);
                if end <= start {
                    continue;
                }
                if start > at {
                    bar.strokes.push(blank(at, start, &bar.strokes));
                }
                bar.strokes.push(Stroke {
                    start,
                    end,
                    tied: stroke.tied || (stroke.kind == Kind::Chord && stroke.end > to),
                    marks: if stroke.start >= from { stroke.marks.clone() } else { Vec::new() },
                    ..*stroke
                });
                at = end;
            }
            if at < bar.length {
                bar.strokes.push(blank(at, bar.length, &bar.strokes));
            }
        }
        // A tie into silence is none.
        let mut sounds_next = false;
        for bar in self.bars.iter_mut().rev() {
            for stroke in bar.strokes.iter_mut().rev() {
                stroke.tied &= sounds_next;
                sounds_next = stroke.kind == Kind::Chord;
            }
        }
    }

    fn place_melodies(&mut self) {
        let mut cut = 0;
        let chart = self.chart;
        for bar in &mut self.bars {
            let (section, index) = (bar.section, bar.index);
            let whole = QUARTER as f64 * 4.0 / f64::from(bar.meter.1);
            let key_at = |at: Ticks| chart.key_at(section, index, at as f64 / whole);
            let mut lanes: BTreeMap<u8, Vec<Tone>> = BTreeMap::new();
            for melody in &bar.measure.melodies {
                let lane = lanes.entry(melody.voice).or_default();
                let from = lane.last().map_or(0, |tone| tone.end);
                lane.extend(tones(melody, from, key_at));
            }
            for lane in lanes.values_mut() {
                let whole = lane.len();
                lane.retain(|tone| tone.start < bar.length);
                cut += whole - lane.len();
                if let Some(last) = lane.last_mut() {
                    last.end = last.end.min(bar.length);
                }
                let end = lane.last().map_or(0, |tone| tone.end);
                if end < bar.length {
                    let cue = lane.last().is_some_and(|tone| tone.cue);
                    lane.push(Tone {
                        cue,
                        ..silent_tone(end, bar.length)
                    });
                }
            }
            bar.voices = lanes.into_values().filter(|lane| !lane.is_empty()).collect();
        }
        self.join_ties();
        if cut > 0 {
            self.losses
                .push(crate::said("Melody notes past the end of their bar", cut, "left out"));
        }
        let sung = self
            .chart
            .sections
            .iter()
            .flat_map(|section| section.melody_tracks())
            .filter(|track| track.melody.is_some())
            .count();
        if sung > 0 {
            self.losses.push(crate::said(
                "Vocal lanes (`voice` blocks)",
                sung,
                "only melodies written in the bars are written out",
            ));
        }
    }

    /// Every tie's two ends said, or that it has only the one.
    fn join_ties(&mut self) {
        let voices = self.bars.iter().map(|bar| bar.voices.len()).max().unwrap_or(0);
        for voice in 0..voices {
            let lane = self.bars.iter_mut().flat_map(|bar| {
                let at = bar.at;
                bar.voices.get_mut(voice).into_iter().flatten().map(move |tone| (at, tone))
            });
            let mut before: Option<(Ticks, &mut Tone)> = None;
            for (at, tone) in lane {
                let meets = before
                    .as_ref()
                    .is_some_and(|(ends, last)| last.tied && *ends == at + tone.start && share_a_pitch(&last.head, &tone.head));
                tone.tied_from = meets;
                if let Some((_, last)) = before {
                    last.rings = last.tied && !meets;
                    if meets {
                        tone.held_from = shared(&last.head, &tone.head);
                        last.held_on.clone_from(&tone.held_from);
                    }
                }
                before = Some((at + tone.end, tone));
            }
            if let Some((_, last)) = before {
                last.rings = last.tied;
            }
        }
    }

    fn place_lyrics(&mut self) {
        let mut without_place = 0;
        for (section, written) in self.chart.sections.iter().enumerate() {
            let lines = written
                .tracks
                .iter()
                .filter(|track| track.track_type == TrackType::Lyrics)
                .filter_map(|track| track.lyrics.as_ref());
            let (timed, untimed): (Vec<_>, Vec<_>) = lines.partition(|line| line.timed);
            without_place += untimed.iter().filter(|line| !line.syllables.is_empty()).count();
            self.verses = self.verses.max(timed.len());
            let Some(first) = self.bars.iter().position(|bar| bar.section == section) else {
                continue;
            };
            for (verse, line) in (1..).zip(timed) {
                let mut last: Option<(usize, usize)> = None;
                let mut continues = false;
                for syllable in &line.syllables {
                    let Some(bar) = self
                        .bars
                        .get_mut(first + syllable.measure_index)
                        .filter(|bar| bar.section == section)
                    else {
                        continue;
                    };
                    if syllable.text == "_" {
                        if let Some((bar, at)) = last {
                            let word = &mut self.bars[bar].sung[at];
                            word.held = true;
                            word.ends_line = syllable.line_break_after;
                        }
                        continue;
                    }
                    let at = exact(f64::from(syllable.beat)) * 4 / i64::from(bar.meter.1);
                    // A hyphen inside a syllable is kept from the lane as one that never breaks.
                    let text = syllable.text.replace('\u{2011}', "-");
                    match bar.sung.last_mut().filter(|before| before.at == at && before.verse == verse) {
                        // Sung from one place: one text under one note.
                        Some(before) => {
                            if !before.hyphen {
                                before.text.push(' ');
                            }
                            before.text.push_str(&text);
                            before.hyphen = syllable.hyphen_after;
                            before.ends_line = syllable.line_break_after;
                        }
                        None => {
                            bar.sung.push(Sung {
                                at,
                                verse,
                                text,
                                continues,
                                hyphen: syllable.hyphen_after,
                                held: false,
                                ends_line: syllable.line_break_after,
                            });
                        }
                    }
                    continues = syllable.hyphen_after;
                    last = Some((first + syllable.measure_index, bar.sung.len() - 1));
                }
            }
        }
        if without_place > 0 {
            self.losses.push(crate::said(
                "Lines of lyrics that name no beat (`[lyrics]` without `@` places)",
                without_place,
                "left out",
            ));
        }
    }

    /// Whether any bar has a melody.
    #[must_use]
    pub fn has_melody(&self) -> bool {
        self.bars.iter().any(|bar| !bar.voices.is_empty())
    }
}

/// Where a chord or rest is written and heard, from the chart's first bar.
struct Place {
    written: Ticks,
    written_end: Ticks,
    start: Ticks,
    end: Ticks,
}

fn bars(chart: &Chart) -> Vec<Bar<'_>> {
    let counted: usize = chart
        .sections
        .iter()
        .filter(|section| section.section.section_type == SectionType::CountIn)
        .map(|section| section.measures().len())
        .sum();
    let mut number = 1 - i64::try_from(counted).unwrap_or(0);
    let mut at = 0;
    let mut out = Vec::new();
    let plain = chart.clef();
    for (section, written) in chart.sections.iter().enumerate() {
        for (index, measure) in written.measures().iter().enumerate() {
            let meter = if measure.time_signature.0 == 0 || !measure.time_signature.1.is_power_of_two() {
                (4, 4)
            } else {
                measure.time_signature
            };
            let length = bar_length(meter);
            let pickup = measure.pickup.is_some();
            if pickup {
                // It has the number of the bar before it: 0 before bar 1.
                number -= 1;
            }
            out.push(Bar {
                section,
                index,
                measure,
                number,
                counts_in: written.section.section_type == SectionType::CountIn,
                at,
                length,
                meter,
                shown: measure.pickup.unwrap_or(meter),
                pickup,
                opens: (index == 0).then_some(written),
                key: None,
                clef: written.clef.unwrap_or(plain),
                tempos: Vec::new(),
                chords: Vec::new(),
                strokes: Vec::new(),
                voices: Vec::new(),
                sung: Vec::new(),
            });
            number += 1;
            at += length;
        }
    }
    out
}

fn silence(place: &Place, kind: Kind) -> Stroke {
    Stroke {
        start: place.written,
        end: place.end,
        kind,
        beat: false,
        tied: false,
        marks: Vec::new(),
    }
}

/// Time a bar says nothing about: its last chord's, when it has one that
/// rings, else a rest (a space after a space).
fn blank(start: Ticks, end: Ticks, before: &[Stroke]) -> Stroke {
    let kind = match before.last() {
        Some(last) if last.beat => Kind::Chord,
        Some(last) if last.kind == Kind::Space => Kind::Space,
        _ => Kind::Rest,
    };
    Stroke {
        start,
        end,
        kind,
        beat: kind == Kind::Chord,
        tied: false,
        marks: Vec::new(),
    }
}

/// A chord's strokes: its beats, or the one note value it's written with;
/// pushed or pulled, the piece before or after the beat tied to the rest.
fn strike(chord: &ChordInstance, place: &Place, meter: (u8, u8), out: &mut Vec<Stroke>) {
    let (beats, tied) = match &chord.rhythm {
        ChordRhythm::Explicit(value) => (false, value.tied),
        ChordRhythm::Slashes { tied, .. } => (true, *tied),
        ChordRhythm::Default => (true, false),
    };
    let mut cuts = vec![place.start];
    if place.start < place.written {
        cuts.push(place.written);
    }
    if beats {
        let length = place.written_end - place.written;
        let long = beat(meter);
        // Dotted beats where the chord fills them, else the meter's own.
        let step = if length % long == 0 {
            long
        } else {
            QUARTER * 4 / i64::from(meter.1)
        };
        let inside = (1..)
            .map(|n| place.written + n * step)
            .take_while(|at| *at < place.written_end.min(place.end));
        cuts.extend(inside.filter(|at| *at > place.start));
        if place.end > place.written_end {
            cuts.push(place.written_end);
        }
        push_strokes(&cuts, place, step, out);
    } else {
        push_strokes(&cuts, place, 0, out);
    }
    if let Some(first) = out.iter_mut().rev().find(|stroke| stroke.start == place.start) {
        first
            .marks
            .extend(chord.commands.iter().filter(|mark| !matches!(mark, Command::Accent)).cloned());
    }
    // `>'C` is on the push, `'>C` on the beat it leans on.
    let on_beat = place.start.max(place.written.min(place.end - 1));
    if chord.commands.contains(&Command::Accent)
        && let Some(stroke) = out.iter_mut().rev().find(|stroke| stroke.start == on_beat)
    {
        stroke.marks.push(Command::Accent);
    }
    if tied && let Some(last) = out.last_mut() {
        last.tied = true;
    }
}

/// The strokes between `cuts` (and the chord's end): a whole `step` is a
/// plain beat, a part of one is tied to its neighbour.
fn push_strokes(cuts: &[Ticks], place: &Place, step: Ticks, out: &mut Vec<Stroke>) {
    let from = out.len();
    for (at, &start) in cuts.iter().enumerate() {
        let end = cuts.get(at + 1).copied().unwrap_or(place.end);
        if end > start {
            let pushed = end == place.written;
            let pulled_on = end == place.written_end && place.end > place.written_end;
            // The rest of the beat a pull comes in on.
            let late = step > 0 && start == place.start && start > place.written && end - start < step && end < place.end;
            // Off its beats, it's a value of its own.
            let beat = step > 0 && !pushed && start < place.written_end;
            out.push(Stroke {
                start,
                end,
                kind: Kind::Chord,
                beat,
                tied: pushed || pulled_on || late,
                marks: Vec::new(),
            });
        }
    }
    debug_assert!(out.len() > from || place.end <= place.start);
}

/// The pitches both have.
fn shared(one: &Head, other: &Head) -> Vec<(Spelling, u8)> {
    match (one, other) {
        (Head::Pitches(one), Head::Pitches(other)) => one.iter().filter(|pitch| other.contains(pitch)).copied().collect(),
        _ => Vec::new(),
    }
}

fn share_a_pitch(one: &Head, other: &Head) -> bool {
    match (one, other) {
        (Head::Pitches(one), Head::Pitches(other)) => one.iter().any(|pitch| other.contains(pitch)),
        (Head::Slash, Head::Slash) => true,
        _ => false,
    }
}

fn silent_tone(start: Ticks, end: Ticks) -> Tone {
    Tone {
        start,
        end,
        head: Head::Rest,
        tied_from: false,
        tied: false,
        held_from: Vec::new(),
        held_on: Vec::new(),
        tuplet: None,
        rings: false,
        slur_starts: false,
        slur_stops: false,
        beam: (false, false),
        marks: Vec::new(),
        cue: false,
    }
}

/// A melody's notes from `from`, its numbers in the key where each is.
fn tones<'k>(melody: &Melody, from: Ticks, key_at: impl Fn(Ticks) -> Option<&'k Key>) -> Vec<Tone> {
    let mut melody = melody.clone();
    melody.resolve_absolute_octaves();
    let mut at = from;
    melody
        .notes
        .iter()
        .map(|note| {
            let start = at;
            at += note_length(note);
            let key = key_at(start);
            let note = &key.map_or_else(|| note.clone(), |key| note.sounded_in(key));
            Tone {
                start,
                end: at,
                head: head(note, key),
                tied_from: note.tie_stop,
                tied: note.tie_start,
                held_from: Vec::new(),
                held_on: Vec::new(),
                tuplet: note.tuplet.map(|ratio| (ratio.numerator, ratio.denominator)),
                rings: false,
                slur_starts: note.slur_start,
                slur_stops: note.slur_stop,
                beam: (note.beam_start, note.beam_stop),
                marks: note.articulations.clone(),
                cue: melody.cue,
            }
        })
        .collect()
}

fn note_length(note: &MelodyNote) -> Ticks {
    let plain = QUARTER * 4 / i64::from(note.duration.max(1));
    let dotted = if note.dotted { plain * 3 / 2 } else { plain };
    note.tuplet
        .map_or(dotted, |ratio| dotted * i64::from(ratio.denominator) / i64::from(ratio.numerator))
}

impl Bar<'_> {
    /// The voices, the player's own before the cues.
    pub(crate) fn lanes(&self) -> (Option<&Vec<Tone>>, impl Iterator<Item = &Vec<Tone>>) {
        let lead = self.voices.iter().position(|lane| !lane.first().is_some_and(|tone| tone.cue));
        let others = self.voices.iter().enumerate().filter(move |(at, _)| Some(*at) != lead);
        (lead.map(|at| &self.voices[at]), others.map(|(_, lane)| lane))
    }
}

fn head(note: &MelodyNote, key: Option<&Key>) -> Head {
    if note.is_space() {
        return Head::Space;
    }
    if note.is_rest() {
        return Head::Rest;
    }
    // A degree with no key is no note yet. A natural is its letter alone.
    let natural = |name: &str| Spelling::parse(name.trim_end_matches('n'));
    let Some(first) = natural(&note.pitch).filter(|_| note.scale_degree.is_none() || key.is_some()) else {
        return Head::Slash;
    };
    let more = note
        .extra_pitches
        .iter()
        .filter_map(|(name, octave)| Some((natural(name)?, octave.unwrap_or(4))));
    Head::Pitches([(first, note.octave.unwrap_or(4))].into_iter().chain(more).collect())
}

/// A text of a bar that isn't a road sign, nor swing or straight from it on.
pub(crate) fn words(measure: &Measure) -> impl Iterator<Item = &StaffText> {
    measure
        .staff_text
        .iter()
        .filter(|text| RoadSign::of(text).is_none() && Feel::of(text).is_none())
}

/// Where `hairpin` of the score's bar `bar` ends, on the score's clock: at
/// the end of its last beat, or its last bar's.
pub(crate) fn hairpin_end(score: &Score, bar: usize, hairpin: &Hairpin) -> Ticks {
    span_end(score, bar, hairpin.start_beat, (hairpin.end_measure_offset, hairpin.end_beat))
}

/// Where a span from beat `start` of bar `bar` ends: with beat `beat` of the
/// bar `on` bars later, or with the chart.
pub(crate) fn span_end(score: &Score, bar: usize, start: u8, (on, beat): (u16, u8)) -> Ticks {
    let last = &score.bars[(bar + usize::from(on)).min(score.bars.len() - 1)];
    let unit = |bar: &Bar| QUARTER * 4 / i64::from(bar.meter.1);
    let ends = last.at + (i64::from(beat) * unit(last)).min(last.length);
    let first = &score.bars[bar];
    ends.max(first.at + i64::from(start.max(1)) * unit(first))
}
