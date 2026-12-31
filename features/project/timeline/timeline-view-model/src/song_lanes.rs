//! The song's lanes under the ruler: the tempo (each change, its tempo and
//! meter), the key (each key change) and the chart (its sections and bars).
//! A double-click on the tempo lane adds a tempo point; a double-click on a
//! meter or a key starts typing a new one ("7/8", "F#m"), Enter sets it.

use project::{ProjectAction, ProjectState};
use song_key::{Key, KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TimeSignature};
use time::Seconds;

use crate::Edit;

pub mod kinds;
pub mod tempo_band;

/// One mark on the tempo lane: where, the tempo and the meter from there.
/// `index` is the point's in the map (none for the song's own start).
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMark {
    pub at: f64,
    pub bpm: f64,
    pub signature: TimeSignature,
    pub index: Option<usize>,
}

/// The tempo lane's marks: the song's start, then each point.
/// Where each bar starts, seconds, up to `until`: the tempo map's own bars,
/// each tempo and meter change taken (a 6/8 bar is three quarter notes
/// long, a meter change starts a bar), for the ruler's numbers and lines.
/// Where `seconds` is in bars on `tempo`, every tempo and meter change
/// taken: its bar (from 1), its beat in that bar's own meter (from 1, an
/// eighth in 6/8), and how far through that beat (0 to 1).
#[must_use]
pub fn bar_at(tempo: &tempo_map::TempoMap, seconds: f64) -> (i32, i32, f64) {
    let at = tempo.bar_at(Seconds(seconds.max(0.0)));
    (at.bar, at.beat, at.fraction)
}

/// Which part of a bar position a drag moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPart {
    Bar,
    Beat,
    /// Hundredths of a beat.
    Sub,
}

/// `seconds` moved `steps` of `part` on `tempo` (up: later), every meter
/// change taken: a bar keeps its beat (the last beat in a shorter bar), a
/// beat past its bar's last goes on into the next bar's first, a hundredth
/// past its beat into the next beat. Never before the start.
#[must_use]
pub fn shifted(tempo: &tempo_map::TempoMap, seconds: f64, part: BarPart, steps: i32) -> f64 {
    let (mut bar, mut beat, fraction) = bar_at(tempo, seconds);
    let beats_in = |bar: i32| {
        i32::try_from(
            tempo
                .signature_at(tempo.seconds_at_bar(tempo_map::BarPosition {
                    bar: bar.max(1),
                    beat: 1,
                    fraction: 0.0,
                }))
                .numerator,
        )
        .unwrap_or(4)
        .max(1)
    };
    let mut hundredths = (fraction * 100.0).round() as i32;
    match part {
        BarPart::Bar => {
            bar = (bar + steps).max(1);
            beat = beat.min(beats_in(bar));
        }
        BarPart::Beat | BarPart::Sub => {
            let mut left = steps;
            if part == BarPart::Sub {
                hundredths += steps;
                left = hundredths.div_euclid(100);
                hundredths = hundredths.rem_euclid(100);
            }
            for _ in 0..left.unsigned_abs() {
                if left > 0 {
                    beat += 1;
                    if beat > beats_in(bar) {
                        (bar, beat) = (bar + 1, 1);
                    }
                } else {
                    beat -= 1;
                    if beat < 1 {
                        if bar <= 1 {
                            (beat, hundredths) = (1, 0);
                            break;
                        }
                        bar -= 1;
                        beat = beats_in(bar);
                    }
                }
            }
        }
    }
    tempo
        .seconds_at_bar(tempo_map::BarPosition {
            bar,
            beat,
            fraction: f64::from(hundredths) / 100.0,
        })
        .0
        .max(0.0)
}

