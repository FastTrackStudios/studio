//! Session's bands as the shared timeline draws them (`timeline_lanes::bands`):
//! the project's regions, markers and tempo points, and Session's own key and
//! chord bands, each chip shown as typed while it's retyped.

use timeline_lanes::bands::{Chip, Chips, Marker, Region, Tempo};
use timeline_view_model::{MarkerRow, RegionRow, song_lanes};

/// What Session's bands show, as the shared bands take it.
pub(crate) struct SongBands {
    pub regions: Vec<Region>,
    pub markers: Vec<Marker>,
    pub tempo: Vec<Tempo>,
    pub more: Vec<Chips>,
}

impl SongBands {
    pub(crate) fn shown(&self) -> timeline_lanes::bands::Shown<'_> {
        timeline_lanes::bands::Shown { regions: &self.regions, markers: &self.markers, tempo: &self.tempo, more: &self.more }
    }
}

/// The bands of `regions`, `markers` and the song's tempo, key and chord
/// marks; the key and chord bands only with `key_and_chords`.
pub(crate) fn song_bands(
    regions: &[RegionRow],
    markers: &[MarkerRow],
    (tempo, keys, chords): (&[song_lanes::TempoMark], &[song_lanes::KeyMark], &[song_lanes::ChordMark]),
    retyping: Option<&song_lanes::Retyping>,
    key_and_chords: bool,
) -> SongBands {
    let regions = regions
        .iter()
        .map(|region| Region { name: region.name.clone(), start: region.time_range.start.seconds().unwrap_or(0.0), end: region.time_range.end.seconds().unwrap_or(0.0), colour: region.color })
        .collect();
    let markers = markers.iter().map(|marker| Marker { name: marker.name.clone(), at: marker.position.seconds().unwrap_or(0.0), colour: marker.color }).collect();
    let typed = |what: &song_lanes::Retype| retyping.filter(|r| &r.what == what).map(|r| Chip { text: r.typed.clone(), typing: true });
    let tempo = tempo
        .iter()
        .map(|mark| Tempo {
            at: mark.at,
            tempo: typed(&song_lanes::Retype::Tempo { index: mark.index }).unwrap_or_else(|| Chip::says(format!("{:.0}", mark.bpm))),
            meter: typed(&song_lanes::Retype::Signature { index: mark.index }).unwrap_or_else(|| Chip::says(format!("{}/{}", mark.signature.numerator, mark.signature.denominator))),
        })
        .collect();
    let mut more = Vec::new();
    if key_and_chords {
        let mut key = Chips { name: "Key", page: "band.key", chips: keys.iter().map(|mark| (mark.at, Chip::says(mark.name.clone()))).collect() };
        let mut chord = Chips { name: "Chords", page: "band.chord", chips: chords.iter().map(|mark| (mark.start, Chip::says(mark.name.clone()))).collect() };
        if let Some(retyping) = retyping {
            let typing = Chip { text: retyping.typed.clone(), typing: true };
            match &retyping.what {
                song_lanes::Retype::Key { at } => key.chips.push((*at, typing)),
                song_lanes::Retype::Chords => chord.chips.push((0.0, typing)),
                song_lanes::Retype::Chord { at, .. } => chord.chips.push((*at, typing)),
                song_lanes::Retype::Tempo { .. } | song_lanes::Retype::Signature { .. } => {}
            }
        }
        more = vec![key, chord];
    }
    SongBands { regions, markers, tempo, more }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timeline_view_model::{Seconds, TimeRange};

    #[test]
    fn the_key_and_chord_bands_are_sessions_and_a_retyped_chip_is_drawn_typed() {
        let regions = [RegionRow { id: marker::MarkId(1), time_range: TimeRange { start: Seconds(4.0), end: Seconds(12.0) }, name: "Verse 1".into(), color: None, selected: false }];
        let keys = [song_lanes::KeyMark { at: 0.0, name: "Eb".into() }];
        let retyping = song_lanes::Retyping { what: song_lanes::Retype::Key { at: 8.0 }, typed: "C".into(), song: song_lanes::SongHead::default() };
        let without = song_bands(&regions, &[], (&[], &keys, &[]), None, false);
        assert!(without.more.is_empty(), "no key or chords asked for");
        assert_eq!(without.regions, [Region { name: "Verse 1".into(), start: 4.0, end: 12.0, colour: None }]);
        let with = song_bands(&regions, &[], (&[], &keys, &[]), Some(&retyping), true);
        let key: Vec<(f64, &str, bool)> = with.more[0].chips.iter().map(|(at, chip)| (*at, chip.text.as_str(), chip.typing)).collect();
        assert_eq!(key, [(0.0, "Eb", false), (8.0, "C", true)]);
        assert_eq!((with.more[1].name, with.more[1].page), ("Chords", "band.chord"));
    }
}
