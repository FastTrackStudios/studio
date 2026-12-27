//! **Where a song's drums hit**: from the session's hit items (a MIDI
//! item of the role `drum-hits` on a drum's track in the lighting folder,
//! a note a hit: its pitch the drum's, its velocity the hit's strength),
//! and from markers named for a drum, as an older import left them (the
//! session's open moves those to hit items: `show-import`'s
//! `drum_markers`). Earlier, from the markers its session already holds
//! (#1149: an agent places a light show's hits on them). No audio is read:
//! a marker is an onset when its name is a drum's (a kick, a snare…),
//! optionally with its strength after it as a percentage (`snare 53%`, as
//! Out of the Black's import writes them; full when none). Every other
//! marker is a note of the band's ("drums out", "stop").
//!
//! [`hits`]: per section (the session's regions, in order), each onset with
//! its time in seconds, its bar and beat in the bar (from 1) and its
//! quarter-note beat from the start; how many of each kind; the onsets
//! outside every section and the notes, apart.

use std::collections::BTreeMap;

use marker::Marks;
use serde::Serialize;
use tempo_map::TempoMap;
use time::Seconds;

/// The names a marker of a drum's onset starts with (lowercase, before a
/// space).
pub const DRUMS: &[&str] = &[
    "kick", "snare", "crash", "tom", "hat", "hihat", "hi-hat", "ride", "cymbal", "china", "splash", "clap", "rim", "hit", "stab", "accent",
];

/// The drums of a kit, each with the General MIDI note its hits are on a
/// hit item: of [`DRUMS`], those an instrument plays (not the band's
/// `hit`, `stab` and `accent`, which stay markers).
pub const KIT: &[(&str, u8)] = &[
    ("kick", 36),
    ("rim", 37),
    ("snare", 38),
    ("clap", 39),
    ("hat", 42),
    ("hihat", 42),
    ("hi-hat", 42),
    ("tom", 45),
    ("crash", 49),
    ("ride", 51),
    ("china", 52),
    ("splash", 55),
    ("cymbal", 57),
];

/// The note a drum's hits are on, when `kind` is a kit's drum.
#[must_use]
pub fn pitch_of(kind: &str) -> Option<u8> {
    KIT.iter().find(|(drum, _)| *drum == kind).map(|(_, pitch)| *pitch)
}

/// The drum a note is, by its pitch (the first of [`KIT`] on it: `hat`).
#[must_use]
pub fn drum_of(pitch: u8) -> Option<&'static str> {
    KIT.iter().find(|(_, p)| *p == pitch).map(|(drum, _)| *drum)
}

/// A hit's velocity from its strength (0 to 1): at least 1.
#[must_use]
pub fn velocity_of(strength: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::as_conversions,
        reason = "0 to 127"
    )]
    let velocity = (f64::from(strength.clamp(0.0, 1.0)) * 127.0).round() as u8;
    velocity.max(1)
}

/// The kit's hit a marker named `name` is, if it is one: its drum and
/// strength. The band's `hit`, `stab` and `accent` aren't.
#[must_use]
pub fn kit_hit(name: &str) -> Option<(String, f32)> {
    onset_of(name).filter(|(kind, _)| pitch_of(kind).is_some())
}

/// One onset.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Onset {
    pub kind: String,
    /// 0 to 1; 1 when the marker says none.
    pub strength: f32,
    pub seconds: f64,
    pub bar: i32,
    /// In the bar, from 1 (1.5 is the "and" of one).
    pub beat: f64,
    /// Quarter notes from the song's start (where a lighting item from 0 s
    /// places a clip).
    pub beats: f64,
}

/// A marker that isn't an onset: a note of the band's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub name: String,
    pub seconds: f64,
    pub bar: i32,
    pub beat: f64,
}

/// One section's onsets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Section {
    pub name: String,
    pub from: f64,
    pub to: f64,
    /// How many of each kind.
    pub counts: BTreeMap<String, usize>,
    pub onsets: Vec<Onset>,
}

/// Where the song's drums hit.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Hits {
    pub sections: Vec<Section>,
    /// Onsets in no section.
    pub outside: Vec<Onset>,
    pub notes: Vec<Note>,
    /// How many of each kind, the whole song.
    pub counts: BTreeMap<String, usize>,
}

