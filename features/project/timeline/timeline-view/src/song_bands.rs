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
    /// As the lanes draw it; `compact`: the regions and markers alone.
    pub(crate) fn shown(&self, compact: bool) -> timeline_lanes::bands::Shown<'_> {
        timeline_lanes::bands::Shown {
            regions: &self.regions,
            markers: &self.markers,
            tempo: &self.tempo,
            more: &self.more,
            compact,
        }
    }
}

/// The bands of `regions`, `markers` and the song's tempo, key and chord
/// marks; the key's band only with `with.0`, the chords' only with `with.1`
/// (the condensed ruler shows the key alone: the chart track shows the
/// chords). The key's names are faint, and each chord's name repeats faint
/// in each bar of `bars` (their starts, seconds) it carries on into (Logic's).
pub(crate) fn song_bands(
    regions: &[RegionRow],
    markers: &[MarkerRow],
    (tempo, keys, chords): (&[song_lanes::TempoMark], &[song_lanes::KeyMark], &[song_lanes::ChordMark]),
    retyping: Option<&song_lanes::Retyping>,
    (with_key, with_chords): (bool, bool),
    bars: &[f64],
) -> SongBands {
    let regions = regions
        .iter()
        .map(|region| Region {
            name: if region.selected {
                format!("✓ {}", region.name)
            } else {
                region.name.clone()
            },
            start: region.time_range.start.seconds().unwrap_or(0.0),
            end: region.time_range.end.seconds().unwrap_or(0.0),
            colour: region.color,
        })
        .collect();
    let markers = markers
        .iter()
        .map(|marker| Marker {
            name: if marker.selected {
                format!("✓ {}", marker.name)
            } else {
                marker.name.clone()
            },
            at: marker.position.seconds().unwrap_or(0.0),
            colour: marker.color,
        })
        .collect();
    let typed = |what: &song_lanes::Retype| {
        retyping.filter(|r| &r.what == what).map(|r| Chip {
            text: r.typed.clone(),
            typing: true,
            ..Chip::default()
        })
    };
    let tempo = tempo
        .iter()
        .map(|mark| Tempo {
            at: mark.at,
            tempo: typed(&song_lanes::Retype::Tempo { index: mark.index }).unwrap_or_else(|| Chip::says(value_drag::tempo_text(mark.bpm))),
            meter: typed(&song_lanes::Retype::Signature { index: mark.index })
                .unwrap_or_else(|| Chip::says(format!("{}/{}", mark.signature.numerator, mark.signature.denominator))),
        })
        .collect();
    let mut key = Chips {
        name: "Key",
        page: "band.key",
        chips: keys.iter().map(|mark| (mark.at, Chip::faint(mark.name.clone()))).collect(),
        condensed: true,
    };
    let mut chord = Chips {
        name: "Chords",
        page: "band.chord",
        chips: chord_chips(chords, bars),
        condensed: true,
    };
    if let Some(retyping) = retyping {
        let typing = Chip {
            text: retyping.typed.clone(),
            typing: true,
            ..Chip::default()
        };
        match &retyping.what {
            song_lanes::Retype::Key { at } => key.chips.push((*at, typing)),
            song_lanes::Retype::Chords => chord.chips.push((0.0, typing)),
            song_lanes::Retype::Chord { at, .. } => chord.chips.push((*at, typing)),
            song_lanes::Retype::Tempo { .. } | song_lanes::Retype::Signature { .. } => {}
        }
    }
    let more = [(with_key, key), (with_chords, chord)]
        .into_iter()
        .filter_map(|(shown, band)| shown.then_some(band))
        .collect();
    SongBands {
        regions,
        markers,
        tempo,
        more,
    }
}

