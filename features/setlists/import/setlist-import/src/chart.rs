//! A song's `.kf` laid into its session through the chart path the
//! arrangement and the Music Stand read (`chart_apply::apply_with_lyrics`:
//! the chart's text kept in the song, its MIDI on the Keyflow folder, its
//! Master Rhythm item and parts, its sections, tempo map, key and song
//! markers, the synced lyrics), and how its sections line up with the
//! regions the session had before.

use project::ProjectState;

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
    let laid = project.apply_all(&applied.actions).map_err(|why| NotLaid::Refused(why.to_string()))?;
    let sections = applied
        .layout
        .sections
        .iter()
        .enumerate()
        .map(|(n, section)| Lined {
            chart: section.name.clone(),
            chart_start: section.start,
            session: before.get(n).cloned(),
        })
        .collect();
    Ok(Charted {
        project: laid,
        sections,
        song_start: (applied.layout.song_start, song_start),
        tempo: (applied.layout.tempo.bpm, project.tempo.bpm),
    })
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
