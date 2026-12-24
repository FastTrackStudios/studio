//! The song's chart: its sections as the ruler has them, a bar a line on
//! its tempo map (the orchestra's meters too), each of the song's bars
//! the harmony's chord (`fixture/harmony.txt`, a reading of the bass, not
//! his chart: the session he saved has none, and no lyrics). Written as
//! the song's own chart, so the Chart panel shows it and the keys and
//! synths are seen to follow it.
//!
//! Made by `chart_reader`'s generated chart, the one a song nobody charted
//! shows, given the harmony as the notes the song sounds: the same
//! sections, bars and meters, spelt in the song's key.

use chart_reader::{Heard, Song};
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;
use time::Seconds;

use super::harmony::{BAR, Chord, SONG};

/// The song's title, as its chart names it.
pub const TITLE: &str = "Unbreakable";

/// The chart of `project` (its sections, tempo map and key) with `chords`
/// a bar each from the song's start: its text, in Keyflow.
pub fn text(project: &ProjectState, chords: &[Chord]) -> String {
    let beats = |at: f64| project.tempo.beats_at(Seconds(at)).0;
    let notes: Vec<Heard> = chords
        .iter()
        .enumerate()
        .flat_map(|(bar, chord)| {
            let start = SONG.0 + bar as f64 * BAR;
            let (from, to) = (beats(start), beats(start + BAR));
            // Close position from the root, under middle C.
            chord.intervals().map(move |interval| Heard {
                start: from,
                end: to,
                pitch: 48 + chord.root + interval,
                velocity: 90,
            })
        })
        .collect();
    let song = Song {
        title: TITLE,
        regions: project.marks.regions(),
        tempo: &project.tempo,
        key: project.key.key(),
        notes: &notes,
    };
    chart_reader::generated_marked(&song, project.marks.markers()).summary.text
}

/// [`text`] as the song's chart: one action.
pub fn action(project: &ProjectState, chords: &[Chord]) -> ProjectAction {
    ProjectAction::SongChart(SongChartAction::SetChart {
        text: text(project, chords),
    })
}
