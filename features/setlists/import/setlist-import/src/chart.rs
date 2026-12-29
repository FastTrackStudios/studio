//! A song's `.kf` laid into its session through the chart path the
//! arrangement and the Music Stand read (`chart_apply::apply_with_lyrics`:
//! the chart's text kept in the song, its MIDI on the Keyflow folder, its
//! Master Rhythm item and parts, its sections, tempo map, key and song
//! markers, the synced lyrics), and how its sections line up with the
//! regions the session had before.
//!
//! **The session is the truth** (the owner's recording, and his
//! markers, regions and tempo map made against it): a session that has a
//! tempo map or regions keeps every one of them, untouched. The chart
//! conforms to it: its bars are placed on the session's tempo map, bar 1
//! on the session's `SONGSTART` (each thing it places at its beat in the
//! chart, moved by the beats between the chart's bar 1 and the session's,
//! read off the session's map: its MIDI items' notes are in the project's
//! quarter notes, so they fall on the session's beats), its key changes
//! the same way, and its synced lyrics at their own seconds from
//! `SONGSTART` (an `.lrc` is timed against the recording). The chart's
//! regions, markers and tempo map are not laid; a chart tempo that
//! disagrees with the session's is reported, not applied.
//!
//! **A session with nothing in it** (no tempo map, no regions): the chart
//! lays it out, as `chart_apply` does for an empty song, its bar 1 on
//! `SONGSTART` when there is one. `chart_apply` lays a chart from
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
use tempo_map::{TempoAction, TempoMap, TempoPoint};
use time::{Beats, Seconds};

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
    /// Conformed to the session (its tempo map, regions and markers kept),
    /// rather than laying the song out.
    pub conformed: bool,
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
    let song_start = project
        .marks
        .markers()
        .iter()
        .find(|marker| marker.name == chart_apply::SONG_START)
        .map(|marker| marker.at);
    let mut next = project
        .marks
        .markers()
        .iter()
        .map(|m| m.id.0)
        .chain(project.marks.regions().iter().map(|r| r.id.0))
        .max()
        .unwrap_or(0)
        + 1000;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply_with_lyrics(kf, lrc, title, project, &mut fresh)?;
    if has_a_timeline(project) {
        return conformed(project, applied, before, song_start);
    }
    let moved = song_start.map_or(0.0, |at| at - applied.layout.song_start).max(0.0);
    let actions = if moved > MOVED_AT_LEAST {
        later(applied.actions, moved, &applied.layout)
    } else {
        applied.actions
    };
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
        conformed: false,
    })
}

/// Whether the session has a timeline of its own: a tempo map or regions.
fn has_a_timeline(project: &ProjectState) -> bool {
    !project.tempo.points().is_empty() || !project.marks.regions().is_empty()
}

/// `applied` made to fit `project`, which keeps its tempo map, regions and
/// markers: see the module's documentation.
fn conformed(
    project: &ProjectState,
    applied: chart_apply::Applied,
    before: Vec<(String, f64)>,
    song_start: Option<f64>,
) -> Result<Charted, NotLaid> {
    let chart = &applied.layout.tempo;
    let session = &project.tempo;
    // Bar 1: the chart's, on the session's SONGSTART (else where the chart
    // has it), unless the chart's sections line up with more of the
    // session's regions from another region's start.
    let bar_one = bar_one(
        &applied.layout,
        chart,
        session,
        &before,
        song_start.unwrap_or(applied.layout.song_start),
    );
    let shift = session.beats_at(Seconds(bar_one)).0 - chart.beats_at(Seconds(applied.layout.song_start)).0;
    let beat = |at: f64| chart.beats_at(Seconds(at.max(0.0))).0 + shift;
    let place = |at: f64| session.seconds_at(Beats(beat(at))).0;
    let seconds_after = bar_one - applied.layout.song_start;
    let actions: Vec<ProjectAction> = applied
        .actions
        .into_iter()
        .filter_map(|action| match action {
            // The session's timeline is the truth: never replaced.
            ProjectAction::Tempo(_) | ProjectAction::Marker(_) | ProjectAction::Automation(_) => None,
            ProjectAction::SongKey(SongKeyAction::SetKeyChange { change }) if change.at > 0.0 => {
                Some(ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                    change: KeyChange {
                        at: place(change.at),
                        ..change
                    },
                }))
            }
            ProjectAction::Item(ItemAction::AddItem { item }) => Some(ProjectAction::Item(ItemAction::AddItem {
                item: fitted(item, chart, session, &beat, &place, seconds_after),
            })),
            other => Some(other),
        })
        .collect();
    let laid = project.apply_all(&actions).map_err(|why| NotLaid::Refused(why.to_string()))?;
    // Beside each chart section, in order, the session's regions from bar 1.
    let from_bar_one: Vec<&(String, f64)> = before.iter().filter(|(_, start)| *start > bar_one - LINED_UP).collect();
    let sections = applied
        .layout
        .sections
        .iter()
        .enumerate()
        .map(|(n, section)| Lined {
            chart: section.name.clone(),
            chart_start: place(section.start),
            session: from_bar_one.get(n).map(|region| (*region).clone()),
        })
        .collect();
    Ok(Charted {
        project: laid,
        sections,
        song_start: (place(applied.layout.song_start), song_start),
        tempo: (applied.layout.tempo.bpm, session.tempo_at(Seconds(bar_one))),
        moved: 0.0,
        conformed: true,
    })
}

