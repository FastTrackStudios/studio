//! A bass and drums that play along with the chart.
//!
//! The bass is on each chord's root (a slash chord's own bass note), struck
//! where the chord is heard and again with the kick. The drums are a groove
//! by meter: kick and backbeat in turn on the beats, a hi-hat between them, a
//! ride in a chorus. Both follow what the chart says of the band: silent
//! where no chord sounds, one hit and quiet at a stop, held under a fermata,
//! early where a chord is pushed, late off-beats where it swings, and as loud
//! as its dynamics. A new section has a crash, and a fill before it.
//!
//! Worked out from the chart alone: the same chart is the same notes.

use std::collections::BTreeMap;

use chord_chart::chart::commands::Command;
use chord_chart::chart::types::{ChordInstance, RhythmElement};
use chord_chart::chord::ChordRhythm;
use chord_chart::sections::SectionType;
use chord_chart::{Chart, Key};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};

use crate::loudness::{Loudness, chord_louder, struck};
use crate::piano::{Swing, in_range, scale, slash_bass};
use crate::{PlacedBar, key_changes, quarters, sounds, ticks};

/// The channel the bass is on.
pub const BASS_CHANNEL: u8 = 0;
/// The channel the drums are on, General MIDI's.
pub const DRUM_CHANNEL: u8 = 9;

/// The drums, by their General MIDI notes.
pub mod drum {
    pub const KICK: u8 = 36;
    pub const STICK: u8 = 37;
    pub const SNARE: u8 = 38;
    pub const HAT: u8 = 42;
    pub const LOW_TOM: u8 = 43;
    pub const HIGH_TOM: u8 = 48;
    pub const CRASH: u8 = 49;
    pub const RIDE: u8 = 51;
}

/// Where the bass plays: E1 to D#2, a bass guitar's lowest octave.
const BASS: std::ops::RangeInclusive<u8> = 28..=39;
/// How long a drum's note is written: it rings as long as it rings.
const STROKE: i64 = TICKS_PER_QUARTER / 16;
const EIGHTH: i64 = TICKS_PER_QUARTER / 2;
/// Under this level the snare is a stick on its rim, and the bass only the roots.
const QUIET: f64 = 56.0;
/// From this level the ride is played instead of the hi-hat.
const LOUD: f64 = 96.0;
/// From this level a new section has its fill and crash.
const LIFTS: f64 = 64.0;

/// Which of them play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Players {
    pub bass: bool,
    pub drums: bool,
}

/// What `players` play along with `chart` on `bars` (its bars as played), the
/// bass on [`BASS_CHANNEL`] and the drums on [`DRUM_CHANNEL`].
#[must_use]
pub fn band(chart: &Chart, bars: &[PlacedBar], players: Players) -> MidiItem {
    let played = Played::of(chart, bars);
    let drums = played.drums();
    let mut notes = Vec::new();
    if players.bass {
        notes.extend(played.bass(&drums));
    }
    if players.drums {
        notes.extend(drums.iter().map(|(&(at, pitch), &velocity)| Note {
            channel: DRUM_CHANNEL,
            ..Note::new(at, STROKE, pitch, velocity)
        }));
    }
    let mut out = MidiItem::new();
    out.length = played.bars.last().map_or(0, |bar| bar.end);
    out.notes = (0..)
        .map(NoteId)
        .zip(notes.into_iter().map(|note| played.swing.swung(note)))
        .collect();
    out
}

/// The drums' strokes, by where and what, each with its velocity.
type Strokes = BTreeMap<(i64, u8), u8>;

/// A chord as the band plays it, in ticks before any swing.
#[derive(Debug, Clone)]
struct Chord {
    start: i64,
    end: i64,
    /// Until where the groove goes on under it.
    groove: i64,
    symbol: String,
    /// The bass note's pitch class.
    bass: u8,
    velocity: u8,
    tied: bool,
    staccato: bool,
    accent: bool,
    marcato: bool,
    /// One hit and then nothing.
    stops: bool,
    /// One hit, held.
    holds: bool,
}

/// A bar as it's played.
struct Bar {
    start: i64,
    end: i64,
    grid: Grid,
    /// How loud, at each step of the grid.
    levels: Vec<f64>,
    chorus: bool,
    /// A section starts here, coming from another bar.
    opens: bool,
    /// Whether it's the second of two, counted in its section.
    second: bool,
}

/// A meter's groove: its steps (what the hi-hat plays), and which are beats.
struct Grid {
    step: i64,
    steps: usize,
    beats: Vec<usize>,
    /// Quarters or halves, two steps each: else each eighth is a step.
    halved: bool,
}

