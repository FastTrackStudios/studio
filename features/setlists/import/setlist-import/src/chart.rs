//! A song's `.kf` laid into its session through the chart path the
//! arrangement and the Music Stand read (`chart_apply::apply_with_lyrics`:
//! the chart's text kept in the song, its MIDI on the Keyflow folder, its
//! Master Rhythm item and parts, its sections, tempo map, key and song
//! markers, the synced lyrics), and how its sections line up with the
//! regions the session had before.
//!
//! **Bar 1 on the session's `SONGSTART`.** `chart_apply` lays a chart from
//! 0 (its count-in, then bar 1), as old Studio did for a song with nothing
//! in it. A session made from a recording has its song start where the
//! recording has it (Silent Night's is 28 s in, after a free intro), so
//! everything the chart lays (its tempo map, regions, markers, key changes
//! and items) is moved later by the difference, a meter point put where
//! bar 1 now is so the bars count from it, and the opening tempo and meter
//! held before it. The song's own region still starts at 0. A chart whose
//! bar 1 is already later than `SONGSTART` isn't moved (it can't start
//! before 0); how far apart they are is in the report.

use item::{Item, ItemAction};
use marker::{Marker, MarkerAction, Region};
use project::{ProjectAction, ProjectState};
use song_key::{KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoPoint};

/// The chart laid, and how it lines up.
#[derive(Debug, Clone)]
pub struct Charted {
    pub project: ProjectState,
    /// Each chart section beside the session's region of the same place.
    pub sections: Vec<Lined>,
    /// The chart's first bar and the session's `SONGSTART`, seconds.
    pub song_start: (f64, Option<f64>),
    /// The chart's opening tempo and the session's.
    pub tempo: (f64, f64),
    /// How much later than `chart_apply` lays it the chart was put, seconds.
    pub moved: f64,
}

/// One chart section and the session region it was compared with.
#[derive(Debug, Clone, PartialEq)]
pub struct Lined {
    pub chart: String,
    pub chart_start: f64,
    /// The session region in the same place in order, if it had one.
    pub session: Option<(String, f64)>,
}

impl Lined {
    /// Seconds the chart's section starts after the session's (negative: before).
    pub fn off_by(&self) -> Option<f64> {
        self.session.as_ref().map(|(_, at)| self.chart_start - at)
    }
}

impl Charted {
    /// The largest distance between a chart section and its session region, seconds.
    pub fn worst(&self) -> Option<f64> {
        self.sections.iter().filter_map(Lined::off_by).map(f64::abs).reduce(f64::max)
    }
}

/// Why a chart wasn't laid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotLaid {
    #[error(transparent)]
    Chart(#[from] chart_apply::NotApplied),
    #[error("the session refused the chart's actions: {0}")]
    Refused(String),
}

/// The chart in `kf` (with the synced lyrics `lrc`) laid over `project`,
/// as `title` names it.
///
/// # Errors
///
/// [`NotLaid`]: the chart doesn't read or has no bars (the parser's
/// words), or the session refuses what it makes.
pub fn lay(project: &ProjectState, kf: &str, lrc: Option<&str>, title: &str) -> Result<Charted, NotLaid> {
    let before = sections_of(project);
    let song_start = project.marks.markers().iter().find(|marker| marker.name == chart_apply::SONG_START).map(|marker| marker.at);
    let mut next = project.marks.markers().iter().map(|m| m.id.0).chain(project.marks.regions().iter().map(|r| r.id.0)).max().unwrap_or(0) + 1000;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply_with_lyrics(kf, lrc, title, project, &mut fresh)?;
    let moved = song_start.map_or(0.0, |at| at - applied.layout.song_start).max(0.0);
    let actions = if moved > MOVED_AT_LEAST { later(applied.actions, moved, &applied.layout) } else { applied.actions };
    let laid = project.apply_all(&actions).map_err(|why| NotLaid::Refused(why.to_string()))?;
    let moved = if moved > MOVED_AT_LEAST { moved } else { 0.0 };
    let sections = applied
        .layout
        .sections
        .iter()
        .enumerate()
        .map(|(n, section)| Lined {
            chart: section.name.clone(),
            chart_start: section.start + moved,
            session: before.get(n).cloned(),
        })
        .collect();
    Ok(Charted {
        project: laid,
        sections,
        song_start: (applied.layout.song_start + moved, song_start),
        tempo: (applied.layout.tempo.bpm, project.tempo.bpm),
        moved,
    })
}

