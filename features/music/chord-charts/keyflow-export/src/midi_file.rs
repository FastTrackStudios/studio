//! A chart as a standard MIDI file (format 1), as it is heard: repeats,
//! endings and road signs played out.
//!
//! - The first track has the tempo, meter and key changes and a marker where
//!   each section starts.
//! - `Chords` are voiced for the piano, held as long as each is written,
//!   each with its symbol as a text event.
//! - `Melody` has the chart's melodies, a channel each, with the words.
//! - `Count-in` is a click on the drum channel.
//!
//! Dynamics and hairpins are how hard notes are struck; an accent is louder
//! and a staccato shorter. A swing setting moves the notes off the beat's
//! half.

use std::collections::BTreeMap;

use chart_midi::PlacedBar;
use chord_chart::Chart;
use chord_chart::chart::Command;
use chord_chart::chart::notations::{DynamicLevel, HairpinKind};
use chord_chart::chart::types::RhythmElement;
use keyflow_lang::text::bar_times::{BarClock, DEFAULT_BPM, bar_times};
use midi_conventions::chart as convention;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use midly::num::{u4, u7, u15, u24, u28};
use midly::{Format as FileFormat, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use spelling::Spelling;

use crate::rhythm::{QUARTER, Ticks, exact};
use crate::score::{Bar, Head, Score, beat, signature};
use crate::{Exported, Format};

/// How hard a note is struck where no dynamic says.
const VELOCITY: f64 = 80.0;
const DRUMS: u8 = 9;
/// The General MIDI side stick.
const CLICK: u8 = 37;

/// `chart` as a MIDI file.
#[must_use]
pub fn export(chart: &Chart) -> Exported {
    let score = Score::of(chart);
    let played = Played::of(&score);
    let mut tracks = vec![played.conductor(), played.chords()];
    if score.has_melody() || score.verses > 0 {
        tracks.push(played.melody());
    }
    if score.bars.iter().any(|bar| bar.counts_in) {
        tracks.push(played.count());
    }
    let header = Header::new(FileFormat::Parallel, Timing::Metrical(u15::new(TICKS_PER_QUARTER as u16)));
    let mut file = Smf::new(header);
    file.tracks = tracks.iter().map(|track| track.events(played.ends)).collect();
    let mut bytes = Vec::new();
    file.write(&mut bytes).expect("writing to memory doesn't fail");
    let mut losses = score.losses.clone();
    losses.extend(unheard(&score));
    let mut notes = score.notes.clone();
    if played.bars.len() > score.bars.len() {
        notes.push("Repeats, endings and road signs: played out".into());
    }
    Exported {
        format: Format::Midi,
        bytes,
        losses,
        notes,
    }
}

/// What a chart shows that a MIDI file has no place for.
fn unheard(score: &Score) -> Vec<String> {
    let count = |of: fn(&Bar) -> usize| score.bars.iter().map(of).sum::<usize>();
    let fermata = |command: &&Command| matches!(command, Command::Fermata);
    let all = [
        (
            count(|bar| crate::score::words(bar.measure).count() + bar.measure.text_cues.len() + bar.measure.dynamics.len()),
            "Words over and under the staff",
            "a MIDI file has no page",
        ),
        (
            score
                .bars
                .iter()
                .flat_map(|bar| &bar.chords)
                .filter(|sounding| sounding.chord.commands.iter().any(|command| fermata(&command)))
                .count(),
            "Fermatas",
            "each is played its written length",
        ),
        (
            count(|bar| usize::from(bar.measure.starts.is_some())),
            "Line and page breaks",
            "a MIDI file has no page",
        ),
    ];
    all.into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, what, how)| crate::said(what, count, how))
        .collect()
}

/// The score's clock in the file's ticks.
fn file_ticks(at: Ticks) -> i64 {
    let scaled = at * TICKS_PER_QUARTER;
    (scaled + QUARTER / 2).div_euclid(QUARTER)
}

/// One bar as it's played.
struct PlayedBar {
    /// Into the score's bars.
    bar: usize,
    at: Ticks,
    pass: u32,
}

/// The score in the order it's played, the count-in first.
struct Played<'s, 'c> {
    score: &'s Score<'c>,
    bars: Vec<PlayedBar>,
    /// Where the chart's loudness is set, over the written score.
    loudness: Vec<(Ticks, f64)>,
    /// How far into a beat its second half starts, of the beat's length.
    swing: Option<f64>,
    ends: i64,
}