pub fn bar_starts(tempo: &tempo_map::TempoMap, until: f64) -> Vec<f64> {
    /// The most bars laid out: a long song at a fast tempo, many times over.
    const MOST: i32 = 20_000;
    let mut starts = Vec::new();
    for bar in 1..=MOST {
        let at = tempo
            .seconds_at_bar(tempo_map::BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        if at > until || starts.last().is_some_and(|last| at <= *last) {
            break;
        }
        starts.push(at);
    }
    starts
}

/// Each bar's beats, its meter's numerator (six in 6/8), for `starts` (its
/// bars, [`bar_starts`]): what the ruler notches each bar in.
pub fn bar_beats(tempo: &tempo_map::TempoMap, starts: &[f64]) -> Vec<u32> {
    starts.iter().map(|at| tempo.signature_at(Seconds(*at + 1e-9)).numerator).collect()
}
pub fn tempo_marks(project: &ProjectState) -> Vec<TempoMark> {
    let map = &project.tempo;
    let start = TempoMark {
        at: 0.0,
        bpm: map.bpm,
        signature: map.signature_at(Seconds(0.0)),
        index: None,
    };
    std::iter::once(start)
        .chain(map.points().iter().enumerate().map(|(index, point)| TempoMark {
            at: point.at,
            bpm: point.bpm,
            signature: map.signature_at(Seconds(point.at)),
            index: Some(index),
        }))
        .collect()
}

/// The meter changes the bar ruler shows (Logic's): each tempo mark whose
/// meter differs from the one before, where it is and its meter. The
/// song's own meter at its start isn't one.
pub fn meter_changes(marks: &[TempoMark]) -> Vec<(f64, TimeSignature)> {
    marks
        .windows(2)
        .filter(|pair| pair[1].signature != pair[0].signature)
        .map(|pair| (pair[1].at, pair[1].signature))
        .collect()
}

/// One mark on the key lane: where, and the key's name ("D", "F#m").
#[derive(Debug, Clone, PartialEq)]
pub struct KeyMark {
    pub at: f64,
    pub name: String,
}

/// The key lane's marks, in time order.
pub fn key_marks(project: &ProjectState) -> Vec<KeyMark> {
    project
        .key
        .changes()
        .iter()
        .map(|change| KeyMark {
            at: change.at,
            name: key_name(change.key),
        })
        .collect()
}

/// The song in `key` from `at` seconds on (the key in effect there
/// changed, or a new change made there).
#[must_use]
pub fn key_change(at: f64, key: Key) -> Edit {
    Edit::Project(ProjectAction::SongKey(SongKeyAction::SetKeyChange {
        change: KeyChange { at, key },
    }))
}

/// A key's name: its root, and "m" when minor.
pub fn key_name(key: Key) -> String {
    format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })
}

/// A key's name read back: "D", "Bb", "F#m". None when it isn't one.
pub fn parse_key(text: &str) -> Option<Key> {
    let text = text.trim();
    let (root, minor) = match text.strip_suffix('m') {
        Some(root) if !root.is_empty() => (root, true),
        _ => (text, false),
    };
    let (root, sharps) = Key::parse_root(root)?;
    Some(Key { root, minor, sharps })
}

/// A meter read back: "7/8". None when it isn't one.
pub fn parse_signature(text: &str) -> Option<TimeSignature> {
    let (numerator, denominator) = text.trim().split_once('/')?;
    let (numerator, denominator) = (numerator.trim().parse().ok()?, denominator.trim().parse().ok()?);
    (numerator > 0 && [1, 2, 4, 8, 16, 32].contains(&denominator)).then_some(TimeSignature { numerator, denominator })
}

/// A double-click on the tempo lane at `at` seconds: a tempo point there,
/// at the tempo already playing there (the change is then dragged or typed).
pub fn add_tempo_point(project: &ProjectState, at: f64) -> Edit {
    let bpm = project.tempo.tempo_at(Seconds(at.max(0.0)));
    Edit::Project(ProjectAction::Tempo(TempoAction::AddTempoPoint {
        point: TempoPoint::new(at.max(0.0), bpm),
    }))
}

/// `at` seconds moved to the nearest bar start, bars `bar_seconds` long
/// (where a tempo point or a key change lands). As it is when bars have no length.
pub fn on_bar(at: f64, bar_seconds: f64) -> f64 {
    if bar_seconds <= 0.0 {
        return at.max(0.0);
    }
    ((at / bar_seconds).round() * bar_seconds).max(0.0)
}