/// Less than this apart, a chart is laid where it is: a millisecond.
const MOVED_AT_LEAST: f64 = 1e-3;

/// `actions` (what `chart_apply` made) with everything they place moved
/// `by` seconds later: the tempo map's points (and a meter point where bar
/// 1 now is), key changes after the opening key, regions (the song's own
/// still from 0), markers and items.
fn later(mut actions: Vec<ProjectAction>, by: f64, layout: &chart_apply::Layout) -> Vec<ProjectAction> {
    // The chart's map is the song's already (laid before): it moves too.
    if !actions.iter().any(|action| matches!(action, ProjectAction::Tempo(TempoAction::ReplaceTempoMap { .. }))) {
        actions.insert(0, ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
            bpm: layout.tempo.bpm,
            signature: layout.tempo.signature,
            points: layout.tempo.points().to_vec(),
        }));
    }
    actions
        .into_iter()
        .map(|action| match action {
            ProjectAction::Tempo(TempoAction::ReplaceTempoMap { bpm, signature, points }) => {
                let mut moved: Vec<TempoPoint> = points.into_iter().map(|point| TempoPoint { at: point.at + by, ..point }).collect();
                if moved.first().is_none_or(|first| first.at > by + MOVED_AT_LEAST) {
                    moved.insert(0, TempoPoint {
                        at: by,
                        bpm: layout.tempo.bpm,
                        signature: Some(layout.tempo.signature),
                        ..TempoPoint::new(by, layout.tempo.bpm)
                    });
                } else if let Some(first) = moved.first_mut() {
                    first.signature = first.signature.or(Some(layout.tempo.signature));
                }
                ProjectAction::Tempo(TempoAction::ReplaceTempoMap { bpm, signature, points: moved })
            }
            ProjectAction::SongKey(SongKeyAction::SetKeyChange { change }) if change.at > 0.0 => {
                ProjectAction::SongKey(SongKeyAction::SetKeyChange { change: KeyChange { at: change.at + by, ..change } })
            }
            ProjectAction::Marker(MarkerAction::AddRegion { region }) => {
                let start = if region.lane == Some(chart_apply::SONG_LANE) && region.start <= 0.0 { region.start } else { region.start + by };
                ProjectAction::Marker(MarkerAction::AddRegion { region: Region { start, end: region.end + by, ..region } })
            }
            ProjectAction::Marker(MarkerAction::AddMarker { marker }) => ProjectAction::Marker(MarkerAction::AddMarker { marker: Marker { at: marker.at + by, ..marker } }),
            ProjectAction::Item(ItemAction::AddItem { item }) => ProjectAction::Item(ItemAction::AddItem { item: Item { position: item.position + by, ..item } }),
            other => other,
        })
        .collect()
}

/// The session's sections before the chart: its regions that aren't the
/// song's own (on the SONG lane, or as long as the song), by start.
fn sections_of(project: &ProjectState) -> Vec<(String, f64)> {
    let mut regions: Vec<(String, f64)> = project
        .marks
        .regions()
        .iter()
        .filter(|region| region.lane != Some(chart_apply::SONG_LANE) && !region.name.trim().is_empty())
        .map(|region| (region.name.clone(), region.start))
        .collect();
    regions.sort_by(|a, b| a.1.total_cmp(&b.1));
    regions
}