impl<'s, 'c> Played<'s, 'c> {
    fn of(score: &'s Score<'c>) -> Played<'s, 'c> {
        let mut order: Vec<(usize, u32)> = (0..score.bars.len())
            .filter(|at| score.bars[*at].counts_in)
            .map(|at| (at, 1))
            .collect();
        for time in bar_times(score.chart, BarClock::at(0.0)) {
            order.extend(
                score
                    .bars
                    .iter()
                    .position(|bar| (bar.section, bar.index) == (time.section, time.index))
                    .map(|bar| (bar, time.pass)),
            );
        }
        let mut at = 0;
        let bars = order
            .into_iter()
            .map(|(bar, pass)| {
                let here = PlayedBar { bar, at, pass };
                at += score.bars[bar].length;
                here
            })
            .collect();
        let swing = score.chart.settings.swing.filter(|swing| *swing > 0.5 && *swing < 1.0);
        Played {
            score,
            bars,
            loudness: loudness(score),
            swing,
            ends: file_ticks(at),
        }
    }

    fn bars(&self) -> impl Iterator<Item = (&PlayedBar, &'s Bar<'c>)> {
        self.bars.iter().map(|played| (played, &self.score.bars[played.bar]))
    }

    /// Where `at` in a bar is heard: a beat's second half is late in swing.
    fn felt(&self, at: Ticks, bar: &Bar) -> Ticks {
        match self.swing {
            Some(swing) if beat(bar.meter) == QUARTER && at.rem_euclid(QUARTER) == QUARTER / 2 => {
                at.div_euclid(QUARTER) * QUARTER + (swing * QUARTER as f64).round() as Ticks
            }
            _ => at,
        }
    }

    /// How hard a note at `at` of the written score is struck.
    fn velocity(&self, at: Ticks) -> f64 {
        let next = self.loudness.partition_point(|(from, _)| *from <= at);
        let (from, was) = next.checked_sub(1).map_or((0, VELOCITY), |last| self.loudness[last]);
        match self.loudness.get(next) {
            // Points a hairpin made lead to each other; a dynamic is two.
            Some(&(to, level)) if to > from => was + (level - was) * (at - from) as f64 / (to - from) as f64,
            _ => was,
        }
    }

    fn conductor(&self) -> Track {
        let meta = &self.score.chart.metadata;
        let mut track = Track::named(meta.title.as_deref().unwrap_or("Chart"));
        if let Some(rights) = &meta.copyright {
            track.say(0, Text::Copyright, rights);
        }
        let tempos = self.tempos();
        let (mut tempo, mut meter, mut key) = (None, None, None);
        for (played, bar) in self.bars() {
            let at = file_ticks(played.at);
            for &(place, quarters) in &tempos[played.bar] {
                if tempo.replace(quarters) != Some(quarters) {
                    let micros = (60_000_000.0 / quarters.max(4.0)).round() as u32;
                    track.meta(file_ticks(played.at + place), MetaMessage::Tempo(u24::new(micros)));
                }
            }
            if meter.replace(bar.meter) != Some(bar.meter) {
                let clocks = u8::try_from(24 * beat(bar.meter) / QUARTER).unwrap_or(24);
                track.meta(
                    at,
                    MetaMessage::TimeSignature(bar.meter.0, bar.meter.1.trailing_zeros() as u8, clocks, 8),
                );
            }
            let signs = bar.key.and_then(signature).map(|(fifths, mode)| (fifths, mode == "minor"));
            if let Some((fifths, minor)) = signs
                && key.replace((fifths, minor)) != Some((fifths, minor))
            {
                track.meta(at, MetaMessage::KeySignature(fifths, minor));
            }
            if let Some(section) = bar.opens.filter(|section| !section.implicit) {
                track.say(at, Text::Marker, &section.section.display_name());
            }
        }
        track
    }

    /// Each written bar's tempos in quarters a minute: the one it starts
    /// with, whichever bar it's reached from, and its changes.
    fn tempos(&self) -> Vec<Vec<(Ticks, f64)>> {
        let in_quarters = |tempo: f64, bar: &Bar| tempo * beat(bar.meter) as f64 / QUARTER as f64;
        let mut now = self.score.tempo.map_or(DEFAULT_BPM, |tempo| {
            self.score.bars.first().map_or(tempo, |bar| in_quarters(tempo, bar))
        });
        self.score
            .bars
            .iter()
            .map(|bar| {
                let mut here = vec![(0, now)];
                here.extend(bar.tempos.iter().map(|&(at, tempo)| (at, in_quarters(tempo, bar))));
                if here.get(1).is_some_and(|(at, _)| *at == 0) {
                    here.remove(0);
                }
                now = here.last().map_or(now, |(_, tempo)| *tempo);
                here
            })
            .collect()
    }