/// Where the chart's bar 1 goes in the session: `song_start`, unless the
/// chart's sections, laid from one of the session's region starts, line up
/// (within [`LINED_UP`]) with more of its regions. Drive To LA's chart
/// leaves out the 4-bar intro the session's SONGSTART counts from (its
/// bar 1 is the verse): from SONGSTART 2 of its 17 sections lined up, from
/// the verse's region all of them.
fn bar_one(layout: &chart_apply::Layout, chart: &TempoMap, session: &TempoMap, regions: &[(String, f64)], song_start: f64) -> f64 {
    let lined_up = |bar_one: f64| {
        let shift = session.beats_at(Seconds(bar_one)).0 - chart.beats_at(Seconds(layout.song_start)).0;
        layout
            .sections
            .iter()
            .map(|section| {
                session
                    .seconds_at(Beats(chart.beats_at(Seconds(section.start.max(0.0))).0 + shift))
                    .0
            })
            .filter(|at| regions.iter().any(|(_, start)| (start - at).abs() < LINED_UP))
            .count()
    };
    let from_song_start = lined_up(song_start);
    regions
        .iter()
        .map(|(_, start)| (*start, lined_up(*start)))
        .filter(|&(_, count)| count > from_song_start)
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.total_cmp(&a.0)))
        .map_or(song_start, |(start, _)| start)
}

/// A chart section this close to a session region's start lines up with it.
const LINED_UP: f64 = 0.05;

/// A chart item placed on the session's map: from and to the places its
/// start and end beats come to (`place`); its notes, in the project's
/// quarter notes, fall on the session's beats. An item that would start
/// before 0 (the chart's count-in, with bar 1 nearer 0 than the count-in is
/// long) starts at 0 without what comes before it, its notes kept on their
/// beats ([`from_beat`]). The lyrics are the exception: an `.lrc` is timed
/// in seconds against the recording, so each line is put at its own time
/// from SONGSTART (`seconds_after` later than the chart has it) and written
/// in the session's quarter notes.
fn fitted(
    item: Item,
    chart: &TempoMap,
    session: &TempoMap,
    beat: &dyn Fn(f64) -> f64,
    place: &dyn Fn(f64) -> f64,
    seconds_after: f64,
) -> Item {
    let start = place(item.position);
    let end = place(item.position + item.length);
    let before_zero = (-beat(item.position)).max(0.0);
    let item = match midi_item::MidiItem::from_data(&item.data) {
        Some(content) if before_zero > 0.0 => {
            let ticks = (before_zero * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
            Item {
                data: from_beat(content, ticks).write_into(&item.data),
                ..item
            }
        }
        _ => item,
    };
    let lyrics = midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Lyrics);
    let data = match (lyrics, midi_item::MidiItem::from_data(&item.data)) {
        (true, Some(mut content)) => {
            let tpq = midi_item::TICKS_PER_QUARTER as f64;
            let chart_start = chart.beats_at(Seconds(item.position.max(0.0))).0;
            let session_start = session.beats_at(Seconds(start)).0;
            for event in content.events.values_mut() {
                let seconds = chart.seconds_at(Beats(chart_start + event.at as f64 / tpq)).0 + seconds_after;
                event.at = ((session.beats_at(Seconds(seconds)).0 - session_start) * tpq).round().max(0.0) as i64;
            }
            content.write_into(&item.data)
        }
        _ => item.data.clone(),
    };
    Item {
        position: start,
        length: (end - start).max(0.0),
        data,
        ..item
    }
}

/// `content` from `ticks` in: everything `ticks` earlier, what ends before
/// then gone, a note sounding over it cut there, and the key in force kept
/// at 0.
fn from_beat(mut content: midi_item::MidiItem, ticks: i64) -> midi_item::MidiItem {
    content.notes.retain(|_, note| note.start + note.length > ticks);
    for note in content.notes.values_mut() {
        let start = note.start - ticks;
        note.length += start.min(0);
        note.start = start.max(0);
    }
    let notes = &content.notes;
    content.notation.retain(|id, _| notes.contains_key(id));
    let key_in_force = content
        .events
        .iter()
        .filter(|(_, event)| event.at <= ticks && matches!(event.body, midi_item::Body::Key { .. }))
        .max_by_key(|(_, event)| event.at)
        .map(|(id, _)| *id);
    content.events.retain(|id, event| match &event.body {
        midi_item::Body::Expression { note, .. } => notes.contains_key(note) && event.at >= ticks,
        _ => event.at >= ticks || Some(*id) == key_in_force,
    });
    for event in content.events.values_mut() {
        event.at = (event.at - ticks).max(0);
    }
    if content.length > 0 {
        content.length = (content.length - ticks).max(1);
    }
    content
}

