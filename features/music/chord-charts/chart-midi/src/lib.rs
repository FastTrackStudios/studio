//! A chart as MIDI, and back: the owner's "the chart reflected as MIDI,
//! so we can write an orchestra and automatically have the chart", with
//! the chart's notation held on the MIDI the way REAPER's notation editor
//! holds it (notation events on notes and at places).
//!
//! **What the MIDI holds** ([`write`]), in a MIDI item of the chart's role
//! (`midi_conventions::chart`): every chord as its tones (root in octave
//! 4), **each note spelt** (the root as the chart wrote it, the other tones
//! by the `spelling` rule from the root and quality), the chord's symbol as
//! a text event, each section's name as a marker, each key as a key
//! signature and a `KEY:` text. What a note can't say is a notation event
//! ([`names`]): on the chord's root note its written rhythm, push or pull
//! and marks; at a place the bar lines and meters, the section headers,
//! rests and spaces, cues, dynamics, hairpins, tempo changes, the chart's
//! title lines and settings; and the lyric lanes as lyric events.
//!
//! **Reading it back** ([`read`]) writes the chart's `.kf` text from the
//! MIDI. The notes are the truth: a chord whose root note was moved is
//! renamed on its new root (spelt by the note's own spelling, else the
//! rule), and a chord whose notes no longer last what its written rhythm
//! says is written with the length its notes have.
//!
//! **The same chart** is [`shape`]'s: every fact the chart says, by feature.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use chord_chart::Chart;
use chord_chart::chart::melody::MelodyNote;
use chord_chart::chart::types::{ChordInstance, Measure, RhythmElement};
use chord_chart::chart::{LayoutBreak, RepeatMark};
use chord_chart::chord::{ChordRhythm, PushPullAmount, PushPullBase};
use chord_chart::time::{MusicalPositionExt, TimeSignature};
use keyflow_lang::text::chart::parse_chart;
use keyflow_lang::text::{barlines, breaks};
use midi_conventions::chart as convention;
use midi_item::{Body, Event, EventId, MidiItem, Notation, NotationKind, Note, NoteId, TICKS_PER_QUARTER, TextKind};
use spelling::Spelling;

use crate::loudness::{Loudness, chord_louder, louder, struck};

/// A chart's melodies: by the melody's number, then each part's name, its notes (tick, text).
type Melodies = BTreeMap<usize, BTreeMap<(String, bool), Vec<(i64, String)>>>;

pub mod loudness;
pub mod piano;
pub mod shape;

/// The names of the notation events a chart's MIDI carries (custom events
/// are `keyflow.<what>`).
pub mod names {
    /// At 0: a title line's field (`title`, `subtitle`, `artist`, …) and its value.
    pub const META: &str = "keyflow.meta";
    /// At 0: a chart setting, its name and value (`REPEAT_CHORD_SYMBOLS`, `clusters`).
    pub const SETTING: &str = "keyflow.setting";
    /// A tempo, in beats a minute: at 0 the chart's, elsewhere a change.
    pub const TEMPO: &str = "keyflow.tempo";
    /// From here on eighths are played so: how far into the beat the second
    /// is, or `straight`. Only for playing: the words over the bar are its text.
    pub const FEEL: &str = "keyflow.feel";
    /// A section starts: its header word (`VS`, `[Tag]`), its bars, its note.
    pub const SECTION: &str = "keyflow.section";
    /// A bar starts: its meter (`4/4`), and `simile` for a `%` bar, `|:`
    /// and `:|3` for a repeat's start and end (its passes), `[1:2]` for an
    /// ending and its bars, `rest*4` for a long rest and its bars.
    pub const BAR: &str = "keyflow.bar";
    /// A rest or a space, its written length (`4.`).
    pub const REST: &str = "keyflow.rest";
    pub const SPACE: &str = "keyflow.space";
    /// A hairpin: `<` or `>`, start beat, bars on, end beat, placement.
    pub const HAIRPIN: &str = "keyflow.hairpin";
    /// A tempo that moves (`rit 1..+2 ->70bpm`) or comes back (`a tempo`), as
    /// a chart writes it.
    pub const PACE: &str = "keyflow.pace";
    /// A lyric lane in a section: its name.
    pub const LYRICS: &str = "keyflow.lyrics";
    /// A syllable of a later lane (a second verse): which lane, from 2, and
    /// its text as a lyric event writes it. The first lane's are lyric events.
    pub const VERSE: &str = "keyflow.verse";
    /// On a chord's root note: its rhythm as written (`//`, `_4.`, `` for a bar).
    pub const RHYTHM: &str = "keyflow.rhythm";
    /// On the root note of a slash chord whose bass is a number (`5/7`): the
    /// pitch class it is in the key, for its symbol doesn't name it.
    pub const BASS: &str = "keyflow.bass";
    /// On a chord's root note: pushed or pulled, as written (`'`, `''`, `'t`, `'_4`).
    pub const PUSH: &str = "keyflow.push";
    pub const PULL: &str = "keyflow.pull";
    /// On a chord's root note: a stop or a mark with no common name.
    pub const COMMAND: &str = "keyflow.command";
    /// A melody's note as written (`A:316`), its voice first and `cue` after
    /// it when it is another player's: on the note
    /// when it has a pitch, at its place when not (a rest, a slash).
    pub const MELODY: &str = "keyflow.melody";
    /// On a chord's root note, on a repeat's later pass: which pass. The
    /// chord sounds; the chart is read from the first pass. On a melody's
    /// notes too.
    pub const PASS: &str = "keyflow.pass";
    /// On a chord's root note: which chord of its bar it is, written, 0 up.
    pub const ROOT: &str = "keyflow.root";
    /// On a chord's root note: its symbol as the chart wrote it, where that
    /// isn't how it's shown (`Cb6add9`, shown `Cb6/9`).
    pub const SYMBOL: &str = "keyflow.symbol";
}

/// One bar of a chart where the MIDI has it: which written bar
/// (`section`, `index`), which pass, and where it starts, in quarter notes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedBar {
    pub section: usize,
    pub index: usize,
    pub pass: u32,
    pub at: f64,
}

/// A bar's length in quarter notes.
fn quarters(meter: (u8, u8)) -> f64 {
    let (n, d) = if meter.0 == 0 || meter.1 == 0 { (4, 4) } else { meter };
    f64::from(n) * 4.0 / f64::from(d)
}

/// Every written bar laid end to end from 0, the count-in first.
pub fn written_bars(chart: &Chart) -> Vec<PlacedBar> {
    let mut at = 0.0;
    let mut out = Vec::new();
    for (section, s) in chart.sections.iter().enumerate() {
        for (index, measure) in s.measures().iter().enumerate() {
            out.push(PlacedBar {
                section,
                index,
                pass: 1,
                at,
            });
            at += quarters(measure.time_signature);
        }
    }
    out
}

use chord_chart::chart::settings::{ChartSetting, SettingValue};

/// The settings a chart can write as `\name = value`.
pub const SETTINGS: [ChartSetting; 13] = [
    ChartSetting::SmartRepeats,
    ChartSetting::AutoRhythmSlashes,
    ChartSetting::PushAltersRhythm,
    ChartSetting::ChordMemory,
    ChartSetting::RepeatChordSymbols,
    ChartSetting::RepeatBarSigns,
    ChartSetting::StaffSize,
    ChartSetting::BarsPerLine,
    ChartSetting::Paper,
    ChartSetting::Footer,
    ChartSetting::CourtesySigns,
    ChartSetting::Fretboards,
    ChartSetting::Frets,
];

fn ticks(quarters: f64) -> i64 {
    (quarters * TICKS_PER_QUARTER as f64).round() as i64
}

/// How a push or pull is written (`'`, `''`, `'''`, `'t`, `':5`, `'_4`).
fn push_text(amount: &PushPullAmount) -> String {
    match amount.base {
        PushPullBase::Standard => "'".repeat(usize::from(amount.level.max(1))),
        PushPullBase::Triplet => format!("{}t", "'".repeat(usize::from(amount.level.max(1)))),
        PushPullBase::Tuplet(n) => format!("{}:{n}", "'".repeat(usize::from(amount.level.max(1)))),
        PushPullBase::Duration { .. } => format!("'_{amount}"),
    }
}

/// A written length's suffix: `4.`, `8t`, `2`.
fn value_text(d: &chord_chart::core::duration::NotationDuration) -> String {
    let mut out = format!("{}", d.note_value.denominator());
    out.push_str(&".".repeat(usize::from(d.dots)));
    if let Some(t) = &d.tuplet {
        if (t.numerator, t.denominator) == (3, 2) {
            out.push('t');
        } else {
            let _ = write!(out, ":{}", t.numerator);
        }
    }
    out
}

/// A chord's written rhythm after its symbol: `` (the bar's share), ` //`, `_4.`, with ` ~` when tied.
fn rhythm_text(rhythm: &ChordRhythm) -> String {
    match rhythm {
        ChordRhythm::Default => String::new(),
        ChordRhythm::Slashes { count, dotted, tied } => {
            format!(
                " {}{}{}",
                "/".repeat(usize::from(*count)),
                if *dotted { "." } else { "" },
                if *tied { " ~" } else { "" }
            )
        }
        ChordRhythm::Explicit(d) => format!("_{}{}", value_text(d), if d.tied { " ~" } else { "" }),
    }
}

/// A rest's or space's written length: `4.`, `4*5`, or `1` for a bar; its
/// slashes are beats of a 1/`unit` note.
fn rest_text(rhythm: &ChordRhythm, unit: u8) -> String {
    let times = |value: String, times: u16| if times > 1 { format!("{value}*{times}") } else { value };
    match rhythm {
        ChordRhythm::Explicit(d) => times(value_text(d), d.multiplier.unwrap_or(1)),
        ChordRhythm::Slashes { count, dotted, .. } => {
            let count = (*count).max(1);
            if count.is_power_of_two() && unit.is_multiple_of(count) {
                format!("{}{}", unit / count, if *dotted { "." } else { "" })
            } else if *dotted {
                times((u16::from(unit) * 2).to_string(), u16::from(count) * 3)
            } else {
                times(unit.to_string(), u16::from(count))
            }
        }
        ChordRhythm::Default => "1".into(),
    }
}