/// What's being typed in a song lane, and where it goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Retype {
    /// The tempo of tempo point `index` (none: the song's own), in BPM.
    Tempo { index: Option<usize> },
    /// The meter of tempo point `index` (none: the song's own).
    Signature { index: Option<usize> },
    /// The key from `at` seconds.
    Key { at: f64 },
    /// The song's first chart: its chords, a bar each from bar 1
    /// ("Eb Cm Ab Bb"), for a song with none.
    Chords,
    /// The chord on beat `beat` of bar `bar` of the song's chart (drawn
    /// from `at` seconds): the chart's own edit, as the chart view makes it.
    Chord { bar: u32, beat: u32, at: f64 },
}

/// Typing in a song lane: what, and what's typed so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Retyping {
    pub point_id: Option<tempo_map::TempoPointId>,
    pub what: Retype,
    pub typed: String,
    /// The song as it was when typing began: its tempo, meter and key (what
    /// a chord chart written from what's typed is in).
    pub song: SongHead,
}

/// What a chart's header says, taken from the song.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongHead {
    pub bpm: f64,
    pub meter: (u32, u32),
    pub key: Option<String>,
}

impl SongHead {
    pub fn of(project: &ProjectState) -> SongHead {
        let meter = project.tempo.signature_at(Seconds(0.0));
        SongHead {
            bpm: project.tempo.bpm,
            meter: (meter.numerator, meter.denominator),
            key: project.key.changes().first().map(|change| key_name(change.key)),
        }
    }
}

/// The chords typed (by spaces) as a chart in Keyflow's language: one bar
/// each from bar 1, in the song's tempo, meter and key. None for nothing typed.
pub fn chart_text(song: &SongHead, typed: &str) -> Option<String> {
    let chords: Vec<&str> = typed.split_whitespace().collect();
    if chords.is_empty() {
        return None;
    }
    let key = song.key.as_deref().map(|key| format!(" #{key}")).unwrap_or_default();
    Some(format!(
        "Song - Studio\n{:.0}bpm {}/{}{key}\n\nVS {}\n{}\n",
        song.bpm,
        song.meter.0,
        song.meter.1,
        chords.len(),
        chords.join(" | ")
    ))
}

/// Past every id the project has (a track, also one of a kept mix, an item,
/// a marker or region).
fn fresh_after(project: &ProjectState) -> u64 {
    let track = project.next_track().0 - 1;
    let items = project.items.all().iter().map(|item| item.id.0);
    let marks = project
        .marks
        .markers()
        .iter()
        .map(|mark| mark.id.0)
        .chain(project.marks.regions().iter().map(|region| region.id.0));
    items.chain(marks).fold(track, u64::max)
}

/// One chord the chord band draws: its symbol, when it sounds (seconds on
/// the song), and where it's written in the chart (bar and beat, from 1).
#[derive(Debug, Clone, PartialEq)]
pub struct ChordMark {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub bar: u32,
    pub beat: u32,
}

/// The song's chords as its chart plays them (what the chord band draws):
/// the chart's page, the one the chart view draws, each chord on its bar's
/// every pass. None when the song has no chart.
pub fn chord_marks(project: &ProjectState) -> Vec<ChordMark> {
    let page = chart_editing::page(project, chart_editing::UNTITLED);
    let mut marks: Vec<ChordMark> = Vec::new();
    for bar in page.bars() {
        let length = f64::from((bar.beat_ticks() * bar.beats()).max(1));
        for (from, to) in &bar.plays {
            let at = |ticks: u32| from + (to - from) * f64::from(ticks) / length;
            for slot in &bar.slots {
                if let chart::SlotKind::Chord { symbol, .. } = &slot.kind {
                    let beat = slot.at / bar.beat_ticks().max(1) + 1;
                    marks.push(ChordMark {
                        name: symbol.clone(),
                        start: at(slot.at),
                        end: at(slot.at + slot.length),
                        bar: bar.number,
                        beat,
                    });
                }
            }
        }
    }
    marks.sort_by(|a, b| a.start.total_cmp(&b.start));
    marks
}