    fn chords(&self) -> Track {
        let placed: Vec<PlacedBar> = self
            .bars()
            .map(|(played, bar)| PlacedBar {
                section: bar.section,
                index: bar.index,
                pass: played.pass,
                at: played.at as f64 / QUARTER as f64,
            })
            .collect();
        let mut track = Track::named("Chords");
        let mut item = MidiItem::new();
        // The chord a tie goes on from: its name, its notes, and where it ends.
        let mut held: Option<(String, Vec<NoteId>, i64)> = None;
        for (nth, (played, bar)) in self.bars().enumerate() {
            for (element, heard) in bar
                .measure
                .rhythm_elements
                .iter()
                .zip(chart_midi::sounds(self.score.chart, &placed, nth))
            {
                let RhythmElement::Chord(chord) = element else { continue };
                if chord.full_symbol == "s" {
                    continue;
                }
                let Some(root) = chord.root.resolve(bar.key) else { continue };
                let (from, to) = (exact(heard.start), exact(heard.end));
                let start = file_ticks(played.at + self.felt(from, bar)).max(0);
                let mut end = file_ticks(played.at + self.felt(to, bar)).max(start + 1);
                let ring = end;
                let marked = |command: Command| chord.commands.contains(&command);
                if marked(Command::Staccato) {
                    end = start + ((end - start) / 2).clamp(1, TICKS_PER_QUARTER / 4);
                }
                let louder = if marked(Command::Marcato) {
                    24.0
                } else if marked(Command::Accent) || marked(Command::AccentOnPush) {
                    14.0
                } else {
                    0.0
                };
                let velocity = strength(self.velocity(bar.at + from) + louder);
                let name = bar
                    .key
                    .and_then(|key| chord.resolved_symbol(key))
                    .unwrap_or_else(|| chord.parsed.to_string());
                let goes_on = held.take().filter(|(before, _, until)| *before == name && *until == start);
                let ids = if let Some((_, ids, _)) = goes_on {
                    for id in &ids {
                        if let Some(note) = item.notes.get_mut(id) {
                            note.length = end - note.start;
                        }
                    }
                    ids
                } else {
                    let intervals: Vec<u8> = chord
                        .parsed
                        .semitone_sequence()
                        .into_iter()
                        .filter(|semitones| *semitones != 0)
                        .collect();
                    let tones = convention::chord(root.semitone % 12, &intervals, start, end - start)
                        .into_iter()
                        .flatten();
                    let first = item.notes.len() as u64;
                    item.notes
                        .extend((first..).map(NoteId).zip(tones.map(|note| Note { velocity, ..note })));
                    let symbol = convention::symbol(start, &name);
                    item.events.insert(midi_item::EventId(item.events.len() as u64), symbol);
                    track.say(start, Text::Plain, &name);
                    (first..item.notes.len() as u64).map(NoteId).collect()
                };
                if chord.rhythm.is_tied() {
                    held = Some((name, ids, ring));
                }
            }
        }
        for note in chart_midi::piano::piano(&item).notes.values() {
            track.note(0, note.pitch, note.velocity, note.start, note.start + note.length);
        }
        track
    }