/// A section's header word: `VS`, `PRE`, `[Tag]`, `Count`.
fn header_word(section: &chord_chart::ChartSection) -> String {
    use chord_chart::sections::SectionType as T;
    match &section.section.section_type {
        T::CountIn => "Count".into(),
        T::Intro => "IN".into(),
        T::Verse => "VS".into(),
        // `PRE 8 (note)` drops its note (a known keyflow bug); `PRE-CH` keeps it.
        T::Pre(inner) if matches!(inner.as_ref(), T::Chorus) && section.section.comment.is_some() => "PRE-CH".into(),
        T::Pre(inner) if matches!(inner.as_ref(), T::Chorus) => "PRE".into(),
        T::Post(inner) if matches!(inner.as_ref(), T::Chorus) => "POST".into(),
        T::Chorus => "CH".into(),
        T::Bridge => "BR".into(),
        T::Instrumental => "INST".into(),
        T::Solo => "SOLO".into(),
        T::Interlude => "INT".into(),
        T::Outro => "OUT".into(),
        T::Custom(name) => format!("[{name}]"),
        other => other.abbreviation().to_string(),
    }
}

/// A chart key as a key signature, its tonic as the chart spells it.
fn signature(key: &chord_chart::Key) -> Option<spelling::KeySignature> {
    let minor = key.mode == chord_chart::key::ScaleMode::aeolian();
    Some(spelling::KeySignature::new(Spelling::parse(&key.root().name)?, minor))
}

fn custom(name: &str, values: impl IntoIterator<Item = impl Into<String>>) -> Body {
    Body::Notation {
        notation: Notation::custom(name, values),
    }
}

fn add(item: &mut MidiItem, at: i64, body: Body) {
    let id = EventId(item.events.len() as u64);
    item.events.insert(id, Event { at, body });
}

/// A chord's symbol as its token writes it: the token without its marks,
/// push, length and pull (`>'Cb6add9_4` is `Cb6add9`).
fn written_symbol(token: &str) -> Option<String> {
    let mut rest = token.trim_start_matches(['>', '.', '!']);
    if let Some(pushed) = rest.strip_prefix('\'') {
        rest = pushed.trim_start_matches('\'');
        if let Some(t) = rest.strip_prefix('t') {
            rest = t;
        } else if let Some(n) = rest.strip_prefix(':') {
            rest = n.trim_start_matches(|c: char| c.is_ascii_digit());
        } else if let Some(value) = rest.strip_prefix('_') {
            rest = value.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == 't');
        }
    }
    let rest = rest.trim_start_matches(['>', '.']);
    let symbol = rest.split('_').next().unwrap_or("").trim_end_matches(['\'', '/']);
    (!symbol.is_empty()).then(|| symbol.to_string())
}

/// The notation a chord's root note carries: its rhythm, push or pull, marks.
fn chord_notation(chord: &ChordInstance, nth: usize) -> Vec<Notation> {
    use chord_chart::chart::commands::Command as C;
    let mut list = vec![
        Notation::custom(names::ROOT, [nth.to_string()]),
        Notation::custom(names::RHYTHM, [rhythm_text(&chord.rhythm)]),
    ];
    if let Some(written) = written_symbol(&chord.original_token).filter(|w| *w != chord.full_symbol || w.contains('^')) {
        list.push(Notation::custom(names::SYMBOL, [written]));
    }
    if let Some((push, amount)) = &chord.push_pull {
        list.push(Notation::custom(if *push { names::PUSH } else { names::PULL }, [push_text(amount)]));
    }
    for command in &chord.commands {
        list.push(match command {
            C::Accent => Notation::new(NotationKind::Articulation, "accent"),
            C::Staccato => Notation::new(NotationKind::Articulation, "staccato"),
            C::Marcato => Notation::new(NotationKind::Articulation, "marcato"),
            C::Fermata => Notation::new(NotationKind::Articulation, "fermata"),
            other => Notation::custom(names::COMMAND, [format!("{other:?}")]),
        });
    }
    list
}

/// The chart's MIDI: its chords, spelt, and its notation, on `bars`.
pub fn write(chart: &Chart, bars: &[PlacedBar]) -> MidiItem {
    let mut item = MidiItem::new();
    let meta = &chart.metadata;
    for (field, value) in [
        ("title", &meta.title),
        ("subtitle", &meta.subtitle),
        ("artist", &meta.artist),
        ("transcriber", &meta.transcriber),
        ("composer", &meta.composer),
        ("writer", &meta.writer),
        ("part", &meta.part_name),
    ] {
        if let Some(value) = value {
            add(&mut item, 0, custom(names::META, [field, value.as_str()]));
        }
    }
    if let Some(tempo) = &chart.tempo {
        add(&mut item, 0, custom(names::TEMPO, [format!("{}", tempo.bpm)]));
    }
    let settings = &chart.settings;
    let mut written: Vec<(String, String)> = SETTINGS
        .iter()
        .filter_map(|k| {
            let value = match settings.get(*k)? {
                SettingValue::Bool(b) => b.to_string(),
                SettingValue::String(s) => s.clone(),
                SettingValue::Number(n) => n.to_string(),
            };
            Some((k.name().to_lowercase(), value))
        })
        .collect();
    if let Some(downbeat) = settings.downbeat {
        written.push(("downbeat".into(), downbeat.to_string()));
    }
    if let Some(swing) = settings.swing {
        written.push(("swing".into(), swing.to_string()));
    }
    if let Some(media) = &settings.media {
        written.push(("media".into(), format!("\"{media}\"")));
    }
    // Named on the header line, and kept as the setting it is.
    if let Some(clef) = chart.initial_clef {
        written.push(("clef".into(), clef.word().into()));
    }
    for (name, value) in written {
        add(&mut item, 0, custom(names::SETTING, [name, value]));
    }
    let loudness = Loudness::of(chart);
    let mut key = chart.initial_key.clone();
    if let Some(k) = &key {
        write_key(&mut item, 0, k);
    }
    let mut region = spelling::Region::new(key.as_ref().and_then(signature));
    // Each key change on the first bar it names (its section's bar, or the
    // next section's first when it's written after the last).
    // Each with its place in that bar, in quarters.
    let mut changes: BTreeMap<usize, Vec<(f64, &chord_chart::Key)>> = BTreeMap::new();
    for change in &chart.key_changes {
        let measure = usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0);
        let target = bars
            .iter()
            .position(|b| b.pass == 1 && ((b.section == change.section_index && b.index >= measure) || b.section > change.section_index));
        if let Some(k) = target {
            let named = (bars[k].section, bars[k].index) == (change.section_index, measure);
            let place = change.position.total_duration;
            let beat = f64::from(place.beat) + f64::from(place.subdivision) / 1000.0;
            let unit = chart.sections[bars[k].section].measures()[bars[k].index].time_signature.1.max(1);
            let from = if named { beat * 4.0 / f64::from(unit) } else { 0.0 };
            let here = changes.entry(k).or_default();
            here.retain(|(at, _)| *at < from);
            here.push((from, &change.to_key));
        }
    }
    let swung = chart.swung();
    let share = |bar: &PlacedBar| swung.get(bar.section).and_then(|bars| bars.get(bar.index)).copied().flatten();
    // The setting's, which a bar plays that nothing changes.
    let mut feel = settings.swing.filter(|share| *share > 0.5 && *share < 1.0);
    for (k, bar) in bars.iter().enumerate() {
        if share(bar) != feel {
            feel = share(bar);
            let said = feel.map_or_else(|| "straight".to_owned(), |share| share.to_string());
            add(&mut item, ticks(bar.at), custom(names::FEEL, [said]));
        }
        let Some(section) = chart.sections.get(bar.section) else { continue };
        let Some(measure) = section.measures().get(bar.index) else {
            continue;
        };
        let at = ticks(bar.at);
        let ts = measure.time_signature;
        let per_beat = 4.0 / f64::from(if ts.1 == 0 { 4 } else { ts.1 });
        for (from, change) in changes.get(&k).into_iter().flatten() {
            key = Some((*change).clone());
            region = spelling::Region::new(signature(change));
            write_key(&mut item, at + ticks(*from), change);
        }
        if bar.index == 0 && bar.pass == 1 {
            // A split section (`CH 2A`) says its number and letter.
            let word = match (section.section.number, section.section.split_letter) {
                (Some(number), Some(letter)) => format!("{} {number}{}", header_word(section), letter.to_ascii_uppercase()),
                _ => header_word(section),
            };
            let mut values = vec![word, Measure::counted(section.measures()).to_string()];
            if let Some(note) = &section.section.comment {
                values.push(note.clone());
            }
            add(&mut item, at, custom(names::SECTION, values));
            let marker = match &section.section.section_type {
                chord_chart::sections::SectionType::Custom(name) => name.clone(),
                other => other.abbreviation().to_string(),
            };
            add(&mut item, at, convention::section(at, &marker).body);
            write_lanes(&mut item, chart, bar.section, bars);
        }
        if bar.pass != 1 {
            // A bar played again is in its own key, whatever key the jump back
            // to it was made from.
            let own = bars
                .iter()
                .take(k)
                .position(|b| (b.section, b.index) == (bar.section, bar.index))
                .map(|first| {
                    changes
                        .range(..=first)
                        .next_back()
                        .and_then(|(_, here)| here.last())
                        .map_or(chart.initial_key.as_ref(), |(_, key)| Some(*key))
                });
            let own = own.flatten();
            match own.filter(|own| Some(*own) != key.as_ref()) {
                Some(own) => write_pass(
                    &mut item,
                    sounds(chart, bars, k),
                    measure,
                    chart,
                    &mut spelling::Region::new(signature(own)),
                    at,
                    bar,
                    &loudness,
                ),
                None => write_pass(&mut item, sounds(chart, bars, k), measure, chart, &mut region, at, bar, &loudness),
            }
            write_melodies(&mut item, measure, chart, at, bar, &loudness);
            continue;
        }
        let mut values = vec![format!("{}/{}", ts.0, ts.1)];
        match measure.simile_run {
            Some(run) if run.is_first() => values.push(format!("simile*{}", run.bars)),
            _ if measure.simile => values.push("simile".into()),
            _ => {}
        }
        if let Some(run) = measure.rest_run.filter(|run| run.is_first()) {
            values.push(format!("rest*{}", run.bars));
        }
        // `x4` at its line's end is written out after it; the count of a
        // `:|x4` is the sign's own.
        let copied = section.measures().get(bar.index + 1).is_some_and(|next| next.plays_back.is_some());
        let closes = matches!(measure.end_repeat, RepeatMark::Backward);
        if measure.repeat_count > 1 && (copied || !closes) {
            values.push(format!("x{}", measure.repeat_count));
        }
        if measure.pickup.is_some() {
            values.push("pickup".into());
        }
        if matches!(measure.start_repeat, RepeatMark::Forward) {
            values.push("|:".into());
        }
        if closes {
            values.push(format!(":|{}", if copied { 2 } else { measure.repeat_count.max(2) }));
        }
        if let Some(starts) = measure.starts {
            values.push(breaks::written(starts).into());
        }
        if let Some(line) = barlines::written(measure.end_barline) {
            values.push(line.into());
        }
        if let Some(volta) = &measure.volta_start {
            let numbers: Vec<String> = volta.numbers.iter().map(u8::to_string).collect();
            let length = if volta.length_measures > 1 {
                format!(":{}", volta.length_measures)
            } else {
                String::new()
            };
            values.push(format!("[{}{length}]", numbers.join(",")));
        }
        add(&mut item, at, custom(names::BAR, values));
        let mut nth = 0;
        let unit = if ts.1 == 0 { 4 } else { ts.1 };
        for (element, Sounds { written, start, end }) in measure.rhythm_elements.iter().zip(sounds(chart, bars, k)) {
            let place = at + ticks(written);
            match element {
                RhythmElement::Chord(chord) if chord.full_symbol == "s" => {
                    add(&mut item, place, custom(names::SPACE, [rest_text(&chord.rhythm, unit)]))
                }
                RhythmElement::Chord(chord) => {
                    let velocity = struck(loudness.at(bar.section, bar.index, start) + chord_louder(&chord.commands));
                    let start = (at + ticks(start)).max(0);
                    let end = (at + ticks(end)).max(start + 1);
                    let key = chart.key_of(bar.section, bar.index, chord);
                    write_chord(&mut item, chord, key, &mut region, (start, end - start, velocity), nth);
                    nth += 1;
                }
                RhythmElement::Rest(rest) => add(&mut item, place, custom(names::REST, [rest_text(&rest.rhythm, unit)])),
                RhythmElement::Space(space) => add(&mut item, place, custom(names::SPACE, [rest_text(&space.rhythm, unit)])),
            }
        }
        write_marks(&mut item, measure, at, per_beat);
        write_melodies(&mut item, measure, chart, at, bar, &loudness);
    }
    for change in &chart.tempo_changes {
        // Its place is its bar within its section, and the beat in that bar;
        // one written after a section's last bar is at that bar's end.
        let index = change.position.total_duration.measure as usize;
        let beat = f64::from(change.position.total_duration.beat) + f64::from(change.position.total_duration.subdivision) / 1000.0;
        let bpm = format!("{}", change.to_tempo.bpm);
        if let Some(bar) = bars
            .iter()
            .find(|b| b.section == change.section_index && b.index == index && b.pass == 1)
        {
            // In the bar's own beats: an eighth is half a quarter.
            let unit = chart.sections[bar.section]
                .measures()
                .get(bar.index)
                .map_or(4, |measure| measure.time_signature.1.max(1));
            add(&mut item, ticks(bar.at + beat * 4.0 / f64::from(unit)), custom(names::TEMPO, [bpm]));
        } else if let Some(last) = bars.iter().rev().find(|b| b.section == change.section_index && b.pass == 1) {
            let length = chart.sections[last.section]
                .measures()
                .get(last.index)
                .map_or(4.0, |m| quarters(m.time_signature));
            add(&mut item, ticks(last.at + length), custom(names::TEMPO, [bpm, "after".into()]));
        }
    }
    item
}