/// The onset a marker named `name` is, if it's a drum's: its kind and
/// strength.
#[must_use]
pub fn onset_of(name: &str) -> Option<(String, f32)> {
    let lower = name.trim().to_lowercase();
    let mut words = lower.split_whitespace();
    let kind = words.next()?;
    if !DRUMS.contains(&kind) {
        return None;
    }
    let strength = match words.next() {
        None => 1.0,
        Some(word) => word.strip_suffix('%')?.parse::<f32>().ok()? / 100.0,
    };
    words.next().is_none().then(|| (kind.to_string(), strength.clamp(0.0, 1.0)))
}

/// Bar and beat in the bar (from 1) of `seconds`.
fn place(tempo: &TempoMap, seconds: f64) -> (i32, f64) {
    let at = tempo.bar_at(Seconds(seconds));
    (at.bar, f64::from(at.beat) + at.fraction)
}

/// Where the drums hit in a session with `marks`, `items` and `tempo`:
/// its hit items' notes (role `drum-hits`) and its markers named for a
/// drum, per section (see the module).
#[must_use]
pub fn hits_with<'a>(marks: &Marks, items: impl IntoIterator<Item = &'a item::Item>, tempo: &TempoMap) -> Hits {
    let mut found = hits(marks, tempo);
    for (seconds, kind, strength) in item_onsets(items, tempo) {
        let (bar, beat) = place(tempo, seconds);
        let onset = Onset {
            kind,
            strength,
            seconds,
            bar,
            beat,
            beats: tempo.beats_at(Seconds(seconds)).0,
        };
        *found.counts.entry(onset.kind.clone()).or_default() += 1;
        match found.sections.iter_mut().find(|s| s.from <= seconds && seconds < s.to) {
            Some(section) => {
                *section.counts.entry(onset.kind.clone()).or_default() += 1;
                section.onsets.push(onset);
            }
            None => found.outside.push(onset),
        }
    }
    for section in &mut found.sections {
        section.onsets.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    }
    found.outside.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    found
}

