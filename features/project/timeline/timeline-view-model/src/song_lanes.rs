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
    let start = TempoMark { at: 0.0, bpm: map.bpm, signature: map.signature_at(Seconds(0.0)), index: None };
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
    project.key.changes().iter().map(|change| KeyMark { at: change.at, name: key_name(change.key) }).collect()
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
    Edit::Project(ProjectAction::Tempo(TempoAction::AddTempoPoint { point: TempoPoint::new(at.max(0.0), bpm) }))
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
    /// The song's chords, a bar each from bar 1 ("Eb Cm Ab Bb").
    Chords,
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
        SongHead { bpm: project.tempo.bpm, meter: (meter.numerator, meter.denominator), key: project.key.changes().first().map(|change| key_name(change.key)) }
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
    Some(format!("Song - Studio\n{:.0}bpm {}/{}{key}\n\nVS {}\n{}\n", song.bpm, song.meter.0, song.meter.1, chords.len(), chords.join(" | ")))
}

/// The song's chords as its chart plays them (what the chord band draws),
/// on the song's tempo map: its written chart's, else its chart item's,
/// none when it has neither.
pub fn chord_marks(project: &ProjectState) -> Vec<chart_reader::TimedChord> {
    let chart_item = project
        .items
        .all()
        .iter()
        .find(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart))
        .and_then(midi_item::MidiItem::of);
    chart_reader::chords_written(&project.chart, chart_item.as_ref(), Some(&project.tempo))
}

/// What a key does to a meter or key being typed.
#[derive(Debug, Clone, PartialEq)]
pub enum Retyped {
    Still(Retyping),
    Done(Option<Edit>),
}

/// `key` pressed while `retyping`: still typing, or done with the edit it
/// asks for (none on Escape, or on Enter with something that doesn't read).
pub fn retype_key(retyping: &Retyping, key: &str) -> Retyped {
    let mut next = retyping.clone();
    match key {
        "Enter" => Retyped::Done(match &retyping.what {
            Retype::Tempo { index } => retyping.typed.trim().parse::<f64>().ok().filter(|bpm| *bpm > 0.0).map(|bpm| match index {
                Some(index) => Edit::Project(ProjectAction::Tempo(TempoAction::SetPointTempo { index: *index as u32, bpm })),
                None => Edit::Project(ProjectAction::Tempo(TempoAction::SetSongTempo { bpm })),
            }),
            Retype::Signature { index } => parse_signature(&retyping.typed).map(|signature| match index {
                Some(index) => Edit::Project(ProjectAction::Tempo(TempoAction::SetPointSignature { index: *index as u32, signature: Some(signature) })),
                None => Edit::Project(ProjectAction::Tempo(TempoAction::SetSongSignature { signature })),
            }),
            Retype::Key { at } => parse_key(&retyping.typed).map(|key| Edit::Project(ProjectAction::SongKey(SongKeyAction::SetKeyChange { change: KeyChange { at: *at, key } }))),
            Retype::Chords => chart_text(&retyping.song, &retyping.typed).map(|text| Edit::Project(ProjectAction::SongChart(song_chart::SongChartAction::SetChart { text }))),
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
        let tempo = TempoMap::from_points(120.0, TimeSignature { numerator: 4, denominator: 4 }, [TempoPoint::new(8.0, 140.0)]);
        ProjectState::default().apply(&ProjectAction::Tempo(TempoAction::ReplaceTempoMap { bpm: tempo.bpm, signature: TimeSignature { numerator: 4, denominator: 4 }, points: tempo.points().to_vec() })).unwrap()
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
        assert_eq!(add_tempo_point(&song(), 10.0), Edit::Project(ProjectAction::Tempo(TempoAction::AddTempoPoint { point: TempoPoint::new(10.0, 140.0) })));
    }

    #[test]
    fn a_meter_and_a_key_typed_and_entered() {
        let typed = |what: Retype, text: &str| {
            let mut retyping = Retyping { what, typed: String::new(), song: SongHead::of(&song()) };
            for c in text.chars() {
                let Retyped::Still(next) = retype_key(&retyping, &c.to_string()) else { panic!("still typing") };
                retyping = next;
            }
            retype_key(&retyping, "Enter")
        };
        assert_eq!(
            typed(Retype::Signature { index: Some(0) }, "7/8"),
            Retyped::Done(Some(Edit::Project(ProjectAction::Tempo(TempoAction::SetPointSignature { index: 0, signature: Some(TimeSignature { numerator: 7, denominator: 8 }) }))))
        );
        assert_eq!(typed(Retype::Signature { index: Some(0) }, "7/9"), Retyped::Done(None), "not a meter");
        assert_eq!(typed(Retype::Tempo { index: Some(0) }, "132"), Retyped::Done(Some(Edit::Project(ProjectAction::Tempo(TempoAction::SetPointTempo { index: 0, bpm: 132.0 })))));
        let Retyped::Done(Some(Edit::Project(ProjectAction::SongKey(SongKeyAction::SetKeyChange { change })))) = typed(Retype::Key { at: 0.0 }, "F#m") else { panic!("a key") };
        assert_eq!(key_name(change.key), "F#m");
        assert_eq!(parse_key("Bb").map(key_name), Some("Bb".into()));
        assert_eq!(parse_key("H"), None);
        let Retyped::Done(Some(Edit::Project(ProjectAction::SongChart(song_chart::SongChartAction::SetChart { text })))) = typed(Retype::Chords, "Eb Cm Ab Bb") else { panic!("a chart") };
        let chords: Vec<String> = chart_reader::written_chords(&text, None).expect("it reads").into_iter().map(|c| c.name).collect();
        assert_eq!(chords, ["Eb", "Cm", "Ab", "Bb"]);
    }
}