impl Grid {
    fn of((over, under): (u8, u8)) -> Grid {
        let (over, under) = if over == 0 || under == 0 {
            (4, 4)
        } else {
            (usize::from(over), i64::from(under))
        };
        let unit = TICKS_PER_QUARTER * 4 / under;
        // Quarters and halves are beats, two steps each.
        if under < 8 {
            return Grid {
                step: unit / 2,
                steps: over * 2,
                beats: (0..over).map(|beat| beat * 2).collect(),
                halved: true,
            };
        }
        let beats = if over % 3 == 0 && over > 3 {
            (0..over).step_by(3).collect()
        } else if over < 7 {
            // 5/8 is 2+3, 3/8 one beat.
            (0..(over / 2).max(1)).map(|beat| beat * 2).collect()
        } else {
            // 7/8: four beats, the last half as long.
            (0..over).step_by(2).collect()
        };
        Grid {
            step: unit,
            steps: over,
            beats,
            halved: false,
        }
    }

    /// The steps the kick is on: every other beat, and in the second of two
    /// bars one more beside the middle.
    fn kicks(&self, second: bool) -> Vec<usize> {
        let mut kicks: Vec<usize> = (0..self.beats.len())
            .filter(|beat| !self.backbeat(*beat))
            .map(|beat| self.beats[beat])
            .collect();
        if second && self.beats.len() == 4 {
            let middle = self.beats[2];
            kicks.push(if self.halved { middle + 1 } else { middle - 1 });
        }
        kicks
    }

    /// Whether beat `beat` is the snare's: every other one, and the last of
    /// an odd number (a waltz is one kick and two of them).
    fn backbeat(&self, beat: usize) -> bool {
        beat % 2 == 1 || (beat > 0 && beat + 1 == self.beats.len())
    }
}

/// The chart as the band reads it.
struct Played {
    bars: Vec<Bar>,
    chords: Vec<Chord>,
    /// Where a groove is played, in order.
    grooves: Vec<(i64, i64)>,
    /// Every beat of every bar, in order.
    beats: Vec<i64>,
    swing: Swing,
}

impl Played {
    fn of(chart: &Chart, bars: &[PlacedBar]) -> Played {
        let loudness = Loudness::of(chart);
        let changes = key_changes(chart, bars);
        let mut first: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut played: Vec<Bar> = Vec::new();
        let mut chords: Vec<Chord> = Vec::new();
        let mut spaces: Vec<(i64, i64)> = Vec::new();
        let mut meters: Vec<(i64, bool)> = Vec::new();
        for (k, bar) in bars.iter().enumerate() {
            let Some(section) = chart.sections.get(bar.section) else { continue };
            let Some(measure) = section.measures().get(bar.index) else {
                continue;
            };
            // The count-in is the click's.
            if section.section.section_type.is_compact() {
                continue;
            }
            let written = *first.entry((bar.section, bar.index)).or_insert(k);
            let key = changes
                .range(..=written)
                .next_back()
                .map_or(chart.initial_key.as_ref(), |(_, key)| Some(*key));
            let start = ticks(bar.at);
            let grid = Grid::of(measure.time_signature);
            let level = |at: f64| loudness.at(bar.section, bar.index, at);
            meters.push((start, measure.time_signature.1 == 4));
            played.push(Bar {
                start,
                end: start + ticks(quarters(measure.time_signature)),
                levels: (0..grid.steps).map(|step| level(in_quarters(step as i64 * grid.step))).collect(),
                chorus: matches!(section.section.section_type, SectionType::Chorus),
                opens: bar.index == 0 && !played.is_empty(),
                second: bar.index % 2 == 1,
                grid,
            });
            for (element, heard) in measure.rhythm_elements.iter().zip(sounds(chart, bars, k)) {
                let place = ((start + ticks(heard.start)).max(0), start + ticks(heard.end));
                match element {
                    // A space is filled with slashes: the drums go on.
                    RhythmElement::Space(_) => spaces.push(place),
                    RhythmElement::Chord(chord) if chord.full_symbol == "s" => spaces.push(place),
                    RhythmElement::Chord(chord) => {
                        add(&mut chords, chord, key, place, level(heard.start));
                    }
                    RhythmElement::Rest(_) => {}
                }
            }
        }
        // Nothing sounds past the next chord's start.
        let starts: Vec<i64> = chords.iter().skip(1).map(|chord| chord.start).collect();
        for (chord, next) in chords.iter_mut().zip(starts) {
            chord.end = chord.end.min(next).max(chord.start + 1);
            chord.groove = chord.groove.min(chord.end);
        }
        let mut grooves: Vec<(i64, i64)> = chords.iter().map(|chord| (chord.start, chord.groove)).chain(spaces).collect();
        grooves.sort_unstable();
        let beats = played
            .iter()
            .flat_map(|bar| bar.grid.beats.iter().map(|step| bar.start + *step as i64 * bar.grid.step))
            .collect();
        Played {
            bars: played,
            chords,
            grooves,
            beats,
            swing: Swing::new(chart.settings.swing, meters),
        }
    }