/// Every hit of `items`' hit items (role `drum-hits`): its time in
/// seconds, its drum (by its note's pitch), its strength (velocity / 127).
#[must_use]
pub fn item_onsets<'a>(items: impl IntoIterator<Item = &'a item::Item>, tempo: &TempoMap) -> Vec<(f64, String, f32)> {
    let mut out = Vec::new();
    for item in items
        .into_iter()
        .filter(|item| !item.muted && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::DrumHits))
    {
        let Some(content) = midi_item::MidiItem::of(item) else { continue };
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
        #[expect(clippy::cast_precision_loss, clippy::as_conversions, reason = "ticks in a song")]
        let beats = |ticks: i64| origin + ticks as f64 / midi_item::TICKS_PER_QUARTER as f64 / rate;
        for note in content.notes.values().filter(|note| !note.muted) {
            let Some(drum) = drum_of(note.pitch) else { continue };
            let seconds = tempo.seconds_at(time::Beats(beats(note.start))).0;
            if seconds < item.position - 1e-6 || seconds > item.position + item.length + 1e-6 {
                continue;
            }
            out.push((seconds, drum.to_string(), f32::from(note.velocity) / 127.0));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Where the drums hit in a session with `marks` and `tempo`, its markers
/// alone (see [`hits_with`] for its hit items too).
#[must_use]
pub fn hits(marks: &Marks, tempo: &TempoMap) -> Hits {
    let mut out = Hits {
        sections: marks
            .regions()
            .iter()
            .map(|r| Section {
                name: r.name.clone(),
                from: r.start,
                to: r.end,
                counts: BTreeMap::new(),
                onsets: Vec::new(),
            })
            .collect(),
        ..Hits::default()
    };
    let mut markers: Vec<&marker::Marker> = marks.markers().iter().collect();
    markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    for marker in markers {
        let (bar, beat) = place(tempo, marker.at);
        let Some((kind, strength)) = onset_of(&marker.name) else {
            out.notes.push(Note {
                name: marker.name.clone(),
                seconds: marker.at,
                bar,
                beat,
            });
            continue;
        };
        *out.counts.entry(kind.clone()).or_default() += 1;
        let onset = Onset {
            kind,
            strength,
            seconds: marker.at,
            bar,
            beat,
            beats: tempo.beats_at(Seconds(marker.at)).0,
        };
        match out.sections.iter_mut().find(|s| s.from <= marker.at && marker.at < s.to) {
            Some(section) => {
                *section.counts.entry(onset.kind.clone()).or_default() += 1;
                section.onsets.push(onset);
            }
            None => out.outside.push(onset),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use marker::{MarkId, Marker, Region};
    use tempo_map::TimeSignature;

    use super::*;

    #[test]
    fn a_drum_marker_reads_with_its_strength_and_a_note_does_not() {
        assert_eq!(onset_of("kick"), Some(("kick".into(), 1.0)));
        assert_eq!(onset_of("Snare 53%"), Some(("snare".into(), 0.53)));
        assert_eq!(onset_of("drums out"), None);
        assert_eq!(onset_of("kick drum"), None, "a note that starts with a drum's name");
    }

    /// 120 in 4/4: a bar is 2 s. Verse bars 1-2, Chorus bars 3-4.
    #[test]
    fn onsets_come_per_section_with_bar_and_beat() {
        let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
        let marks = Marks::from_parts(
            vec![
                Marker::new(MarkId(10), 0.0, "kick"),
                Marker::new(MarkId(11), 1.25, "snare 40%"),
                Marker::new(MarkId(12), 4.0, "crash"),
                Marker::new(MarkId(13), 4.0, "band in"),
                Marker::new(MarkId(14), 9.0, "kick"),
            ],
            vec![
                Region::new(MarkId(1), 0.0, 4.0, "Verse"),
                Region::new(MarkId(2), 4.0, 8.0, "Chorus"),
            ],
            [],
        );
        let hits = hits(&marks, &tempo);
        let verse = &hits.sections[0];
        assert_eq!(
            verse.onsets.iter().map(|o| (o.kind.as_str(), o.bar, o.beat)).collect::<Vec<_>>(),
            vec![("kick", 1, 1.0), ("snare", 1, 3.5)]
        );
        assert_eq!(verse.onsets[1].strength, 0.4);
        assert_eq!(hits.sections[1].onsets[0].beats, 8.0, "quarter notes from the start");
        assert_eq!(hits.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), vec!["band in"]);
        assert_eq!(hits.outside.len(), 1, "past the last section");
        assert_eq!(hits.counts.get("kick"), Some(&2));
    }

    /// A kit's drum is a hit item's; the band's `Hit`, `stab` and a note
    /// aren't (they stay markers).
    #[test]
    fn a_kits_drum_is_a_hit_and_the_bands_markers_are_not() {
        assert_eq!(kit_hit("snare 53%"), Some(("snare".into(), 0.53)));
        assert_eq!(kit_hit("Hit"), None);
        assert_eq!(kit_hit("stab"), None);
        assert_eq!(kit_hit("drums out"), None);
        assert_eq!(
            (pitch_of("kick"), pitch_of("snare"), drum_of(38)),
            (Some(36), Some(38), Some("snare"))
        );
        assert_eq!((velocity_of(0.53), velocity_of(1.0), velocity_of(0.0)), (67, 127, 1));
    }

    /// A hit item's notes read as onsets in their sections, with the
    /// markers' (120 in 4/4: a bar is 2 s).
    #[test]
    fn a_hit_items_notes_are_onsets_beside_the_markers() {
        let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
        let marks = Marks::from_parts(
            vec![Marker::new(MarkId(10), 1.0, "Hit")],
            vec![Region::new(MarkId(1), 0.0, 4.0, "Verse")],
            [],
        );
        let mut content = midi_item::MidiItem::new();
        content.notes.insert(
            midi_item::NoteId(1),
            midi_item::Note::new(midi_item::TICKS_PER_QUARTER, 240, 38, 67),
        );
        content.notes.insert(midi_item::NoteId(2), midi_item::Note::new(0, 240, 36, 127));
        let mut item = content.item(item::ItemId(1), track::TrackId(1), 0.0, 4.0);
        midi_conventions::Role::DrumHits.write_into(&mut item.data);
        let hits = hits_with(&marks, &[item], &tempo);
        let verse = &hits.sections[0];
        assert_eq!(
            verse.onsets.iter().map(|o| (o.kind.as_str(), o.seconds)).collect::<Vec<_>>(),
            vec![("kick", 0.0), ("snare", 0.5), ("hit", 1.0)]
        );
        assert!((verse.onsets[1].strength - 67.0 / 127.0).abs() < 1e-6);
        assert_eq!(hits.counts.get("snare"), Some(&1));
    }
}