/// Less than this apart, a chart is laid where it is: a millisecond.
const MOVED_AT_LEAST: f64 = 1e-3;

/// `actions` (what `chart_apply` made) with everything they place moved
/// `by` seconds later: the tempo map's points (and a meter point where bar
/// 1 now is), key changes after the opening key, regions (the song's own
/// still from 0), markers and items.
fn later(mut actions: Vec<ProjectAction>, by: f64, layout: &chart_apply::Layout) -> Vec<ProjectAction> {
    // The chart's map is the song's already (laid before): it moves too.
    if !actions
        .iter()
        .any(|action| matches!(action, ProjectAction::Tempo(TempoAction::ReplaceTempoMap { .. })))
    {
        actions.insert(
            0,
            ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
                bpm: layout.tempo.bpm,
                signature: layout.tempo.signature,
                points: layout.tempo.points().to_vec(),
            }),
        );
    }
    actions
        .into_iter()
        .map(|action| match action {
            ProjectAction::Tempo(TempoAction::ReplaceTempoMap { bpm, signature, points }) => {
                let mut moved: Vec<TempoPoint> = points
                    .into_iter()
                    .map(|point| TempoPoint {
                        at: point.at + by,
                        ..point
                    })
                    .collect();
                if moved.first().is_none_or(|first| first.at > by + MOVED_AT_LEAST) {
                    moved.insert(
                        0,
                        TempoPoint {
                            at: by,
                            bpm: layout.tempo.bpm,
                            signature: Some(layout.tempo.signature),
                            ..TempoPoint::new(by, layout.tempo.bpm)
                        },
                    );
                } else if let Some(first) = moved.first_mut() {
                    first.signature = first.signature.or(Some(layout.tempo.signature));
                }
                ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
                    bpm,
                    signature,
                    points: moved,
                })
            }
            ProjectAction::SongKey(SongKeyAction::SetKeyChange { change }) if change.at > 0.0 => {
                ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                    change: KeyChange {
                        at: change.at + by,
                        ..change
                    },
                })
            }
            ProjectAction::Marker(MarkerAction::AddRegion { region }) => {
                let start = if region.lane == Some(chart_apply::SONG_LANE) && region.start <= 0.0 {
                    region.start
                } else {
                    region.start + by
                };
                ProjectAction::Marker(MarkerAction::AddRegion {
                    region: Region {
                        start,
                        end: region.end + by,
                        ..region
                    },
                })
            }
            ProjectAction::Marker(MarkerAction::AddMarker { marker }) => ProjectAction::Marker(MarkerAction::AddMarker {
                marker: Marker {
                    at: marker.at + by,
                    ..marker
                },
            }),
            ProjectAction::Item(ItemAction::AddItem { item }) => ProjectAction::Item(ItemAction::AddItem {
                item: Item {
                    position: item.position + by,
                    ..item
                },
            }),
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

/// `project` with the chart's folder (`chart_apply::midi::FOLDER`) at the
/// top, right after the Guide family: the golden template's order (`first
/// (Guide Chart Keyflow)`, old Studio's `order_top_level`: Guide, then its
/// Keyflow folder). A chart laid after the show was organised lands at the
/// bottom, out of the window below every family. None to move: as it was.
#[must_use]
pub fn chart_at_the_top(project: &ProjectState) -> ProjectState {
    let tracks = project.tracks.all();
    let top = |name: &str| {
        tracks
            .iter()
            .find(|t| t.parent.is_none() && t.name.eq_ignore_ascii_case(name))
            .map(|t| t.id)
    };
    let Some(chart) = top(chart_apply::midi::FOLDER) else {
        return project.clone();
    };
    let within = |id: track::TrackId, folder: track::TrackId| id == folder || project.tracks.is_within(id, folder);
    let moving: Vec<&track::Track> = tracks.iter().filter(|t| within(t.id, chart)).collect();
    // Where it goes: after the Guide family's last row, else first.
    let after_guide = top("Guide")
        .and_then(|guide| tracks.iter().rposition(|t| within(t.id, guide)))
        .map_or(0, |last| last + 1);
    let mut moved = project.clone();
    for (n, track) in moving.iter().enumerate() {
        let to = (after_guide + n) as u32;
        let action = project::ProjectAction::Track(track::TrackAction::MoveTrack {
            id: track.id,
            to,
            parent: track.parent,
        });
        match moved.apply_all(std::slice::from_ref(&action)) {
            Ok(next) => moved = next,
            Err(_) => return project.clone(),
        }
    }
    moved
}
