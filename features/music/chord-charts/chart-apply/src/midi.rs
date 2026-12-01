//! The chart reflected as MIDI (the owner's: "I want the chart to be
//! reflected as MIDI, so we can write an orchestra and automatically have
//! the chart"): one MIDI item of the chart's role (`midi_conventions::
//! Role::Chart`) on the Keyflow folder's CHORD track, as old Studio wrote
//! its chords there (`engine-domain/src/keyflow/from_chart.rs:326`
//! `stamp_keyflow_tracks`, `keyflow/generate.rs:105` `voicings`, at
//! `6985ad98f`): one note per chord tone in octave 4 at velocity 85, the
//! chord's symbol as a text event where it starts, each section's name as a
//! marker, the key as a key signature and a `KEY:` text, and the chart's
//! text itself in the item's data (`midi_conventions::chart::SOURCE`).
//!
//! **Where each chord goes**: on every pass of its bar as played. Old
//! Studio indexed its chords by written bar into the list of played bars
//! (count-in bars included), so after a repeat or a count-in its chords
//! sat on the wrong bars: a fault, not copied. Within a bar, as old
//! Studio did: by the chords' written durations, evenly when they say
//! nothing, the last held to the barline; a push sounding early (the
//! chord before giving it the time), a rest or spacer sounding nothing.
//!
//! Old Studio wrote one item per chord, named by its symbol; one item per
//! chart is what `midi_conventions` defines (the symbols are its text
//! events).

use chord_chart::Chart;
use chord_chart::chart::types::ChordInstance;
use item::KindValue;
use keyflow_lang::text::bar_times::BarTime;
use midi_conventions::{Role, chart};
use midi_item::{EventId, MidiItem, NoteId, TICKS_PER_QUARTER};
use song_key::Key;
use tempo_map::TempoMap;
use time::Seconds;

use crate::Section;

/// The Keyflow folder (old `scaffold.rs:83`), first after the Guide.
pub const FOLDER: &str = "Keyflow";
/// The track the chart's item is on, in the Keyflow folder.
pub const CHORD_TRACK: &str = "CHORD";

/// One chord as the item sounds it, in quarter notes from 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Voiced {
    pub at: f64,
    pub beats: f64,
    pub root: u8,
    /// Its tones above the root, in semitones.
    pub intervals: Vec<u8>,
    pub symbol: String,
}

/// A bar's length in quarter notes.
fn quarters(meter: (u8, u8)) -> f64 {
    let (n, d) = if meter.0 == 0 || meter.1 == 0 { (4, 4) } else { meter };
    f64::from(n) * 4.0 / f64::from(d)
}

/// How long `chord` is written, in quarter notes (old `beats_of`): its
/// measures at the chart's meter, its beats, its subdivisions thousandths.
fn written_beats(chord: &ChordInstance, chart: &Chart) -> f64 {
    let per_bar = chart.time_signature.map_or(4, |ts| ts.numerator.max(1));
    let d = &chord.duration;
    f64::from(d.measure) * f64::from(per_bar) + f64::from(d.beat) + f64::from(d.subdivision) / 1000.0
}

/// The chart's key at played bar `k`: the opening one, then each change
/// from the bar it's written on.
fn key_at<'c>(chart: &'c Chart, played: &[BarTime], k: usize) -> Option<&'c chord_chart::Key> {
    let bar = played.get(k).map_or(usize::MAX, |b| b.bar);
    chart
        .key_changes
        .iter()
        .rev()
        .find(|change| usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0) <= bar)
        .map(|change| &change.to_key)
        .or(chart.initial_key.as_ref())
}