/// The notes the piano plays for the chord written `quarters` from the
/// barline of a chart's bar (the bar `index` of its section `section`), voiced
/// as playback voices it there the first time through. Empty: no chord is
/// written there.
#[must_use]
pub fn chord_heard(chart: &Chart, section: usize, index: usize, quarters: f64) -> Vec<u8> {
    let bars = written_bars(chart);
    let Some(k) = bars.iter().position(|bar| (bar.section, bar.index) == (section, index)) else {
        return Vec::new();
    };
    let elements = chart.sections[section].measures()[index].rhythm_elements.iter();
    let start = elements
        .zip(sounds(chart, &bars, k))
        .find(|(element, sounds)| matches!(element, RhythmElement::Chord(_)) && (sounds.written - quarters).abs() < 0.01)
        .map(|(_, sounds)| (ticks(bars[k].at) + ticks(sounds.start)).max(0));
    start.map_or_else(Vec::new, |start| piano::chord_at(&write(chart, &bars), start))
}

/// Where a chord or rest is in its bar, in quarter notes from the barline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sounds {
    /// Where it's written.
    pub written: f64,
    /// Where it's heard: before that when it's pushed, after when pulled.
    pub start: f64,
    /// Where the next one is heard, or its own end before a rest.
    pub end: f64,
}

/// How much later than it is written `element` is heard, in quarter notes: a
/// push's is below 0.
fn late(element: &RhythmElement) -> f64 {
    match element {
        RhythmElement::Chord(chord) => chord
            .push_pull
            .map_or(0.0, |(push, amount)| if push { -amount.to_beats() } else { amount.to_beats() }),
        RhythmElement::Rest(_) | RhythmElement::Space(_) => 0.0,
    }
}

/// When each chord and rest of played bar `k` is heard. The chart's lengths
/// have the pushes and pulls in them (what is before a chord gives or takes
/// its time): taken out again, they are the lengths written.
#[must_use]
pub fn sounds(chart: &Chart, bars: &[PlacedBar], k: usize) -> Vec<Sounds> {
    let measures = |bar: &PlacedBar| chart.sections.get(bar.section).map(|section| section.measures());
    let Some((measures_here, measure)) = measures(&bars[k]).and_then(|all| Some((all, all.get(bars[k].index)?))) else {
        return Vec::new();
    };
    let (over, under) = measure.time_signature;
    let meter = TimeSignature::new(u32::from(over), u32::from(under.max(1)));
    let per_beat = 4.0 / f64::from(under.max(1));
    let elements = &measure.rhythm_elements;
    let chord = |element: &RhythmElement| matches!(element, RhythmElement::Chord(_));
    let after = measures_here.get(bars[k].index + 1).and_then(|next| next.rhythm_elements.first());
    let mut at = 0.0;
    let mut out: Vec<Sounds> = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        let mut length = element.duration().to_beats(meter) * per_beat;
        let own = late(element);
        if chord(element) {
            length += own.abs();
        }
        // The next one's push or pull: a chord was lengthened by either, a
        // rest shortened by a push and lengthened by a pull.
        let next = elements.get(i + 1).or(after).map_or(0.0, late);
        length -= if chord(element) { next.abs() } else { next };
        out.push(Sounds {
            written: at,
            start: at + own,
            end: at + length,
        });
        at += length;
    }
    // Each chord until the next is heard, over the barline too.
    let next_bar = bars
        .get(k + 1)
        .and_then(|next| measures(next)?.get(next.index)?.rhythm_elements.first());
    for i in 0..out.len() {
        if chord(&elements[i])
            && let Some(next) = elements.get(i + 1).or(next_bar)
        {
            out[i].end += late(next);
        }
    }
    out
}

/// A repeat's later pass of a bar: its chords sound, marked with their pass
/// and with what says how they're played.
#[allow(clippy::too_many_arguments)]
fn write_pass(
    item: &mut MidiItem,
    sounds: Vec<Sounds>,
    measure: &chord_chart::chart::types::Measure,
    chart: &Chart,
    region: &mut spelling::Region,
    at: i64,
    bar: &PlacedBar,
    loudness: &Loudness,
) {
    for (element, Sounds { start, end, .. }) in measure.rhythm_elements.iter().zip(sounds) {
        if let RhythmElement::Chord(chord) = element
            && chord.full_symbol != "s"
        {
            let velocity = struck(loudness.at(bar.section, bar.index, start) + chord_louder(&chord.commands));
            let start = (at + ticks(start)).max(0);
            let end = (at + ticks(end)).max(start + 1);
            let first = item.notes.len() as u64;
            let key = chart.key_of(bar.section, bar.index, chord);
            write_chord(item, chord, key, region, (start, end - start, velocity), 0);
            if let Some(notation) = item.notation.get_mut(&NoteId(first)) {
                notation.retain(|n| n.kind == NotationKind::Articulation || [names::RHYTHM, names::BASS].contains(&n.name.as_str()));
                notation.insert(0, Notation::custom(names::PASS, [bar.pass.to_string()]));
            }
        }
    }
}