/// The song's chords, and its markers and regions, for the MIDI editor's
/// bands over the roll.
#[must_use]
pub fn roll_bands(project: &ProjectState) -> midi_editor::Bands {
    use midi_editor::BandMark;
    let rgb = |colour: u32| [16, 8, 0].map(|by| (colour >> by) as u8);
    let chords = chord_marks(project).into_iter().map(|mark| BandMark {
        from: mark.start,
        to: Some(mark.end),
        tones: chart_reader::chord_pitches(&mark.name, None).map_or(0, |(_, tones)| tones),
        name: mark.name,
        colour: None,
    });
    let markers = project.marks.markers().iter().map(|marker| BandMark {
        from: marker.at,
        to: None,
        name: marker.name.clone(),
        colour: marker.color.map(rgb),
        tones: 0,
    });
    let regions = project.marks.regions().iter().map(|region| BandMark {
        from: region.start,
        to: Some(region.end),
        name: region.name.clone(),
        colour: region.color.map(rgb),
        tones: 0,
    });
    let mut named: Vec<BandMark> = markers.chain(regions).collect();
    named.sort_by(|a, b| a.from.total_cmp(&b.from));
    midi_editor::Bands {
        chords: chords.collect(),
        markers: named,
    }
}

/// Where in the song's chart `at` seconds is: the bar playing then and its
/// beat. None when the song has no chart or `at` is outside it.
pub fn chart_place(project: &ProjectState, at: f64) -> Option<(u32, u32)> {
    let page = chart_editing::page(project, chart_editing::UNTITLED);
    let bar = page.playing(at)?;
    let (from, to) = bar.plays.iter().copied().find(|(from, to)| *from <= at && at < *to)?;
    let beat = (((at - from) / (to - from).max(f64::EPSILON)) * f64::from(bar.beats())).floor() as u32 + 1;
    Some((bar.number, beat.clamp(1, bar.beats())))
}

/// What a double-click on the chord band at `at` seconds types: the chord
/// there (or a new one on that beat) in a song with a chart; a first chart
/// in a song with none.
pub fn retype_chords_at(project: &ProjectState, at: f64) -> Retype {
    match chart_place(project, at) {
        Some((bar, beat)) => {
            let drawn = chord_marks(project)
                .into_iter()
                .rev()
                .find(|mark| mark.bar == bar && mark.beat <= beat)
                .map_or(at, |mark| mark.start);
            Retype::Chord { bar, beat, at: drawn }
        }
        None => Retype::Chords,
    }
}

/// The tempo and the meter in effect somewhere, and the points they are of
/// (none: the song's own, from its start).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InEffect {
    pub bpm: f64,
    pub tempo_of: Option<usize>,
    pub point_id: Option<tempo_map::TempoPointId>,
    pub signature: TimeSignature,
    pub signature_of: Option<usize>,
}

/// How far before a point the playhead may be and be on it: it is an `f32`,
/// so half a millisecond off by the end of a long show.
const ON_A_POINT: f64 = 0.0005;

/// What is in effect at `at` seconds. On the way from one tempo to another
/// it is the one it left: a point's own, which is what setting it changes.
#[must_use]
pub fn in_effect(tempo: &TempoMap, at: f64) -> InEffect {
    let mut now = InEffect {
        bpm: tempo.bpm,
        tempo_of: None,
        point_id: None,
        signature: tempo.signature,
        signature_of: None,
    };
    let passed = tempo.points().iter().take_while(|point| point.at <= at + ON_A_POINT);
    for (index, point) in passed.enumerate() {
        now.point_id = tempo.point_id(index);
        (now.bpm, now.tempo_of) = (point.bpm, Some(index));
        if let Some(signature) = point.signature {
            (now.signature, now.signature_of) = (signature, Some(index));
        }
    }
    now
}

impl InEffect {
    /// A drag begun here, on the map as it is now.
    pub fn dragged(self, now: &TempoMap, bpm: f64) -> Option<Edit> {
        let index = match self.point_id {
            Some(id) => Some(now.point_index(id)?),
            None => None,
        };
        Some(set_tempo(index, bpm))
    }
}

