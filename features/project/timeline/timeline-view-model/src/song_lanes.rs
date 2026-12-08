//! The song's lanes under the ruler: the tempo (each change, its tempo and
//! meter), the key (each key change) and the chart (its sections and bars).
//! A double-click on the tempo lane adds a tempo point; a double-click on a
//! meter or a key starts typing a new one ("7/8", "F#m"), Enter sets it.

use project::{ProjectAction, ProjectState};
use song_key::{Key, KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use time::Seconds;

use crate::Edit;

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

/// Past every id the project has (a track, an item, a marker or region).
fn fresh_after(project: &ProjectState) -> u64 {
    let tracks = project.tracks.all().iter().map(|track| track.id.0);
    let items = project.items.all().iter().map(|item| item.id.0);
    let marks = project
        .marks
        .markers()
        .iter()
        .map(|mark| mark.id.0)
        .chain(project.marks.regions().iter().map(|region| region.id.0));
    tracks.chain(items).chain(marks).max().unwrap_or(0)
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
    match key {
        "Enter" => Retyped::Done(match &retyping.what {
            Retype::Tempo { index } => retyping
                .typed
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|bpm| *bpm > 0.0)
                .map(|bpm| match index {
                    Some(index) => Edit::Project(ProjectAction::Tempo(TempoAction::SetPointTempo { index: *index as u32, bpm })),
                    None => Edit::Project(ProjectAction::Tempo(TempoAction::SetSongTempo { bpm })),
                }),
            Retype::Signature { index } => parse_signature(&retyping.typed).map(|signature| match index {
                Some(index) => Edit::Project(ProjectAction::Tempo(TempoAction::SetPointSignature {
                    index: *index as u32,
                    signature: Some(signature),
                })),
                None => Edit::Project(ProjectAction::Tempo(TempoAction::SetSongSignature { signature })),
            }),
            Retype::Key { at } => parse_key(&retyping.typed).map(|key| {
                Edit::Project(ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                    change: KeyChange { at: *at, key },
                }))
            }),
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
    use tempo_map::TempoMap;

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
}
