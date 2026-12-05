//! **Where a song's drums hit**, from the markers its session already holds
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
pub const DRUMS: &[&str] = &["kick", "snare", "crash", "tom", "hat", "hihat", "hi-hat", "ride", "cymbal", "china", "splash", "clap", "rim", "hit", "stab", "accent"];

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

/// Where the drums hit in a session with `marks` and `tempo` (see the
/// module).
#[must_use]
pub fn hits(marks: &Marks, tempo: &TempoMap) -> Hits {
    let mut out = Hits {
        sections: marks.regions().iter().map(|r| Section { name: r.name.clone(), from: r.start, to: r.end, counts: BTreeMap::new(), onsets: Vec::new() }).collect(),
        ..Hits::default()
    };
    let mut markers: Vec<&marker::Marker> = marks.markers().iter().collect();
    markers.sort_by(|a, b| a.at.total_cmp(&b.at));
    for marker in markers {
        let (bar, beat) = place(tempo, marker.at);
        let Some((kind, strength)) = onset_of(&marker.name) else {
            out.notes.push(Note { name: marker.name.clone(), seconds: marker.at, bar, beat });
            continue;
        };
        *out.counts.entry(kind.clone()).or_default() += 1;
        let onset = Onset { kind, strength, seconds: marker.at, bar, beat, beats: tempo.beats_at(Seconds(marker.at)).0 };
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
            vec![Marker::new(MarkId(10), 0.0, "kick"), Marker::new(MarkId(11), 1.25, "snare 40%"), Marker::new(MarkId(12), 4.0, "crash"), Marker::new(MarkId(13), 4.0, "band in"), Marker::new(MarkId(14), 9.0, "kick")],
            vec![Region::new(MarkId(1), 0.0, 4.0, "Verse"), Region::new(MarkId(2), 4.0, 8.0, "Chorus")],
            [],
        );
        let hits = hits(&marks, &tempo);
        let verse = &hits.sections[0];
        assert_eq!(verse.onsets.iter().map(|o| (o.kind.as_str(), o.bar, o.beat)).collect::<Vec<_>>(), vec![("kick", 1, 1.0), ("snare", 1, 3.5)]);
        assert_eq!(verse.onsets[1].strength, 0.4);
        assert_eq!(hits.sections[1].onsets[0].beats, 8.0, "quarter notes from the start");
        assert_eq!(hits.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), vec!["band in"]);
        assert_eq!(hits.outside.len(), 1, "past the last section");
        assert_eq!(hits.counts.get("kick"), Some(&2));
    }
}