    fn melody(&self) -> Track {
        let mut track = Track::named("Melody");
        for (played, bar) in self.bars() {
            self.words(played, bar, &mut track);
        }
        let voices = self.score.bars.iter().map(|bar| bar.voices.len()).max().unwrap_or(0);
        for voice in 0..voices {
            // Past the drums' channel.
            let channel = (1..16).filter(|channel| *channel != DRUMS).nth(voice).unwrap_or(15);
            // What a tie goes on from, by pitch: where it began, how hard,
            // and where it ends.
            let mut held: BTreeMap<u8, (i64, u8, i64)> = BTreeMap::new();
            for (played, bar) in self.bars() {
                for tone in bar.voices.get(voice).into_iter().flatten() {
                    let start = file_ticks(played.at + self.felt(tone.start, bar));
                    let end = file_ticks(played.at + self.felt(tone.end, bar)).max(start + 1);
                    let marked = |name: &str| tone.marks.iter().any(|mark| mark == name);
                    let louder = if marked("marcato") {
                        24.0
                    } else if marked("accent") {
                        14.0
                    } else {
                        0.0
                    };
                    let velocity = strength(self.velocity(bar.at + tone.start) + 10.0 + louder);
                    let Head::Pitches(pitches) = &tone.head else { continue };
                    for &(name, octave) in pitches {
                        let Some(pitch) = pitch(name, octave) else { continue };
                        let (from, velocity) = match held.remove(&pitch) {
                            Some((from, velocity, until)) if tone.tied_from && until == start => (from, velocity),
                            Some((from, velocity, until)) => {
                                track.note(channel, pitch, velocity, from, until);
                                (start, velocity)
                            }
                            None => (start, velocity),
                        };
                        if tone.tied {
                            held.insert(pitch, (from, velocity, end));
                        } else {
                            let length = if marked("staccatissimo") {
                                (end - from) / 4
                            } else if marked("staccato") {
                                (end - from) / 2
                            } else {
                                end - from
                            };
                            track.note(channel, pitch, velocity, from, from + length.max(1));
                        }
                    }
                }
            }
            for (pitch, (from, velocity, until)) in held {
                track.note(channel, pitch, velocity, from, until);
            }
        }
        track
    }

    /// A bar's words on this pass: the verse of its number, or the last.
    fn words(&self, played: &PlayedBar, bar: &Bar, track: &mut Track) {
        let verses = self
            .score
            .bars
            .iter()
            .filter(|other| other.section == bar.section)
            .flat_map(|other| &other.sung)
            .map(|sung| sung.verse)
            .max()
            .unwrap_or(1);
        let verse = verses.min(played.pass.max(1) as usize);
        for sung in bar.sung.iter().filter(|sung| sung.verse == verse) {
            // As karaoke files have it: a space ends a word, a return a line.
            let end = if sung.hyphen {
                "-"
            } else if sung.ends_line {
                "\r"
            } else {
                " "
            };
            track.say(
                file_ticks(played.at + self.felt(sung.at, bar)),
                Text::Lyric,
                &format!("{}{end}", sung.text),
            );
        }
    }

    fn count(&self) -> Track {
        let mut track = Track::named("Count-in");
        for (played, bar) in self.bars().filter(|(_, bar)| bar.counts_in) {
            let step = beat(bar.meter);
            for (nth, at) in (0..bar.length).step_by(step as usize).enumerate() {
                let at = file_ticks(played.at + at);
                track.note(DRUMS, CLICK, if nth == 0 { 110 } else { 85 }, at, at + TICKS_PER_QUARTER / 8);
            }
        }
        track
    }
}

fn strength(velocity: f64) -> u8 {
    velocity.round().clamp(1.0, 127.0) as u8
}

fn pitch(name: Spelling, octave: u8) -> Option<u8> {
    let natural = name.letter.natural();
    u8::try_from((i32::from(octave) + 1) * 12 + natural + i32::from(name.accidental))
        .ok()
        .filter(|pitch| *pitch < 128)
}

fn level(dynamic: DynamicLevel) -> f64 {
    match dynamic {
        DynamicLevel::Ppp => 16.0,
        DynamicLevel::Pp => 33.0,
        DynamicLevel::P => 49.0,
        DynamicLevel::Mp => 64.0,
        DynamicLevel::Mf => 80.0,
        DynamicLevel::F => 96.0,
        DynamicLevel::Ff => 112.0,
        DynamicLevel::Fff => 126.0,
        DynamicLevel::Sf | DynamicLevel::Sfz | DynamicLevel::Fp => 100.0,
    }
}