    /// Whether the band is playing its groove at `at`.
    fn plays(&self, at: i64) -> bool {
        let next = self.grooves.partition_point(|(from, _)| *from <= at);
        self.grooves[..next].iter().rev().take(2).any(|(_, to)| at < *to)
    }

    /// The beat `chord` comes ahead of: started off the beat and heard over
    /// the next one, which it takes the place of.
    fn ahead(&self, chord: &Chord) -> Option<i64> {
        let next = self.beats.partition_point(|beat| *beat < chord.start);
        self.beats
            .get(next)
            .copied()
            .filter(|beat| *beat > chord.start && *beat < chord.end)
    }

    fn drums(&self) -> Strokes {
        let mut out = Strokes::new();
        for (n, bar) in self.bars.iter().enumerate() {
            let opens_next = self.bars.get(n + 1).is_some_and(|next| next.opens);
            self.groove(&mut out, bar, opens_next);
        }
        for chord in &self.chords {
            self.hit(&mut out, chord);
        }
        for bar in self.bars.iter().filter(|bar| bar.opens && bar.levels[0] >= LIFTS) {
            // On the chord pushed over the barline, when one is.
            let pushed = self.chords.iter().find(|chord| self.ahead(chord) == Some(bar.start));
            let at = pushed.map_or(bar.start, |chord| chord.start);
            if self.plays(at) {
                strike(&mut out, at, drum::CRASH, bar.levels[0], 0.85);
                strike(&mut out, at, drum::KICK, bar.levels[0], 0.95);
            }
        }
        out
    }

    /// `bar`'s groove, with a fill at its end when a section opens after it.
    fn groove(&self, out: &mut Strokes, bar: &Bar, opens_next: bool) {
        let grid = &bar.grid;
        let at = |step: usize| bar.start + step as i64 * grid.step;
        let last = grid.beats.last().map_or(bar.start, |step| at(*step));
        let level = bar.levels[0];
        let fills = opens_next && grid.beats.len() > 1 && level >= LIFTS && self.plays(last) && self.plays(bar.end - 1);
        let until = if fills { last } else { bar.end };
        let mut stroke = |step: usize, pitch: u8, weight: f64| {
            if at(step) < until && self.plays(at(step)) {
                strike(out, at(step), pitch, bar.levels[step], weight);
            }
        };
        let cymbal = if bar.chorus || level >= LOUD { drum::RIDE } else { drum::HAT };
        for step in 0..grid.steps {
            stroke(step, cymbal, if grid.beats.contains(&step) { 0.7 } else { 0.5 });
        }
        for step in grid.kicks(bar.second) {
            stroke(step, drum::KICK, if step == 0 { 0.9 } else { 0.8 });
        }
        let snare = if level < QUIET { drum::STICK } else { drum::SNARE };
        // A waltz's two are lighter than a backbeat.
        let weight = if grid.beats.len() == 3 { 0.6 } else { 0.85 };
        for beat in (0..grid.beats.len()).filter(|beat| grid.backbeat(*beat)) {
            stroke(grid.beats[beat], snare, weight);
        }
        if fills {
            self.fill(out, bar, last);
        }
    }

    /// A fill from `from` to `bar`'s end: round the kit, growing.
    fn fill(&self, out: &mut Strokes, bar: &Bar, from: i64) {
        let grid = &bar.grid;
        let long = bar.end - from;
        let strokes = if !grid.halved {
            long / grid.step
        } else if self.swing.share.is_some() {
            3
        } else {
            4
        };
        let kit: &[u8] = match strokes {
            1 => &[drum::SNARE],
            2 => &[drum::SNARE, drum::LOW_TOM],
            3 => &[drum::SNARE, drum::HIGH_TOM, drum::LOW_TOM],
            _ => &[drum::SNARE, drum::SNARE, drum::HIGH_TOM, drum::LOW_TOM],
        };
        let level = bar.levels.last().copied().unwrap_or(LIFTS);
        // A chord pushed into the section ends it.
        let pushed = self.chords.iter().find(|chord| self.ahead(chord) == Some(bar.end));
        let until = pushed.map_or(bar.end, |chord| chord.start);
        for (n, pitch) in (0..).zip(kit) {
            let at = from + long * n / kit.len() as i64;
            if at < until {
                strike(out, at, *pitch, level, 0.7 + 0.07 * n as f64);
            }
        }
    }