/// What the bar ruler shows besides its ticks (Logic's): each meter change
/// of `tempo`; the transport's `loop_range` (lit while `looping`); the
/// project hatched past its `end` (none for an empty project); and a pin at
/// each of the `comments` on its mix.
pub(crate) fn ruler_marks(
    tempo: &[song_lanes::TempoMark],
    (loop_range, looping): (Option<(f64, f64)>, bool),
    end: f64,
    comments: &comment::Comments,
) -> arrangement_canvas::RulerMarks {
    arrangement_canvas::RulerMarks {
        signs: song_lanes::meter_changes(tempo)
            .into_iter()
            .map(|(at, meter)| arrangement_canvas::Sign {
                at,
                numerator: meter.numerator.to_string(),
                denominator: meter.denominator.to_string(),
            })
            .collect(),
        cycle: loop_range
            .filter(|(start, end)| end > start)
            .map(|(start, end)| arrangement_canvas::Cycle { start, end, on: looping }),
        end: (end > 0.0).then_some(end),
        pins: comments.threads().map(|thread| pin(thread.comment)).collect(),
    }
}

/// `comment`'s pin: whoever wrote it by their colour, faint once it's done.
fn pin(comment: &comment::Comment) -> arrangement_canvas::Pin {
    let by = ::theme::pages::paint_of(::theme::pages::writer_color(&comment.by.id, comment.by.agent));
    arrangement_canvas::Pin {
        at: comment.at.seconds,
        until: comment.until.map(|until| until.seconds),
        ink: if comment.done { by.multiply_alpha(0.4) } else { by },
    }
}