/// Every chord of `chart` on its bars as played, in quarter notes on
/// `tempo` (the chart's own map, so a bar's beats are its quarters).
pub fn voiced(chart: &Chart, played: &[BarTime], tempo: &TempoMap) -> Vec<Voiced> {
    let mut out: Vec<Voiced> = Vec::new();
    for (k, bar) in played.iter().enumerate() {
        let Some(measure) = chart.sections.get(bar.section).and_then(|s| s.measures().get(bar.index)) else {
            continue;
        };
        let Some(last) = measure.chords.last() else { continue };
        let start = tempo.beats_at(Seconds(bar.start)).0;
        let length = quarters(measure.time_signature);
        let written: f64 = measure.chords.iter().map(|c| written_beats(c, chart)).sum();
        let even = length / measure.chords.len() as f64;
        let key = key_at(chart, played, k);
        let mut beat = 0.0;
        for chord in &measure.chords {
            let beats = if written > 0.0 { written_beats(chord, chart).max(0.0) } else { even };
            let beats = if beats > 0.0 { beats } else { even };
            let room = length - beat;
            let beats = if std::ptr::eq(chord, last) && room > 0.0 { room } else { beats };
            let silent = matches!(chord.full_symbol.as_str(), "r" | "s");
            let shift = chord.push_pull.as_ref().map_or(0.0, |(push, amount)| if *push { -amount.to_beats() } else { amount.to_beats() });
            if !silent && let Some(root) = chord.root.resolve(key) {
                if shift != 0.0
                    && let Some(before) = out.last_mut()
                {
                    before.beats = (before.beats + shift).max(0.0);
                }
                out.push(Voiced {
                    at: start + beat + shift,
                    beats: beats - shift,
                    root: root.semitone % 12,
                    intervals: chord.parsed.semitone_sequence().into_iter().filter(|s| *s != 0).collect(),
                    symbol: chord.full_symbol.clone(),
                });
            }
            beat += beats;
        }
    }
    out
}

/// Sharps (positive) or flats in `key`'s signature.
pub fn signature(key: Key) -> i8 {
    // The major key a signature names: a minor one's relative major.
    let major = if key.minor { (key.root + 3) % 12 } else { key.root % 12 };
    // Fifths from C, flats for F Bb Eb Ab Db, Gb as six flats unless
    // spelled with sharps (F#).
    let fifths = [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5][usize::from(major)];
    if fifths == 6 && !key.sharps { -6 } else { fifths }
}

/// A key's name as a `KEY:` text says it: `Em`, `Bb`.
pub fn key_name(key: Key) -> String {
    format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })
}

fn ticks(beats: f64) -> i64 {
    (beats * TICKS_PER_QUARTER as f64).round() as i64
}

/// The chart's item content, from 0 in the project's beats: `chords`,
/// `sections`' names as markers, `keys` (`(beats, key)`) as signatures,
/// and the chart's `text`.
pub fn content(chords: &[Voiced], sections: &[Section], keys: &[(f64, Key)], tempo: &TempoMap) -> MidiItem {
    let mut item = MidiItem::new();
    for chord in chords {
        let (start, length) = (ticks(chord.at.max(0.0)), ticks(chord.beats).max(1));
        for note in chart::chord(chord.root, &chord.intervals, start, length).into_iter().flatten() {
            item.notes.insert(NoteId(item.notes.len() as u64), note);
        }
        item.events.insert(EventId(item.events.len() as u64), chart::symbol(start, &chord.symbol));
    }
    for section in sections {
        let at = ticks(tempo.beats_at(Seconds(section.start)).0);
        item.events.insert(EventId(item.events.len() as u64), chart::section(at, &section.name));
    }
    for (at, key) in keys {
        for event in chart::key(ticks(*at), signature(*key), key.minor, &key_name(*key)) {
            item.events.insert(EventId(item.events.len() as u64), event);
        }
    }
    item
}

/// The chart's item on `track`: `content` from 0 for `length` seconds, its
/// role the chart's, its source `text`.
pub fn item(content: &MidiItem, text: &str, id: item::ItemId, track: track::TrackId, length: f64) -> item::Item {
    let mut item = content.item(id, track, 0.0, length);
    Role::Chart.write_into(&mut item.data);
    item.data.insert(chart::SOURCE.into(), KindValue::Text(text.to_string()));
    item
}