    /// What the drums do with `chord`'s own start: with it where it's early,
    /// marked, alone, or the first after a silence.
    fn hit(&self, out: &mut Strokes, chord: &Chord) {
        let ahead = self.ahead(chord);
        if let Some(beat) = ahead {
            // Its kick was played already.
            out.remove(&(beat, drum::KICK));
        }
        let alone = chord.stops || chord.holds;
        let enters = chord.start > 0 && !self.plays(chord.start - 1);
        if !(ahead.is_some() || alone || enters || chord.accent || chord.marcato) {
            return;
        }
        // As loud as the chord, whose velocity has its accent in it.
        let mut with = |pitch: u8, weight: f64| {
            let velocity = scale(chord.velocity, weight);
            let stroke = out.entry((chord.start, pitch)).or_insert(velocity);
            *stroke = velocity.max(*stroke);
        };
        with(drum::KICK, 0.9);
        if chord.accent {
            with(drum::SNARE, 0.8);
        }
        if chord.marcato || alone {
            with(drum::CRASH, 0.75);
        }
    }

    /// The bass: with each chord, and again with the kick under it.
    fn bass(&self, drums: &Strokes) -> Vec<Note> {
        let kicks: Vec<i64> = drums.keys().filter(|(_, pitch)| *pitch == drum::KICK).map(|(at, _)| *at).collect();
        let mut out = Vec::new();
        for chord in &self.chords {
            let pitch = in_range(chord.bass, &BASS);
            let long = chord.end - chord.start;
            let mut note = |at: i64, length: i64, weight: f64| {
                out.push(Note {
                    channel: BASS_CHANNEL,
                    ..Note::new(at, length.max(1), pitch, scale(chord.velocity, weight))
                });
            };
            if chord.staccato {
                // As short as the piano's.
                note(chord.start, (long / 2).min(TICKS_PER_QUARTER / 4), 0.95);
            } else if chord.stops {
                note(chord.start, long.min(EIGHTH), 0.95);
            } else if chord.holds || chord.velocity < struck(QUIET) {
                note(chord.start, long, 0.95);
            } else {
                let from = kicks.partition_point(|at| *at < chord.start + EIGHTH);
                let again = kicks[from..].iter().copied().take_while(|at| at + EIGHTH <= chord.end);
                let starts: Vec<i64> = std::iter::once(chord.start).chain(again).collect();
                for (n, at) in starts.iter().enumerate() {
                    let end = starts.get(n + 1).copied().unwrap_or(chord.end);
                    note(*at, end - at, if n == 0 { 0.95 } else { 0.82 });
                }
            }
        }
        out
    }
}

/// `at` ticks, in quarter notes.
fn in_quarters(at: i64) -> f64 {
    at as f64 / TICKS_PER_QUARTER as f64
}

/// A stroke of `pitch` at `at`: at `level`, by `weight`, unless a louder one is there.
fn strike(out: &mut Strokes, at: i64, pitch: u8, level: f64, weight: f64) {
    let velocity = scale(struck(level), weight);
    let stroke = out.entry((at, pitch)).or_insert(velocity);
    *stroke = velocity.max(*stroke);
}

/// `chord` heard from `start` to `end`, after `chords`: the one before going
/// on when it was tied to it, and cut where this one stops the band first.
fn add(chords: &mut Vec<Chord>, chord: &ChordInstance, key: Option<&Key>, (start, end): (i64, i64), level: f64) {
    let tied = match &chord.rhythm {
        ChordRhythm::Default => false,
        ChordRhythm::Slashes { tied, .. } => *tied,
        ChordRhythm::Explicit(value) => value.tied,
    };
    let says = |command: Command| chord.commands.contains(&command);
    let end = end.max(start + 1);
    let (stops, holds) = (says(Command::StopAfter), says(Command::Fermata) || says(Command::StopGrooveAfter));
    let groove = if stops || holds { start + 1 } else { end };
    if let Some(before) = chords.last_mut() {
        if before.tied && before.end == start && before.symbol == chord.full_symbol {
            // A stop or a hold at the first is one over both.
            if before.groove == before.end {
                before.groove = groove;
            }
            (before.end, before.tied) = (end, tied);
            return;
        }
        // Quiet for the beat before it.
        let cut = (start - TICKS_PER_QUARTER).max(before.start + 1);
        if says(Command::Stop) || says(Command::StopGroove) {
            before.groove = before.groove.min(cut);
        }
        if says(Command::Stop) {
            before.end = before.end.min(cut);
        }
    }
    let Some(root) = chord.root.resolve(key) else { return };
    let slash = chord
        .parsed
        .bass
        .as_ref()
        .and_then(|bass| bass.resolve(key))
        .map(|bass| bass.semitone % 12);
    chords.push(Chord {
        start,
        end,
        groove,
        symbol: chord.full_symbol.clone(),
        bass: slash.or_else(|| slash_bass(&chord.full_symbol)).unwrap_or(root.semitone % 12),
        velocity: struck(level + chord_louder(&chord.commands)),
        tied,
        staccato: says(Command::Staccato),
        accent: says(Command::Accent) || says(Command::AccentOnPush),
        marcato: says(Command::Marcato),
        stops,
        holds,
    });
}