fn write_key(item: &mut MidiItem, at: i64, key: &chord_chart::Key) {
    let Some(signature) = signature(key) else { return };
    let sharps = i8::try_from(signature.sharps().clamp(-7, 7)).unwrap_or(0);
    for event in convention::key(at, sharps, signature.minor, &signature.name()) {
        add(item, at, event.body);
    }
}

/// `chord` from `start` for `length`, struck at `velocity`.
fn write_chord(
    item: &mut MidiItem,
    chord: &ChordInstance,
    key: Option<&chord_chart::Key>,
    region: &mut spelling::Region,
    (start, length, velocity): (i64, i64, u8),
    nth: usize,
) {
    let Some(root) = chord.root.resolve(key) else { return };
    let intervals: Vec<u8> = chord.parsed.semitone_sequence().into_iter().filter(|s| *s != 0).collect();
    let tones = spelling::chord_tones(&intervals);
    let root_spelling = Spelling::parse(&root.name).filter(|s| s.names(root.semitone));
    let Some(notes) = convention::chord(root.semitone % 12, &intervals, start, length) else {
        return;
    };
    for (n, note) in notes.into_iter().enumerate() {
        let spelt = match root_spelling {
            Some(r) => region.spell(note.pitch, (n == 0).then_some(r), Some(spelling::Chord { root: r, tones: &tones })),
            None => region.spell(note.pitch, None, None),
        };
        let id = NoteId(item.notes.len() as u64);
        item.notes.insert(
            id,
            Note {
                spelling: Some(spelt),
                velocity,
                ..note
            },
        );
        if n == 0 {
            let mut notation = chord_notation(chord, nth);
            let numbered = chord.parsed.bass.as_ref().filter(|bass| bass.resolved_note().is_none());
            if let Some(bass) = numbered.and_then(|bass| bass.resolve(key)) {
                notation.push(Notation::custom(names::BASS, [(bass.semitone % 12).to_string()]));
            }
            item.notation.insert(id, notation);
        }
    }
    add(item, start, convention::symbol(start, &chord.full_symbol).body);
}

/// The channel a melody's first voice is on (the chords are on 0).
pub const MELODY_CHANNEL: u8 = 1;

/// The MIDI pitch of `spelling` in the octave its letter is in: `Cb:4` is
/// the B below middle C, `B#:3` middle C.
fn pitch_of(spelling: Spelling, octave: u8) -> Option<u8> {
    let pitch = (i32::from(octave) + 1) * 12 + spelling.letter.natural() + i32::from(spelling.accidental);
    u8::try_from(pitch).ok().filter(|pitch| *pitch < 128)
}

/// What a melody's note sounds: its pitch, a scale degree's in `key`, and
/// the rest of its chord's. Empty for a rest, a slash, and a note whose
/// octave isn't known.
fn sounding(note: &MelodyNote, key: Option<&chord_chart::Key>) -> Vec<(Spelling, u8)> {
    // A degree with no key is no note yet. A natural is its letter alone.
    let natural = |name: &str| Spelling::parse(name.trim_end_matches('n'));
    let note = &key.map_or_else(|| note.clone(), |key| note.sounded_in(key));
    let own = natural(&note.pitch)
        .filter(|_| note.scale_degree.is_none() || key.is_some())
        .map(|spelling| (spelling, note.octave));
    let more = note
        .extra_pitches
        .iter()
        .filter_map(|(name, octave)| Some((natural(name)?, octave.or(note.octave))));
    own.into_iter()
        .chain(more)
        .filter_map(|(spelling, octave)| Some((spelling, pitch_of(spelling, octave?)?)))
        .collect()
}

/// A bar's melodies (`<< … ; m{ … } >>`): a pitched note as MIDI notes on
/// [`MELODY_CHANNEL`] (plus its voice), each spelt by its own name; a rest
/// or a slash as notation at its place. Each carries its written token. On
/// a repeat's later pass only the notes are, marked with it, as are a
/// chord's notes after the first, which the first one's token writes.
fn write_melodies(
    item: &mut MidiItem,
    measure: &chord_chart::chart::types::Measure,
    chart: &Chart,
    at: i64,
    bar: &PlacedBar,
    loudness: &Loudness,
) {
    let per_quarter = f64::from(measure.time_signature.1.max(1)) / 4.0;
    // Melodies one after another in a bar are one voice that runs on.
    let mut reached: BTreeMap<u8, f64> = BTreeMap::new();
    for melody in &measure.melodies {
        let voice = melody.voice;
        let beat = reached.entry(voice).or_default();
        for note in &melody.notes {
            let length = note_length(note);
            // A number is in the key where it is sung.
            let key = chart.key_at(bar.section, bar.index, *beat * per_quarter);
            let sounds = sounding(note, key);
            // A slash, rest or space has no pitch: its octave (which the
            // parser gives a slash) isn't written.
            let written = match note.octave {
                Some(octave) if note.scale_degree.is_none() && Spelling::parse(note.pitch.trim_end_matches('n')).is_none() => {
                    note.to_string().replacen(&format!(":{octave}"), "", 1)
                }
                _ => note.to_string(),
            };
            let cue = melody.cue.then(|| "cue".to_owned());
            let token = Notation::custom(names::MELODY, [voice.to_string(), written].into_iter().chain(cue));
            let start = at + ticks(*beat);
            if sounds.is_empty() && bar.pass == 1 {
                add(item, start, Body::Notation { notation: token.clone() });
            }
            for (nth, (spelt, pitch)) in sounds.into_iter().enumerate() {
                let id = NoteId(item.notes.len() as u64);
                let channel = MELODY_CHANNEL.saturating_add(voice).min(15);
                let marked = |name: &str| note.articulations.iter().any(|mark| mark == name);
                // The tune over its chords.
                let level = loudness.at(bar.section, bar.index, *beat) + 10.0 + louder(marked("marcato"), marked("accent"));
                let sounding = Note {
                    channel,
                    spelling: Some(spelt),
                    ..Note::new(start, ticks(length).max(1), pitch, struck(level))
                };
                item.notes.insert(id, sounding);
                let pass = (bar.pass != 1 || nth > 0).then(|| Notation::custom(names::PASS, [bar.pass.to_string()]));
                item.notation.insert(id, pass.into_iter().chain([token.clone()]).collect());
            }
            *beat += length;
        }
    }
}

/// How long a melody's note is, in quarters.
fn note_length(note: &MelodyNote) -> f64 {
    4.0 / f64::from(note.duration.max(1)) * if note.dotted { 1.5 } else { 1.0 } * note.tuplet.map_or(1.0, |ratio| ratio.as_f64())
}

/// The lane a melody's note is written in: its voice, and whether it's cue notes.
fn lane_of(token: &Notation) -> (String, bool) {
    let voice = token.values.first().cloned().unwrap_or_else(|| "0".to_owned());
    (voice, token.values.get(2).is_some_and(|kind| kind == "cue"))
}

/// A melody token with its pitch written as `note` now is (`A:316` → `Bb:316`).
fn melody_token(token: &str, note: &Note) -> String {
    let tie = if token.starts_with('~') { "~" } else { "" };
    let body = token.trim_start_matches('~');
    let name_end = body
        .char_indices()
        .skip(1)
        .find(|(_, c)| !matches!(c, '#' | 'b' | 'n'))
        .map_or(body.len(), |(i, _)| i);
    let Some(written) = Spelling::parse(body[..name_end].trim_end_matches('n')) else {
        return token.to_string();
    };
    let rest = &body[name_end..];
    let Some(after) = rest.strip_prefix(':') else {
        return token.to_string();
    };
    let octave_end = after.char_indices().next().map_or(0, |(i, c)| i + c.len_utf8());
    let written_pitch = after[..octave_end].parse::<u8>().ok().and_then(|octave| pitch_of(written, octave));
    if written_pitch == Some(note.pitch) {
        return token.to_string();
    }
    let spelt = note.spelling.unwrap_or_else(|| Spelling::plain(note.pitch, false));
    let octave = (i32::from(note.pitch) - i32::from(spelt.accidental)) / 12 - 1;
    format!("{tie}{spelt}:{octave}{}", &after[octave_end..])
}

fn placement(p: &chord_chart::chart::notations::Placement) -> &'static str {
    if matches!(p, chord_chart::chart::notations::Placement::Above) {
        "above"
    } else {
        "below"
    }
}

fn write_marks(item: &mut MidiItem, measure: &chord_chart::chart::types::Measure, at: i64, per_beat: f64) {
    let beat_at = |beat: f64| at + ticks(beat * per_beat);
    for cue in &measure.text_cues {
        let group = match &cue.group {
            chord_chart::chart::cues::InstrumentGroup::Custom(name) => name.clone(),
            other => format!("{other:?}").to_lowercase(),
        };
        let beat = cue.beat.map_or(String::new(), |b| b.to_string());
        let when = cue.beat.map_or(0.0, |b| f64::from(b.max(1) - 1));
        item.events.insert(
            EventId(item.events.len() as u64),
            Event {
                at: beat_at(when),
                body: Body::Notation {
                    notation: Notation::new(NotationKind::Text, cue.text.clone()).with_values(["cue".to_string(), group, beat]),
                },
            },
        );
    }
    for text in &measure.staff_text {
        let values = [
            "staff".to_string(),
            text.beat.to_string(),
            placement(&text.placement).into(),
            format!("{}{}{}", u8::from(text.boxed), u8::from(text.bold), u8::from(text.italic)),
        ];
        add(
            item,
            beat_at(f64::from(text.beat.max(1) - 1)),
            Body::Notation {
                notation: Notation::new(NotationKind::Text, text.text.clone()).with_values(values),
            },
        );
    }
    for marking in &measure.dynamics {
        let beat = marking.beat.map_or(String::new(), |b| b.to_string());
        add(
            item,
            beat_at(f64::from(marking.beat.unwrap_or(0))),
            Body::Notation {
                notation: Notation::new(NotationKind::Dynamic, marking.text.clone()).with_values(["marking".to_string(), beat]),
            },
        );
    }
    for dynamic in &measure.classical_dynamics {
        let level = format!("{:?}", dynamic.level).to_lowercase();
        let values = ["level".to_string(), dynamic.beat.to_string(), placement(&dynamic.placement).into()];
        add(
            item,
            beat_at(f64::from(dynamic.beat.max(1) - 1)),
            Body::Notation {
                notation: Notation::new(NotationKind::Dynamic, level).with_values(values),
            },
        );
    }
    for hairpin in &measure.hairpins {
        let kind = if format!("{:?}", hairpin.kind).to_lowercase().contains("cresc") {
            "<"
        } else {
            ">"
        };
        let values = [
            kind.to_string(),
            hairpin.start_beat.to_string(),
            hairpin.end_measure_offset.to_string(),
            hairpin.end_beat.to_string(),
            placement(&hairpin.placement).into(),
        ];
        add(
            item,
            beat_at(f64::from(hairpin.start_beat.max(1) - 1)),
            custom(names::HAIRPIN, values),
        );
    }
    for pace in &measure.pace {
        add(
            item,
            beat_at(f64::from(pace.beat().max(1) - 1)),
            custom(names::PACE, [pace.written()]),
        );
    }
}