/// The tempo of point `index` of the map, or of the song itself.
#[must_use]
pub fn set_tempo(index: Option<usize>, bpm: f64) -> Edit {
    let action = match index {
        Some(index) => TempoAction::SetPointTempo { index: index as u32, bpm },
        None => TempoAction::SetSongTempo { bpm },
    };
    Edit::Project(ProjectAction::Tempo(action))
}

/// The meter from point `index` of the map, or the song's own.
#[must_use]
pub fn set_signature(index: Option<usize>, signature: TimeSignature) -> Edit {
    let action = match index {
        Some(index) => TempoAction::SetPointSignature {
            index: index as u32,
            signature: Some(signature),
        },
        None => TempoAction::SetSongSignature { signature },
    };
    Edit::Project(ProjectAction::Tempo(action))
}

/// What a key does to a meter or key being typed.
#[allow(
    clippy::large_enum_variant,
    reason = "one a gesture, handed on at once: a project action is large (704 bytes since rewrite 2b1f4a8ce), boxing it would only move the copy"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum Retyped {
    Still(Retyping),
    Done(Option<Edit>),
}

/// `key` pressed while `retyping`: still typing, or done with the edit it
/// asks for (none on Escape, or on Enter with something that doesn't read).
pub fn retype_key(retyping: &Retyping, key: &str, project: &ProjectState) -> Retyped {
    let mut next = retyping.clone();
    if let Some(id) = next.point_id {
        let Some(i) = project.tempo.point_index(id) else {
            return Retyped::Done(None);
        };
        if let Retype::Tempo { index } | Retype::Signature { index } = &mut next.what {
            *index = Some(i);
        }
    }
    match key {
        "Enter" => Retyped::Done(match &next.what {
            Retype::Tempo { index } => retyping
                .typed
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|bpm| *bpm > 0.0)
                .map(|bpm| set_tempo(*index, bpm)),
            Retype::Signature { index } => parse_signature(&retyping.typed).map(|signature| set_signature(*index, signature)),
            Retype::Key { at } => parse_key(&retyping.typed).map(|key| key_change(*at, key)),
            // A first chart is its chart item; a chord typed on a chart is
            // the chart's edit (`chart_editing`), as the chart view's is.
            Retype::Chords => chart_text(&retyping.song, &retyping.typed).and_then(|text| {
                let mut next = fresh_after(project);
                chart_editing::begin(project, chart_editing::UNTITLED, &text, &mut || {
                    next += 1;
                    next
                })
                .ok()
                .map(Edit::Together)
            }),
            Retype::Chord { bar, beat, .. } => {
                let chord = retyping.typed.trim().to_owned();
                (!chord.is_empty())
                    .then(|| {
                        chart_editing::edit_song(
                            project,
                            &chart::ChartAction::SetChord {
                                bar: *bar,
                                beat: *beat,
                                chord,
                            },
                        )
                        .ok()
                        .map(Edit::Together)
                    })
                    .flatten()
            }
        }),
        "Escape" => Retyped::Done(None),
        "Backspace" => {
            next.typed.pop();
            Retyped::Still(next)
        }
        typed if typed.chars().count() == 1 => {
            next.typed.push_str(typed);
            Retyped::Still(next)
        }
        _ => Retyped::Still(next),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_follows_the_same_tempo_point_after_an_insertion() {
        let point = TempoPoint::new(8.0, 90.0);
        let map = |points: Vec<TempoPoint>| TempoMap::from_points(120.0, TimeSignature::COMMON, points);
        let held = in_effect(&map(vec![point]), 9.0);
        let first = TempoPoint::new(4.0, 110.0);
        let now = map(vec![first, point]);
        assert_eq!(held.dragged(&now, 95.0), Some(set_tempo(Some(1), 95.0)));
        assert_eq!(held.dragged(&map(vec![first]), 95.0), None);
        let moved = now.apply(&TempoAction::MoveTempoPoint { index: 1, at: 2.0 }).unwrap();
        assert_eq!(held.dragged(&moved, 95.0), Some(set_tempo(Some(0), 95.0)));
    }

    #[test]
    fn what_is_set_where_the_playhead_is_is_what_is_in_effect_there() {
        let waltz = TimeSignature::new(3, 4);
        let faster = TempoPoint::new(12.0, 150.0);
        let slower = TempoPoint {
            signature: Some(waltz),
            ..TempoPoint::new(8.0, 90.0)
        };
        let map = TempoMap::from_points(120.0, TimeSignature::COMMON, [slower, faster]);
        let there = |at: f64| {
            let now = in_effect(&map, at);
            (now.bpm, now.tempo_of, now.signature, now.signature_of)
        };
        assert_eq!(there(7.9), (120.0, None, TimeSignature::COMMON, None));
        assert_eq!(there(8.0), (90.0, Some(0), waltz, Some(0)));
        assert_eq!(there(20.0), (150.0, Some(1), waltz, Some(0)));
        let set = |index, bpm| match set_tempo(index, bpm) {
            Edit::Project(ProjectAction::Tempo(action)) => map.apply(&action).unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!((set(None, 100.0).bpm, set(Some(0), 80.0).points()[0].bpm), (100.0, 80.0));
    }

    fn song() -> ProjectState {
        let tempo = TempoMap::from_points(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            [TempoPoint::new(8.0, 140.0)],
        );
        ProjectState::default()
            .apply(&ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
                bpm: tempo.bpm,
                signature: TimeSignature {
                    numerator: 4,
                    denominator: 4,
                },
                points: tempo.points().to_vec(),
            }))
            .unwrap()
    }

    #[test]
    fn the_tempo_lane_shows_the_start_and_each_change() {
        let marks = tempo_marks(&song());
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].at, marks[0].bpm, marks[0].index), (0.0, 120.0, None));
        assert_eq!((marks[1].at, marks[1].bpm, marks[1].index), (8.0, 140.0, Some(0)));
    }

    #[test]
    fn the_ruler_shows_each_meter_change_and_not_the_start_or_a_tempo_change() {
        let mark = |at, numerator, denominator| TempoMark {
            at,
            bpm: 120.0,
            signature: TimeSignature { numerator, denominator },
            index: None,
        };
        let marks = [
            mark(0.0, 4, 4),
            mark(8.0, 4, 4),
            mark(16.0, 5, 4),
            mark(20.0, 5, 4),
            mark(24.0, 7, 8),
        ];
        let shown: Vec<(f64, u32, u32)> = meter_changes(&marks)
            .iter()
            .map(|(at, meter)| (*at, meter.numerator, meter.denominator))
            .collect();
        assert_eq!(shown, vec![(16.0, 5, 4), (24.0, 7, 8)]);
        assert!(meter_changes(&tempo_marks(&song())).is_empty(), "a tempo change in one meter");
    }

    #[test]
    fn a_time_lands_on_the_nearest_bar() {
        assert_eq!(on_bar(3.9, 2.0), 4.0);
        assert_eq!(on_bar(0.02, 2.0), 0.0);
        assert_eq!(on_bar(5.0, 0.0), 5.0);
    }

    #[test]
    fn a_double_click_adds_a_point_at_the_tempo_playing_there() {
        assert_eq!(
            add_tempo_point(&song(), 10.0),
            Edit::Project(ProjectAction::Tempo(TempoAction::AddTempoPoint {
                point: TempoPoint::new(10.0, 140.0)
            }))
        );
    }

    #[test]
    fn a_meter_and_a_key_typed_and_entered() {
        let typed = |what: Retype, text: &str| {
            let mut retyping = Retyping {
                point_id: None,
                what,
                typed: String::new(),
                song: SongHead::of(&song()),
            };
            for c in text.chars() {
                let Retyped::Still(next) = retype_key(&retyping, &c.to_string(), &song()) else {
                    panic!("still typing")
                };
                retyping = next;
            }
            retype_key(&retyping, "Enter", &song())
        };
        assert_eq!(
            typed(Retype::Signature { index: Some(0) }, "7/8"),
            Retyped::Done(Some(Edit::Project(ProjectAction::Tempo(TempoAction::SetPointSignature {
                index: 0,
                signature: Some(TimeSignature {
                    numerator: 7,
                    denominator: 8
                })
            }))))
        );
        assert_eq!(
            typed(Retype::Signature { index: Some(0) }, "7/9"),
            Retyped::Done(None),
            "not a meter"
        );
        assert_eq!(
            typed(Retype::Tempo { index: Some(0) }, "132"),
            Retyped::Done(Some(Edit::Project(ProjectAction::Tempo(TempoAction::SetPointTempo {
                index: 0,
                bpm: 132.0
            }))))
        );
        let Retyped::Done(Some(Edit::Project(ProjectAction::SongKey(SongKeyAction::SetKeyChange { change })))) =
            typed(Retype::Key { at: 0.0 }, "F#m")
        else {
            panic!("a key")
        };
        assert_eq!(key_name(change.key), "F#m");
        assert_eq!(parse_key("Bb").map(key_name), Some("Bb".into()));
        assert_eq!(parse_key("H"), None);
        // A first chart: its chart item, the chords a bar each.
        let Retyped::Done(Some(Edit::Together(actions))) = typed(Retype::Chords, "Eb Cm Ab Bb") else {
            panic!("a chart")
        };
        let charted = song().apply_all(&actions).expect("the project takes it");
        let marks = chord_marks(&charted);
        assert_eq!(marks.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Eb", "Cm", "Ab", "Bb"]);
        assert_eq!((marks[1].bar, marks[1].beat), (2, 1));
        // A chord typed on it is the chart's own edit.
        let at = marks[1].start + 0.01;
        let what = retype_chords_at(&charted, at);
        assert_eq!(
            what,
            Retype::Chord {
                bar: 2,
                beat: 1,
                at: marks[1].start
            }
        );
        let mut retyping = Retyping {
            point_id: None,
            what,
            typed: String::new(),
            song: SongHead::of(&charted),
        };
        for c in "Cm7".chars() {
            let Retyped::Still(next) = retype_key(&retyping, &c.to_string(), &charted) else {
                panic!("still typing")
            };
            retyping = next;
        }
        let Retyped::Done(Some(Edit::Together(edit))) = retype_key(&retyping, "Enter", &charted) else {
            panic!("an edit")
        };
        assert_eq!(
            edit,
            chart_editing::edit_song(
                &charted,
                &chart::ChartAction::SetChord {
                    bar: 2,
                    beat: 1,
                    chord: "Cm7".into()
                }
            )
            .unwrap(),
            "the same edit as the chart view's"
        );
        assert_eq!(chord_marks(&charted.apply_all(&edit).unwrap())[1].name, "Cm7");
        assert_eq!(retype_chords_at(&song(), 1.0), Retype::Chords, "no chart: a first one");
    }

    #[test]
    fn a_charts_chords_start_on_the_songs_bars() {
        // 120 bpm 4/4 (until 8 s): a bar is 2 s.
        let text = "DEMO SONG - SESSION\n4/4\n\nintro 4\n| C | G/B | Am | F |\n";
        let edit = chart_editing::edit_song(&song(), &chart::ChartAction::SetChartText { text: text.into() }).expect("the chart reads");
        let charted = song().apply_all(&edit).expect("the project takes it");
        let marks: Vec<(String, f64)> = chord_marks(&charted)
            .into_iter()
            .map(|m| (m.name, (m.start * 1000.0).round() / 1000.0))
            .collect();
        assert_eq!(
            marks,
            [("C".into(), 0.0), ("G/B".into(), 2.0), ("Am".into(), 4.0), ("F".into(), 6.0)],
            "a chord a bar, each on its barline"
        );
    }

    #[test]
    fn a_bar_counts_the_beats_of_its_own_meter() {
        // 4/4 at 120 for two bars (4 s), then 5/4.
        let tempo = TempoMap::from_points(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            [TempoPoint {
                signature: Some(TimeSignature {
                    numerator: 5,
                    denominator: 4,
                }),
                ..TempoPoint::new(4.0, 120.0)
            }],
        );
        assert_eq!(bar_at(&tempo, 1.75), (1, 4, 0.5), "bar 1's last beat, half through");
        let (bar, beat, _) = bar_at(&tempo, 4.0 + 4.0 * 0.5);
        assert_eq!((bar, beat), (3, 5), "the 5/4 bar's fifth beat, not the next bar's first");
    }

    #[test]
    fn a_dragged_beat_wraps_into_the_next_bar_in_its_own_meter() {
        // 4/4 at 120 for two bars (4 s), then 5/4: a beat is 0.5 s.
        let tempo = TempoMap::from_points(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            [TempoPoint {
                signature: Some(TimeSignature {
                    numerator: 5,
                    denominator: 4,
                }),
                ..TempoPoint::new(4.0, 120.0)
            }],
        );
        let at = |s: f64| bar_at(&tempo, s);
        assert_eq!(at(shifted(&tempo, 1.5, BarPart::Beat, 1)).0, 2, "bar 1's 4th beat on one: bar 2");
        assert_eq!(at(shifted(&tempo, 4.0, BarPart::Beat, 4)), (3, 5, 0.0), "the 5/4 bar's fifth beat");
        assert_eq!(at(shifted(&tempo, 4.0, BarPart::Beat, 5)), (4, 1, 0.0), "then the next bar");
        assert_eq!(
            at(shifted(&tempo, 4.0, BarPart::Beat, -1)),
            (2, 4, 0.0),
            "back into 4/4's last beat"
        );
        assert_eq!(shifted(&tempo, 0.0, BarPart::Beat, -3), 0.0, "never before the start");
        assert_eq!(at(shifted(&tempo, 0.0, BarPart::Bar, 2)), (3, 1, 0.0));
        let (bar, beat, fraction) = at(shifted(&tempo, 0.0, BarPart::Sub, 150));
        assert_eq!((bar, beat), (1, 2), "150 hundredths: a beat and a half");
        assert!((fraction - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_sections_meter_keeps_its_chords_on_the_songs_bars() {
        // 4/4 at 120 until 8 s, then 5/4 (a bar 2.5 s).
        let tempo = TempoMap::from_points(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            [TempoPoint {
                signature: Some(TimeSignature {
                    numerator: 5,
                    denominator: 4,
                }),
                ..TempoPoint::new(8.0, 120.0)
            }],
        );
        let song = ProjectState::default()
            .apply(&ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
                bpm: tempo.bpm,
                signature: TimeSignature {
                    numerator: 4,
                    denominator: 4,
                },
                points: tempo.points().to_vec(),
            }))
            .unwrap();
        let text = "DEMO SONG - SESSION\n4/4\n\nintro 4\n| C | G/B | Am | F |\n\npre 2 5/4\n| Dm7 | G7sus4 |\n";
        let edit = chart_editing::edit_song(&song, &chart::ChartAction::SetChartText { text: text.into() }).expect("the chart reads");
        let charted = song.apply_all(&edit).expect("the project takes it");
        let marks: Vec<(String, f64)> = chord_marks(&charted)
            .into_iter()
            .map(|m| (m.name, (m.start * 1000.0).round() / 1000.0))
            .collect();
        assert_eq!(marks[4..], [("Dm7".into(), 8.0), ("G7sus4".into(), 10.5)], "{marks:?}");
    }

    #[test]
    fn the_bars_start_where_the_tempo_map_says_through_each_meter_change() {
        // The demo: 4/4 at 120 to 16 s, 5/4 to 21 s, 6/8 to 27 s, then 4/4 at 96.
        let meter = |numerator, denominator| Some(TimeSignature { numerator, denominator });
        let tempo = tempo_map::TempoMap::from_points(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            [
                TempoPoint {
                    signature: meter(5, 4),
                    ..TempoPoint::new(16.0, 120.0)
                },
                TempoPoint {
                    signature: meter(6, 8),
                    ..TempoPoint::new(21.0, 120.0)
                },
                TempoPoint {
                    signature: meter(4, 4),
                    ..TempoPoint::new(27.0, 96.0)
                },
            ],
        );
        let rounded: Vec<f64> = bar_starts(&tempo, 32.0)
            .into_iter()
            .map(|at| (at * 1000.0).round() / 1000.0)
            .collect();
        assert_eq!(
            rounded,
            [
                0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.5, 21.0, 22.5, 24.0, 25.5, 27.0, 29.5, 32.0
            ]
        );
    }
}