/// The chords' chips: each chord's name at its start, and again faint at
/// each bar start of `bars` it carries on into (until the next chord, or
/// its end for the last), drawn only where there's room.
pub(crate) fn chord_chips(chords: &[song_lanes::ChordMark], bars: &[f64]) -> Vec<(f64, Chip)> {
    const SAME: f64 = 1e-6;
    let mut out = Vec::new();
    for (n, chord) in chords.iter().enumerate() {
        out.push((chord.start, Chip::says(chord.name.clone())));
        let until = chords.get(n + 1).map_or(chord.end, |next| next.start);
        let first = bars.partition_point(|bar| *bar <= chord.start + SAME);
        for bar in bars[first..].iter().take_while(|bar| **bar < until - SAME) {
            out.push((*bar, Chip::repeat(chord.name.clone())));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use timeline_view_model::{Seconds, TimeRange};

    #[test]
    fn the_key_and_chord_bands_are_sessions_and_a_retyped_chip_is_drawn_typed() {
        let regions = [RegionRow {
            id: marker::MarkId(1),
            time_range: TimeRange {
                start: Seconds(4.0),
                end: Seconds(12.0),
            },
            name: "Verse 1".into(),
            color: None,
            selected: false,
        }];
        let keys = [song_lanes::KeyMark {
            at: 0.0,
            name: "Eb".into(),
        }];
        let retyping = song_lanes::Retyping {
            point_id: None,
            what: song_lanes::Retype::Key { at: 8.0 },
            typed: "C".into(),
            song: song_lanes::SongHead::default(),
        };
        let without = song_bands(&regions, &[], (&[], &keys, &[]), None, (false, false), &[]);
        assert!(without.more.is_empty(), "no key or chords asked for");
        assert_eq!(
            without.regions,
            [Region {
                name: "Verse 1".into(),
                start: 4.0,
                end: 12.0,
                colour: None
            }]
        );
        let with = song_bands(&regions, &[], (&[], &keys, &[]), Some(&retyping), (true, true), &[]);
        let key: Vec<(f64, &str, bool, bool)> = with.more[0]
            .chips
            .iter()
            .map(|(at, chip)| (*at, chip.text.as_str(), chip.typing, chip.faint))
            .collect();
        assert_eq!(
            key,
            [(0.0, "Eb", false, true), (8.0, "C", true, false)],
            "the key's names faint, the one typed not"
        );
        assert_eq!((with.more[1].name, with.more[1].page), ("Chords", "band.chord"));
        let condensed = song_bands(&regions, &[], (&[], &keys, &[]), None, (true, false), &[]);
        assert_eq!(
            condensed.more.iter().map(|band| band.name).collect::<Vec<_>>(),
            ["Key"],
            "condensed, the key alone: the chart track shows the chords"
        );
    }

    #[test]
    fn a_tempos_chip_says_the_decimals_it_has() {
        let mark = |at, bpm| song_lanes::TempoMark {
            at,
            bpm,
            signature: song_lanes::parse_signature("4/4").expect("a meter"),
            index: None,
        };
        let tempo = [mark(0.0, 120.0), mark(8.0, 127.5)];
        let shown = song_bands(&[], &[], (&tempo, &[], &[]), None, (false, false), &[]).tempo;
        assert_eq!(
            shown.iter().map(|mark| mark.tempo.text.as_str()).collect::<Vec<_>>(),
            ["120", "127.5"]
        );
    }

    #[test]
    fn the_ruler_shows_the_meter_changes_the_loop_range_and_the_projects_end() {
        let mark = |at, meter| song_lanes::TempoMark {
            at,
            bpm: 120.0,
            signature: song_lanes::parse_signature(meter).expect("a meter"),
            index: None,
        };
        let said = |seconds, done| {
            let by = comment::Writer::person(1, "Ada");
            let at = comment::Moment::at(seconds);
            let said = comment::Comment::new(by, seconds as u64, at, "a little louder");
            comment::Comment { done, ..said }
        };
        let comments = comment::Comments::from_parts([said(9.0, true), said(3.0, false).through(comment::Moment::at(5.0))]);
        let marks = ruler_marks(&[mark(0.0, "4/4"), mark(8.0, "12/8")], (Some((2.0, 6.0)), true), 30.0, &comments);
        assert_eq!(
            marks.signs,
            vec![arrangement_canvas::Sign {
                at: 8.0,
                numerator: "12".into(),
                denominator: "8".into()
            }]
        );
        assert_eq!(
            marks.cycle,
            Some(arrangement_canvas::Cycle {
                start: 2.0,
                end: 6.0,
                on: true
            })
        );
        assert_eq!(marks.end, Some(30.0));
        assert_eq!(
            marks.pins.iter().map(|pin| (pin.at, pin.until)).collect::<Vec<_>>(),
            [(3.0, Some(5.0)), (9.0, None)]
        );
        assert_eq!(marks.pins[1].ink, marks.pins[0].ink.multiply_alpha(0.4), "one that's done is faint");
        let nothing = comment::Comments::default();
        let none = ruler_marks(&[], (Some((6.0, 6.0)), false), 0.0, &nothing);
        assert_eq!((none.cycle, none.end), (None, None), "an empty range and an empty project");
        assert_eq!(
            ruler_marks(&[], (Some((1.0, 2.0)), false), 4.0, &nothing)
                .cycle
                .map(|cycle| cycle.on),
            Some(false),
            "a range not looped: grey"
        );
    }

    #[test]
    fn a_chord_repeats_faint_in_each_bar_it_carries_on_into() {
        let chord = |name: &str, start, end| song_lanes::ChordMark {
            name: name.into(),
            start,
            end,
            bar: 0,
            beat: 1,
        };
        // Bars every 2 s; Gdim from 0 held to 5 s, then C from 5 s to 7 s.
        let chips = chord_chips(&[chord("Gdim", 0.0, 2.0), chord("C", 5.0, 7.0)], &[0.0, 2.0, 4.0, 6.0, 8.0]);
        let shown: Vec<(f64, &str, bool)> = chips.iter().map(|(at, chip)| (*at, chip.text.as_str(), chip.yields)).collect();
        assert_eq!(
            shown,
            [
                (0.0, "Gdim", false),
                (2.0, "Gdim", true),
                (4.0, "Gdim", true),
                (5.0, "C", false),
                (6.0, "C", true)
            ],
            "carried on until the next chord; the last until its end"
        );
        assert!(chips.iter().filter(|(_, chip)| chip.yields).all(|(_, chip)| chip.faint));
    }
}