/// A section's lyric lanes as lyric events: each syllable at its bar and
/// beat, a hyphen after one that joins the next, a carriage return after
/// one that ends a line. The lanes after the first are later verses of the
/// same bars: each syllable says which.
fn write_lanes(item: &mut MidiItem, chart: &Chart, section: usize, bars: &[PlacedBar]) {
    let Some(s) = chart.sections.get(section) else { return };
    let start = bars.iter().position(|b| b.section == section && b.pass == 1 && b.index == 0);
    let Some(start) = start else { return };
    let lanes = s.tracks.iter().filter_map(|track| Some((track, track.lyrics.as_ref()?)));
    for (verse, (track, line)) in (1..).zip(lanes) {
        let lane_at = ticks(bars[start].at);
        let name = track.name.clone().unwrap_or_default();
        if !line.timed {
            // Words with no place: kept as written, not all sung on bar 1.
            add(item, lane_at, custom(names::LYRICS, [name, line.to_chord_text()]));
            continue;
        }
        add(item, lane_at, custom(names::LYRICS, [name]));
        for syllable in &line.syllables {
            let Some(bar) = bars
                .iter()
                .find(|b| b.section == section && b.pass == 1 && b.index == syllable.measure_index)
            else {
                continue;
            };
            let ts = s.measures().get(syllable.measure_index).map_or((4, 4), |m| m.time_signature);
            let per_beat = 4.0 / f64::from(if ts.1 == 0 { 4 } else { ts.1 });
            let mut text = syllable.text.clone();
            if syllable.hyphen_after {
                text.push('-');
            }
            if syllable.line_break_after {
                text.push('\r');
            }
            let body = if verse == 1 {
                Body::Text {
                    kind: TextKind::Lyric,
                    text,
                }
            } else {
                custom(names::VERSE, [verse.to_string(), text])
            };
            add(item, ticks(bar.at + f64::from(syllable.beat) * per_beat), body);
        }
    }
}

/// Whether a chart opening with `title` alone on its line is called that:
/// `Intro` would be its first section.
fn reads_as_a_title(title: &str) -> bool {
    parse_chart(&format!("{title}\n#C 120bpm 4/4\n\nVS 1\nC\n"))
        .is_ok_and(|chart| chart.metadata.title.as_deref() == Some(title) && chart.sections.len() == 1)
}

/// Why a MIDI item isn't a chart that can be read back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotAChart {
    #[error("it has no bars (no `keyflow.bar` notation)")]
    NoBars,
}

/// One bar as the MIDI holds it.
#[derive(Debug, Default)]
struct Bar {
    at: i64,
    meter: (u8, u8),
    simile: bool,
    /// A sign for several bars opens here, this many (`%%`).
    similes: Option<usize>,
    /// A long rest opens here, this many bars (`R1*4`).
    rests: Option<usize>,
    /// A repeat starts here (`|:`), ends here (`:|`, its passes).
    opens: bool,
    /// It leads into the next bar's meter (`!T1/4 pickup`), and isn't counted.
    pickup: bool,
    closes: Option<u32>,
    /// An ending starts here, as written (`[1]`, `[1:2]`).
    ending: Option<String>,
    /// It starts a line or a page (`\break`, `\pageBreak`).
    starts: Option<LayoutBreak>,
    /// The line it's closed with, as written (`\doubleBar`).
    line: Option<&'static str>,
    /// Played this many times (`xN` at the end of its line).
    repeat: u32,
    section: Option<Vec<String>>,
    /// Its lyric lanes: each one's name, and its words when they have no place.
    lanes: Vec<(String, Option<String>)>,
}

/// A syllable as the MIDI holds it: where, of which lane (from 1), its text.
#[derive(Debug)]
struct Sung {
    at: i64,
    verse: usize,
    text: String,
}