/// The written score's loudness, as points to go between: a dynamic holds
/// until the next, a hairpin leads to the dynamic at its end (or one step
/// further when there is none).
fn loudness(score: &Score) -> Vec<(Ticks, f64)> {
    let mut set: BTreeMap<Ticks, f64> = BTreeMap::new();
    let mut hairpins: Vec<(Ticks, Ticks, f64)> = Vec::new();
    for (nth, bar) in score.bars.iter().enumerate() {
        let unit = QUARTER * 4 / i64::from(bar.meter.1);
        for dynamic in &bar.measure.classical_dynamics {
            set.insert(bar.at + (i64::from(dynamic.beat.max(1)) - 1) * unit, level(dynamic.level));
        }
        for hairpin in &bar.measure.hairpins {
            let start = bar.at + (i64::from(hairpin.start_beat.max(1)) - 1) * unit;
            let ends = crate::score::hairpin_end(score, nth, hairpin);
            hairpins.push((start, ends, if hairpin.kind == HairpinKind::Crescendo { 16.0 } else { -16.0 }));
        }
    }
    let at_level = |set: &BTreeMap<Ticks, f64>, at: Ticks| set.range(..=at).next_back().map_or(VELOCITY, |(_, level)| *level);
    let mut ramps: Vec<(Ticks, Ticks)> = Vec::new();
    for (start, end, step) in hairpins {
        let from = at_level(&set, start);
        let to = set.range(start + 1..=end).next().map(|(at, level)| (*at, *level));
        let (end, to) = to.unwrap_or((end, (from + step).clamp(16.0, 126.0)));
        set.insert(start, from);
        set.insert(end, to);
        ramps.push((start, end));
    }
    let mut out: Vec<(Ticks, f64)> = Vec::new();
    for (&at, &to) in &set {
        if let Some(&(before, held)) = out.last()
            && !ramps.contains(&(before, at))
        {
            // Held to here, then set.
            out.push((at, held));
        } else if out.is_empty() && at > 0 {
            out.extend([(0, VELOCITY), (at, VELOCITY)]);
        }
        out.push((at, to));
    }
    out
}

/// The kinds of text a file holds.
#[derive(Clone, Copy)]
enum Text {
    Plain,
    Copyright,
    Marker,
    Lyric,
}

#[derive(Debug, Clone)]
enum What {
    Text(TextOf, String),
    Meta(MetaMessage<'static>),
    Message(u8, MidiMessage),
}

type TextOf = for<'a> fn(&'a [u8]) -> MetaMessage<'a>;

/// A track being written, its events in any order.
struct Track {
    name: String,
    /// When, and what goes first there (words and settings, ends, starts).
    events: Vec<(i64, u8, What)>,
}

impl Track {
    fn named(name: &str) -> Track {
        Track {
            name: name.to_owned(),
            events: Vec::new(),
        }
    }

    fn meta(&mut self, at: i64, message: MetaMessage<'static>) {
        self.events.push((at, 0, What::Meta(message)));
    }

    fn say(&mut self, at: i64, kind: Text, text: &str) {
        let kind: TextOf = match kind {
            Text::Plain => |text| MetaMessage::Text(text),
            Text::Copyright => |text| MetaMessage::Copyright(text),
            Text::Marker => |text| MetaMessage::Marker(text),
            Text::Lyric => |text| MetaMessage::Lyric(text),
        };
        self.events.push((at, 0, What::Text(kind, text.to_owned())));
    }

    fn note(&mut self, channel: u8, pitch: u8, velocity: u8, start: i64, end: i64) {
        let key = u7::new(pitch.min(127));
        self.events.push((
            start,
            2,
            What::Message(
                channel,
                MidiMessage::NoteOn {
                    key,
                    vel: u7::new(velocity.clamp(1, 127)),
                },
            ),
        ));
        self.events
            .push((end, 1, What::Message(channel, MidiMessage::NoteOff { key, vel: u7::new(0) })));
    }

    /// The track as the file has it, its end at `ends` or its last note's.
    fn events(&self, ends: i64) -> Vec<TrackEvent<'_>> {
        let mut order: Vec<&(i64, u8, What)> = self.events.iter().collect();
        order.sort_by_key(|(at, rank, _)| (*at, *rank));
        let mut out = vec![TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::TrackName(self.name.as_bytes())),
        }];
        let mut now = 0;
        let mut delta = |at: i64| {
            let by = u32::try_from((at - now).max(0)).unwrap_or(0);
            now = now.max(at);
            u28::new(by)
        };
        for (at, _, what) in order {
            let kind = match what {
                What::Text(kind, text) => TrackEventKind::Meta(kind(text.as_bytes())),
                What::Meta(message) => TrackEventKind::Meta(*message),
                What::Message(channel, message) => TrackEventKind::Midi {
                    channel: u4::new(*channel),
                    message: *message,
                },
            };
            out.push(TrackEvent { delta: delta(*at), kind });
        }
        out.push(TrackEvent {
            delta: delta(ends),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out
    }
}