/// A place's notation and what it is.
enum Mark<'a> {
    Rest(&'a str),
    Space(&'a str),
    /// `lengths`: the one written, and the one its notes have (a chart kept
    /// before a push was taken from the chord before it has only that).
    Chord {
        symbol: String,
        notation: &'a [Notation],
        lengths: [i64; 2],
    },
}

fn values(notation: &Notation) -> Vec<&str> {
    notation.values.iter().map(String::as_str).collect()
}

/// The root of a symbol as written (`C#` of `C#m7/G#`), and the rest.
fn split_root(symbol: &str) -> Option<(Spelling, &str)> {
    let end = symbol
        .char_indices()
        .skip(1)
        .find(|(_, c)| !matches!(c, '#' | 'b'))
        .map_or(symbol.len(), |(i, _)| i);
    // `Cb5`: a flat that's really the start of the quality isn't read here; a
    // symbol whose root doesn't parse is kept as written.
    Some((Spelling::parse(&symbol[..end])?, &symbol[end..]))
}

/// The chart's `.kf` text, from its MIDI.
///
/// # Errors
///
/// The item has no bars: it isn't a chart's MIDI.
pub fn read(item: &MidiItem) -> Result<String, NotAChart> {
    let mut at_zero: Vec<&Notation> = Vec::new();
    let mut bars: Vec<Bar> = Vec::new();
    let mut places: BTreeMap<i64, Vec<&Event>> = BTreeMap::new();
    for event in item.events.values() {
        places.entry(event.at).or_default().push(event);
    }
    for (at, events) in &places {
        for event in events {
            if let Body::Notation { notation } = &event.body
                && notation.name == names::BAR
            {
                let meter = values(notation)
                    .first()
                    .and_then(|m| m.split_once('/'))
                    .and_then(|(n, d)| Some((n.parse().ok()?, d.parse().ok()?)))
                    .unwrap_or((4, 4));
                let repeat = notation.values.iter().find_map(|v| v.strip_prefix('x')?.parse().ok()).unwrap_or(1);
                bars.push(Bar {
                    at: *at,
                    meter,
                    simile: notation.values.iter().any(|v| v == "simile"),
                    similes: notation
                        .values
                        .iter()
                        .find_map(|v| v.strip_prefix("simile*")?.parse().ok().filter(|bars| matches!(bars, 2 | 4))),
                    rests: notation
                        .values
                        .iter()
                        .find_map(|v| v.strip_prefix("rest*")?.parse().ok().filter(|bars| *bars > 0)),
                    pickup: notation.values.iter().any(|v| v == "pickup"),
                    opens: notation.values.iter().any(|v| v == "|:"),
                    closes: notation.values.iter().find_map(|v| v.strip_prefix(":|")?.parse().ok()),
                    ending: notation.values.iter().find(|v| v.starts_with('[')).cloned(),
                    starts: notation.values.iter().find_map(|v| breaks::parse_break(v)),
                    line: notation.values.iter().find_map(|v| barlines::written(barlines::parse_barline(v)?)),
                    repeat,
                    ..Bar::default()
                });
            }
        }
    }
    if bars.is_empty() {
        return Err(NotAChart::NoBars);
    }
    let starts: Vec<i64> = bars.iter().map(|b| b.at).collect();
    let bar_of = |at: i64| starts.iter().rposition(|b| *b <= at).unwrap_or(0);
    let mut marks: BTreeMap<usize, Vec<(i64, String)>> = BTreeMap::new();
    let mut before: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut elements: BTreeMap<usize, Vec<(i64, Mark)>> = BTreeMap::new();
    let mut lyrics: Vec<Sung> = Vec::new();
    let mut tempos: Vec<(i64, String, bool)> = Vec::new();
    let mut keys: Vec<(i64, String)> = Vec::new();
    let mut melodies: Melodies = BTreeMap::new();
    for (at, events) in &places {
        for event in events {
            match &event.body {
                Body::Notation { notation } => {
                    let v = values(notation);
                    let n = bar_of(*at);
                    match (notation.kind, notation.name.as_str()) {
                        (NotationKind::Custom, names::META | names::SETTING) => at_zero.push(notation),
                        (NotationKind::Custom, names::TEMPO)
                            if *at == 0 && tempos.is_empty() && !at_zero.iter().any(|z| z.name == names::TEMPO) =>
                        {
                            at_zero.push(notation)
                        }
                        (NotationKind::Custom, names::TEMPO) => {
                            tempos.push((*at, v.first().copied().unwrap_or_default().to_string(), v.get(1) == Some(&"after")))
                        }
                        (NotationKind::Custom, names::SECTION) => bars[n].section = Some(notation.values.clone()),
                        (NotationKind::Custom, names::LYRICS) => bars[n].lanes.push((
                            v.first().copied().unwrap_or_default().to_string(),
                            v.get(1).map(|words| (*words).to_owned()),
                        )),
                        (NotationKind::Custom, names::VERSE) => {
                            if let Some((verse, text)) = v.first().and_then(|n| n.parse().ok()).zip(v.get(1)) {
                                lyrics.push(Sung {
                                    at: *at,
                                    verse,
                                    text: (*text).to_owned(),
                                });
                            }
                        }
                        (NotationKind::Custom, names::REST) => elements
                            .entry(n)
                            .or_default()
                            .push((*at, Mark::Rest(notation.values.first().map_or("", String::as_str)))),
                        (NotationKind::Custom, names::SPACE) => elements
                            .entry(n)
                            .or_default()
                            .push((*at, Mark::Space(notation.values.first().map_or("", String::as_str)))),
                        (NotationKind::Custom, names::MELODY) => {
                            melodies
                                .entry(n)
                                .or_default()
                                .entry(lane_of(notation))
                                .or_default()
                                .push((*at, v.get(1).copied().unwrap_or("").to_string()));
                        }
                        (NotationKind::Custom, names::PACE) => {
                            before.entry(n).or_default().extend(v.first().map(|words| (*words).to_owned()));
                        }
                        (NotationKind::Custom, names::HAIRPIN) => {
                            let (on, beat) = (v.get(2).copied().unwrap_or("0"), v.get(3).copied().unwrap_or("4"));
                            let end = match (on, beat) {
                                // To the end of that bar, however many beats it has.
                                (on, "255") => format!("+{on}"),
                                ("0", beat) => beat.to_string(),
                                (on, beat) => format!("+{on}:{beat}"),
                            };
                            let above = if v.get(4) == Some(&"above") { " above" } else { "" };
                            before.entry(n).or_default().push(format!(
                                "hairpin {} {}..{end}{above}",
                                v.first().unwrap_or(&"<"),
                                v.get(1).unwrap_or(&"1")
                            ));
                        }
                        (NotationKind::Text, _) if v.first() == Some(&"cue") => {
                            let beat = v.get(2).filter(|b| !b.is_empty()).map_or(String::new(), |b| format!("@{b}"));
                            before
                                .entry(n)
                                .or_default()
                                .push(format!("@{}{beat} \"{}\"", v.get(1).unwrap_or(&"all"), notation.name));
                        }
                        (NotationKind::Text, _) if v.first() == Some(&"staff") => {
                            let above = if v.get(2) == Some(&"above") { "^" } else { "" };
                            marks.entry(n).or_default().push((
                                *at,
                                format!("{above}\"{}\"", notation.name.replace('\\', "\\\\").replace('"', "\\\"")),
                            ));
                        }
                        (NotationKind::Dynamic, _) if v.first() == Some(&"level") => {
                            let beat = v.get(1).filter(|b| **b != "1").map_or(String::new(), |b| format!("@{b}"));
                            let above = if v.get(2) == Some(&"above") { " above" } else { "" };
                            before.entry(n).or_default().push(format!("dyn {}{beat}{above}", notation.name));
                        }
                        // `<Build>:3`
                        (NotationKind::Dynamic, _) => {
                            let beat = v.get(1).filter(|b| !b.is_empty()).map_or(String::new(), |b| format!(":{b}"));
                            before.entry(n).or_default().push(format!("<{}>{beat}", notation.name));
                        }
                        _ => {}
                    }
                }
                Body::Text {
                    kind: TextKind::Text,
                    text,
                } if text.starts_with(convention::KEY_PREFIX) => {
                    keys.push((*at, text[convention::KEY_PREFIX.len()..].to_string()));
                }
                Body::Text {
                    kind: TextKind::Lyric,
                    text,
                } => lyrics.push(Sung {
                    at: *at,
                    verse: 1,
                    text: text.clone(),
                }),
                _ => {}
            }
        }
    }
    // The chords: the notes starting together, named by their symbol (or
    // their root note, when it has moved), written by their root's notation.
    let mut starts: BTreeMap<i64, Vec<(&NoteId, &Note)>> = BTreeMap::new();
    for (id, note) in &item.notes {
        if note.channel >= MELODY_CHANNEL && item.notation.get(id).is_some_and(|l| l.iter().any(|n| n.name == names::PASS)) {
            continue;
        }
        if let Some(token) = item.notation.get(id).and_then(|l| l.iter().find(|n| n.name == names::MELODY)) {
            let written = melody_token(token.values.get(1).map_or("", String::as_str), note);
            melodies
                .entry(bar_of(note.start))
                .or_default()
                .entry(lane_of(token))
                .or_default()
                .push((note.start, written));
            continue;
        }
        starts.entry(note.start).or_default().push((id, note));
    }
    // How much earlier each chord is heard than written, by where it starts.
    let early_of = |notation: &[Notation]| {
        notation
            .iter()
            .find(|n| n.name == names::PUSH || n.name == names::PULL)
            .map_or(0, |n| {
                let beats = push_beats(n.values.first().map_or("'", String::as_str));
                if n.name == names::PUSH { ticks(beats) } else { -ticks(beats) }
            })
    };
    let early: BTreeMap<i64, i64> = starts
        .iter()
        .filter_map(|(start, notes)| {
            let early = notes
                .iter()
                .filter_map(|(id, _)| item.notation.get(id))
                .map(|notation| early_of(notation))
                .find(|early| *early != 0)?;
            Some((*start, early))
        })
        .collect();
    for (start, notes) in &starts {
        let marked = |id: &NoteId| {
            item.notation
                .get(id)
                .is_some_and(|l| l.iter().any(|n| n.name == names::ROOT || n.name == names::PASS))
        };
        let Some((root_id, root)) = notes
            .iter()
            .find(|(id, _)| marked(id))
            .or_else(|| notes.iter().min_by_key(|(_, n)| n.pitch))
            .copied()
        else {
            continue;
        };
        let notation: &[Notation] = item.notation.get(root_id).map_or(&[], Vec::as_slice);
        if notation.iter().any(|n| n.name == names::PASS) {
            continue;
        }
        let written = places.get(start).and_then(|events| {
            events.iter().find_map(|e| match &e.body {
                Body::Text {
                    kind: TextKind::Text,
                    text,
                } if !text.starts_with(convention::KEY_PREFIX) => Some(text.clone()),
                _ => None,
            })
        });
        let as_written = notation
            .iter()
            .find(|n| n.name == names::SYMBOL)
            .and_then(|n| n.values.first())
            // Items made before slashes were kept apart end in them.
            .map(|symbol| symbol.trim_end_matches('/').to_owned());
        let written = as_written.or(written);
        let symbol = match written.as_deref().and_then(|w| split_root(w).map(|(r, rest)| (w, r, rest))) {
            Some((w, r, _)) if r.names(root.pitch) => w.to_string(),
            Some((_, _, rest)) => format!("{}{rest}", root.spelling.unwrap_or_else(|| Spelling::plain(root.pitch, false))),
            None => written.unwrap_or_else(|| root.spelling.unwrap_or_else(|| Spelling::plain(root.pitch, false)).to_string()),
        };
        // Where it's written: a push sounds early, a pull late.
        let written_at = start + early_of(notation);
        // It's heard until the next chord is, which may be pushed too.
        let end = start + root.length;
        let written_end = end + early.get(&end).copied().unwrap_or(0);
        let n = bar_of(written_at);
        elements.entry(n).or_default().push((
            written_at,
            Mark::Chord {
                symbol,
                notation,
                lengths: [written_end - written_at, root.length],
            },
        ));
    }
    Ok(text(
        &bars,
        &at_zero,
        &mut elements,
        &marks,
        &before,
        &lyrics,
        &tempos,
        &keys,
        &melodies,
    ))
}

/// How long a push written `text` is, in quarter notes.
fn push_beats(text: &str) -> f64 {
    let level = text.chars().take_while(|c| *c == '\'').count().max(1) as i32;
    let rest = &text[level as usize..];
    let base = 0.5 / f64::from(2_i32.pow((level - 1) as u32));
    if let Some(value) = rest.strip_prefix('_') {
        return value_beats(value);
    }
    if rest == "t" {
        return base * 2.0 / 3.0;
    }
    if let Some(n) = rest.strip_prefix(':').and_then(|n| n.parse::<f64>().ok()) {
        let power = 2f64.powf(n.log2().floor());
        return base * power / n;
    }
    base
}

/// A written length (`4.`, `8t`, `2`) in quarter notes.
fn value_beats(text: &str) -> f64 {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    let mut beats = 4.0 / digits.parse::<f64>().unwrap_or(4.0);
    let rest = &text[digits.len()..];
    let dots = rest.chars().filter(|c| *c == '.').count();
    let mut add = beats / 2.0;
    for _ in 0..dots {
        beats += add;
        add /= 2.0;
    }
    if rest.contains('t') {
        beats *= 2.0 / 3.0;
    }
    beats
}

/// A length in quarter notes as a written value, if one says it exactly.
fn written_length(quarters: f64) -> Option<String> {
    for d in [1u32, 2, 4, 8, 16, 32] {
        for (suffix, factor) in [("", 1.0), (".", 1.5), ("..", 1.75), ("t", 2.0 / 3.0)] {
            if ((4.0 / f64::from(d)) * factor - quarters).abs() < 0.01 {
                return Some(format!("{d}{suffix}"));
            }
        }
    }
    None
}

/// Spaces of a melody lasting `quarters` together, the longest first.
fn waits(mut quarters: f64) -> Vec<String> {
    let mut spaces = Vec::new();
    while quarters > 0.01 {
        // A melody's note has one dot at most.
        if let Some(value) = written_length(quarters).filter(|value| !value.ends_with("..")) {
            spaces.push(format!("s{value}"));
            break;
        }
        let Some(value) = [1u32, 2, 4, 8, 16, 32]
            .into_iter()
            .find(|value| 4.0 / f64::from(*value) <= quarters + 0.01)
        else {
            break;
        };
        spaces.push(format!("s{value}"));
        quarters -= 4.0 / f64::from(value);
    }
    spaces
}

#[allow(clippy::too_many_arguments)]
fn text(
    bars: &[Bar],
    at_zero: &[&Notation],
    elements: &mut BTreeMap<usize, Vec<(i64, Mark)>>,
    marks: &BTreeMap<usize, Vec<(i64, String)>>,
    before: &BTreeMap<usize, Vec<String>>,
    lyrics: &[Sung],
    tempos: &[(i64, String, bool)],
    keys: &[(i64, String)],
    melodies: &Melodies,
) -> String {
    let field = |name: &str| {
        at_zero
            .iter()
            .find(|n| n.name == names::META && n.values.first().is_some_and(|f| f == name))
            .and_then(|n| n.values.get(1))
            .cloned()
    };
    let mut out = String::new();
    let title = field("title").unwrap_or_else(|| "Chart".into());
    // `Title - Artist` is the line the parser reads an artist from; the
    // `\title` below it keeps the title exactly (a title that scans as
    // chords, or holds parentheses).
    match field("artist") {
        Some(artist) => {
            let _ = writeln!(out, "{title} - {artist}");
        }
        None => {
            let _ = writeln!(out, "{}", if reads_as_a_title(&title) { &title } else { "Chart" });
        }
    }
    if let Some(transcriber) = field("transcriber") {
        let _ = writeln!(out, "Transcribed By {transcriber}");
    }
    let mut head = Vec::new();
    let opening_key = keys.iter().find(|(at, _)| *at == 0);
    if let Some((_, key)) = opening_key {
        head.push(header_key(key));
    }
    if let Some(tempo) = at_zero.iter().find(|n| n.name == names::TEMPO).and_then(|n| n.values.first()) {
        head.push(format!("{tempo}bpm"));
    }
    // A pickup says its own meter, and the song's is the one it leads into.
    let first_meter = bars.iter().find(|bar| !bar.pickup).map_or((4, 4), |b| b.meter);
    head.push(format!("{}/{}", first_meter.0, first_meter.1));
    let settings = || {
        at_zero.iter().filter(|n| n.name == names::SETTING).filter_map(|n| {
            if let [name, value] = n.values.as_slice() {
                Some((name.as_str(), value))
            } else {
                None
            }
        })
    };
    head.extend(settings().filter(|(name, _)| *name == "clef").map(|(_, clef)| clef.clone()));
    let _ = writeln!(out, "{}", head.join(" "));
    let _ = writeln!(out, "\\title \"{title}\"");
    if let Some(subtitle) = field("subtitle") {
        let _ = writeln!(out, "\\subtitle \"{subtitle}\"");
    }
    if let Some(part) = field("part") {
        let _ = writeln!(out, "\\part \"{part}\"");
    }
    for (name, value) in settings() {
        match name {
            "clef" => {}
            "downbeat" | "swing" | "media" | "push" => {
                let _ = writeln!(out, "\\{name} {value}");
            }
            "footer" | "frets" => {
                let _ = writeln!(out, "\\{name} = \"{value}\"");
            }
            _ => {
                let _ = writeln!(out, "\\{name} = {value}");
            }
        }
    }
    // Each bar as written: the lines before it (dynamics, cues) and its own.
    let mut meter = first_meter;
    let mut rendered: Vec<Option<(Vec<String>, String)>> = Vec::new();
    let mut counting = false;
    // The bars left of a long rest its first bar wrote.
    let mut resting = 0;
    for (n, bar) in bars.iter().enumerate() {
        if let Some(header) = &bar.section {
            counting = header.first().is_some_and(|w| w == "Count");
        }
        if counting {
            rendered.push(None);
            continue;
        }
        if resting > 0 {
            resting -= 1;
            rendered.push(None);
            continue;
        }
        let before_lines: Vec<String> = before.get(&n).cloned().unwrap_or_default();
        let length_ticks = ticks(quarters(bar.meter));
        let mut line = if bar.opens { "|: ".to_owned() } else { String::new() };
        if let Some(starts) = bar.starts {
            let _ = write!(line, "{} ", breaks::written(starts));
        }
        // The line it's closed with; a long rest's, after the last of its bars.
        if let Some(closing) = bars.get(n + bar.rests.map_or(0, |rests| rests - 1)).and_then(|last| last.line) {
            let _ = write!(line, "{closing} ");
        }
        if let Some(ending) = &bar.ending {
            let _ = write!(line, "{ending} ");
        }
        // Beside a melody these are inside its `<< … >>`, which is all of its bar.
        let mut opening = String::new();
        if bar.section.is_none()
            && let Some((_, k)) = keys.iter().find(|(at, _)| *at == bar.at && bar.at != 0)
        {
            let _ = write!(opening, "{} ", header_key(k));
        }
        if bar.meter != meter || bar.pickup {
            if !bar.pickup && bars.get(n + 1).map(|b| b.meter) == Some(bar.meter) {
                let _ = write!(opening, "T{}/{} ", bar.meter.0, bar.meter.1);
                meter = bar.meter;
            } else {
                let _ = write!(opening, "!T{}/{} ", bar.meter.0, bar.meter.1);
                if bar.pickup {
                    opening.push_str("pickup ");
                }
            }
        }
        let mut here: Vec<(i64, String)> = Vec::new();
        for (at, tempo, _) in tempos.iter().filter(|(at, _, end)| !end && bar_index(bars, *at) == n) {
            here.push((*at, format!("->{tempo}")));
        }
        for (at, text) in marks.get(&n).into_iter().flatten() {
            here.push((*at, text.clone()));
        }
        for (at, k) in keys.iter().filter(|(at, _)| *at > bar.at && bar_index(bars, *at) == n) {
            here.push((*at, header_key(k)));
        }
        let mut items = elements.remove(&n).unwrap_or_default();
        items.sort_by_key(|(at, _)| *at);
        let mut tokens: Vec<(i64, String)> = items
            .iter()
            .map(|(at, mark)| {
                let token = match mark {
                    Mark::Rest(len) => format!("r{len}"),
                    Mark::Space(len) => format!("s{len}"),
                    Mark::Chord { symbol, notation, lengths } => chord_token(symbol, notation, *lengths),
                };
                (*at, token)
            })
            .collect();
        if bar.simile && !tokens.is_empty() {
            tokens = vec![(bar.at, "%".into())];
        }
        if let Some(bars) = bar.similes {
            tokens = vec![(bar.at, "%".repeat(bars))];
            resting = bars - 1;
        }
        if let Some(rests) = bar.rests {
            tokens = vec![(bar.at, format!("R1*{rests}"))];
            resting = rests - 1;
        }
        if tokens.is_empty() {
            tokens.push((
                bar.at,
                format!("s{}", written_length(quarters(bar.meter)).unwrap_or_else(|| "1".into())),
            ));
        }
        // Cues and tempo marks go before the token at or after their place.
        here.sort_by_key(|(at, _)| *at);
        let mut words: Vec<String> = Vec::new();
        let mut pending = here.into_iter().peekable();
        for (at, token) in &tokens {
            while let Some((mark_at, mark)) = pending.peek() {
                if *mark_at <= *at || *mark_at >= bar.at + length_ticks {
                    words.push(mark.clone());
                    pending.next();
                } else {
                    break;
                }
            }
            words.push(token.clone());
        }
        words.extend(pending.map(|(_, mark)| mark));
        if let Some(voices) = melodies.get(&n) {
            let lanes: Vec<String> = voices
                .iter()
                .map(|((_, cue), notes)| {
                    let mut notes = notes.clone();
                    notes.sort_by_key(|(at, _)| *at);
                    let cue = if *cue { "cue " } else { "" };
                    // A lane that comes in later, or back after a gap, waits for it.
                    let mut said: Vec<String> = Vec::new();
                    let mut reached = Some(0.0);
                    let mut length = 0.0;
                    let mut plain: Vec<String> = Vec::new();
                    for (at, token) in notes {
                        let from = (at - bar.at) as f64 / TICKS_PER_QUARTER as f64;
                        let gap = reached.map_or(0.0, |reached: f64| (from - reached).max(0.0));
                        said.extend(waits(gap));
                        if plain.is_empty() {
                            plain.extend(waits(gap));
                        }
                        let read = chord_chart::chart::melody::Melody::parse(&token).ok();
                        let own = read.and_then(|melody| Some(note_length(melody.notes.first()?)));
                        reached = own.map(|own| from + own);
                        length += gap + own.unwrap_or(0.0);
                        plain.push(token.clone());
                        said.push(token);
                    }
                    // Notes dragged over each other: the waits would push the last out of the bar.
                    if length > quarters(bar.meter) + 0.01 {
                        said = plain;
                    }
                    format!("m{{ {cue}{} }}", said.join(" "))
                })
                .collect();
            line.push_str(&format!("<< {opening}{} ; {} >>", words.join(" "), lanes.join(" ; ")));
        } else {
            line.push_str(&opening);
            line.push_str(&words.join(" "));
        }
        // A long rest's repeat ends after the last of its bars.
        match bars.get(n + bar.rests.map_or(0, |rests| rests - 1)).and_then(|last| last.closes) {
            Some(2) => line.push_str(" :|"),
            Some(passes) => {
                let _ = write!(line, " :|x{passes}");
            }
            None => {}
        }
        rendered.push(Some((before_lines, line)));
    }
    // Then the sections, a line of bars played `xN` written once.
    let mut section_start = 0;
    // Where each bar's lines begin in `out`.
    let mut began: BTreeMap<usize, usize> = BTreeMap::new();
    let mut n = 0;
    while n < bars.len() {
        let bar = &bars[n];
        if let Some(header) = &bar.section {
            if n > 0 {
                write_section_end(&mut out, bars, section_start, n, lyrics, tempos);
            }
            section_start = n;
            // At the start, the header's key and then the section's own.
            let key = keys
                .iter()
                .skip(1)
                .rfind(|(at, _)| *at == bar.at)
                .or_else(|| keys.first().filter(|(at, _)| *at == bar.at && bar.at != 0))
                .map(|(_, k)| format!(" {}", header_key(k)))
                .unwrap_or_default();
            let note = header.get(2).map(|c| format!(" ({c})")).unwrap_or_default();
            let _ = writeln!(
                out,
                "\n{} {}{note}{key}",
                header.first().map_or("[Section]", String::as_str),
                header.get(1).map_or("1", String::as_str)
            );
        }
        let Some((before_lines, line)) = &rendered[n] else {
            n += 1;
            continue;
        };
        began.insert(n, out.len());
        for line in before_lines {
            let _ = writeln!(out, "{line}");
        }
        // A bar played `xN`: the line it ends is the bars before it that the
        // next (N−1) lines copy, shortest first.
        if bar.repeat > 1 {
            let times = bar.repeat as usize;
            let line_of = |length: usize| -> Option<Vec<usize>> {
                let first = (n + 1).checked_sub(length)?;
                let passes: Vec<&Option<(Vec<String>, String)>> = (first..=n).map(|k| &rendered[k]).collect();
                let copies_match = (1..times).all(|pass| {
                    (0..length).all(|k| {
                        rendered.get(first + pass * length + k).map(|r| r.as_ref().map(|r| &r.1)) == Some(passes[k].as_ref().map(|r| &r.1))
                    })
                });
                (copies_match && passes.iter().all(|p| p.is_some())).then(|| (first..=n).collect())
            };
            if let Some(group) = (1..=n + 1 - section_start).find_map(line_of) {
                // The bars before this one in its line were written already: take them back.
                out.truncate(began.get(&group[0]).copied().unwrap_or(out.len()));
                let mut words: Vec<&str> = Vec::new();
                // A block is a bar of its own only between barlines.
                let blocks = group
                    .iter()
                    .filter_map(|k| rendered[*k].as_ref())
                    .any(|(_, line)| line.contains("<<"));
                for (nth, (before, line)) in group.iter().filter_map(|k| rendered[*k].as_ref()).enumerate() {
                    if nth > 0 && blocks {
                        words.push("|");
                    }
                    if nth == 0 {
                        for line in before {
                            let _ = writeln!(out, "{line}");
                        }
                    } else {
                        // A later bar's marks go in the line, before it.
                        words.extend(before.iter().map(String::as_str));
                    }
                    words.push(line);
                }
                let _ = writeln!(out, "{} x{times}", words.join(" "));
                n = group[0] + group.len() * times;
                continue;
            }
        }
        let _ = writeln!(out, "{line}");
        n += 1;
    }
    write_section_end(&mut out, bars, section_start, bars.len(), lyrics, tempos);
    out
}

/// What closes a section: a tempo mark after its last bar, its lyric lanes.
fn write_section_end(out: &mut String, bars: &[Bar], from: usize, to: usize, lyrics: &[Sung], tempos: &[(i64, String, bool)]) {
    let end = bars.get(to).map_or(i64::MAX, |b| b.at);
    let last = to.checked_sub(1).and_then(|k| bars.get(k)).map_or(0, |b| b.at);
    for (_, tempo, _) in tempos.iter().filter(|(at, _, after)| *after && *at > last && *at <= end) {
        let _ = writeln!(out, "->{tempo}");
    }
    write_lyrics(out, bars, from, to, lyrics);
}

fn bar_index(bars: &[Bar], at: i64) -> usize {
    bars.iter().rposition(|b| b.at <= at).unwrap_or(0)
}

/// A key name (`Eb`, `C#m`) as a header writes it.
fn header_key(name: &str) -> String {
    let prefix = if name.trim_end_matches('m').contains('b') { 'b' } else { '#' };
    format!("{prefix}{name}")
}

/// A chord as written: marks before, push, symbol, rhythm, pull, commands after.
fn chord_token(symbol: &str, notation: &[Notation], lengths: [i64; 2]) -> String {
    let has = |name: &str| notation.iter().any(|n| n.kind == NotationKind::Articulation && n.name == name);
    let command = |name: &str| {
        notation
            .iter()
            .any(|n| n.name == names::COMMAND && n.values.first().is_some_and(|v| v == name))
    };
    let value = |name: &str| notation.iter().find(|n| n.name == name).and_then(|n| n.values.first()).cloned();
    let push = value(names::PUSH);
    let pull = value(names::PULL).unwrap_or_default();
    let mut rhythm = value(names::RHYTHM).unwrap_or_default();
    // The notes are the truth: a written length they no longer last is
    // written as the length they have.
    if let Some(len) = rhythm.strip_prefix('_') {
        let written = value_beats(len.trim_end_matches(" ~"));
        let [now, _] = lengths.map(|length| length as f64 / TICKS_PER_QUARTER as f64);
        let lasts = lengths
            .iter()
            .any(|length| (written - *length as f64 / TICKS_PER_QUARTER as f64).abs() <= 0.02);
        if !lasts && let Some(now) = written_length(now) {
            rhythm = format!("_{now}{}", if len.ends_with(" ~") { " ~" } else { "" });
        }
    }
    let mut token = String::new();
    if command("Stop") {
        token.push_str("!STOP ");
    }
    if command("StopGroove") {
        token.push_str("!STOPGROOVE ");
    }
    if command("AccentOnPush") {
        token.push('>');
    }
    if has("accent") && push.is_none() {
        token.push('>');
    }
    if has("staccato") {
        token.push('.');
    }
    if let Some(push) = &push {
        token.push_str(push);
        if has("accent") {
            token.push('>');
        }
    }
    token.push_str(symbol);
    // A pull goes after a note value: `D'_2` is pulled by a half.
    let (value, tie) = if rhythm.starts_with('_') {
        rhythm.split_at(rhythm.find(" ~").unwrap_or(rhythm.len()))
    } else {
        ("", rhythm.as_str())
    };
    token.push_str(value);
    token.push_str(&pull);
    token.push_str(tie);
    if has("marcato") {
        token.push_str(" \\marcato");
    }
    if has("fermata") {
        token.push_str(" \\fermata");
    }
    if command("StopAfter") {
        token.push_str(" !STOP");
    }
    if command("StopGrooveAfter") {
        token.push_str(" !STOPGROOVE");
    }
    token
}

/// A section's lyric lanes, a verse each: `[lyrics <name>]`, then a line
/// per sung line, each word after `@bar:beat` where its place changes.
fn write_lyrics(out: &mut String, bars: &[Bar], from: usize, to: usize, lyrics: &[Sung]) {
    let Some(first) = bars.get(from) else { return };
    let end = bars.get(to).map_or(i64::MAX, |b| b.at);
    for (verse, (name, unplaced)) in (1..).zip(&first.lanes) {
        if let Some(words) = unplaced {
            let _ = writeln!(out, "[lyrics {name}]\n{words}");
            continue;
        }
        let sung: Vec<&Sung> = lyrics
            .iter()
            .filter(|word| word.verse == verse && word.at >= first.at && word.at < end)
            .collect();
        // A chart kept before verses were told apart names a second lane
        // and has every word in the first.
        if verse == 1 || !sung.is_empty() {
            let _ = writeln!(out, "[lyrics {name}]");
            write_lane(out, bars, from, &sung);
        }
    }
}

/// One lane's sung lines, its bars counted from `from`.
fn write_lane(out: &mut String, bars: &[Bar], from: usize, sung: &[&Sung]) {
    let mut line: Vec<String> = Vec::new();
    let mut last: Option<i64> = None;
    for Sung { at, text, .. } in sung {
        if last != Some(*at) {
            let n = bar_index(bars, *at);
            let bar = &bars[n];
            let per_beat = 4.0 / f64::from(if bar.meter.1 == 0 { 4 } else { bar.meter.1 });
            let beat = (*at - bar.at) as f64 / TICKS_PER_QUARTER as f64 / per_beat;
            let place = if beat.abs() < 1e-6 {
                format!("@{}", n - from + 1)
            } else {
                format!("@{}:{}", n - from + 1, trim(beat + 1.0))
            };
            line.push(place);
            last = Some(*at);
        }
        let ends = text.ends_with('\r');
        line.push(text.trim_end_matches('\r').to_string());
        if ends {
            let _ = writeln!(out, "{}", line.join(" "));
            line.clear();
            last = None;
        }
    }
    if !line.is_empty() {
        let _ = writeln!(out, "{}", line.join(" "));
    }
}

/// How many of a chart MIDI's notes aren't spelt as their chord says: a
/// root not as its symbol writes it, a tone not as the root and quality
/// spell it (rule 2 of the `spelling` crate). 0 for a chart written here.
pub fn misspelt_notes(item: &MidiItem) -> usize {
    let mut starts: BTreeMap<i64, Vec<&Note>> = BTreeMap::new();
    for note in item.notes.values() {
        starts.entry(note.start).or_default().push(note);
    }
    let mut wrong = 0;
    for (start, notes) in starts {
        let symbol = item.events.values().find_map(|e| match &e.body {
            Body::Text {
                kind: TextKind::Text,
                text,
            } if e.at == start && !text.starts_with(convention::KEY_PREFIX) => Some(text.as_str()),
            _ => None,
        });
        let Some((root, _)) = symbol.and_then(split_root) else { continue };
        let Some(lowest) = notes.iter().map(|n| n.pitch).min() else {
            continue;
        };
        let intervals: Vec<u8> = notes.iter().map(|n| n.pitch - lowest).filter(|s| *s != 0).collect();
        let tones = spelling::chord_tones(&intervals);
        let chord = spelling::Chord { root, tones: &tones };
        wrong += notes.iter().filter(|n| n.spelling != chord.spell(n.pitch).or(n.spelling)).count();
    }
    wrong
}

fn trim(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests;
