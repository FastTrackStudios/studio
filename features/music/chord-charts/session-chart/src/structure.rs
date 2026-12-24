//! The song's structure changed from its chart (Keyflow) or its regions
//! (Session): one batch of the song's own actions, one undo step, the
//! song moved by `song-structure`'s rules (items whole, never spliced;
//! what crosses a changed boundary listed) and the typed chart changed the
//! same way, so the chart and the song never drift.

use chart_document::{Bar, BarId, ChartDocument, ChartDocumentAction, ContentId, Section, SectionId};
use marker::MarkId;
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;
use song_structure::{NeedsALook, StructureEdit};

use crate::{open, section_regions};

/// A change to the song's structure, by section (its region).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongEdit {
    /// A linked copy of the section right after it (a chorus again).
    Duplicate { region: MarkId },
    /// The section's occurrence gone; its content kept while another links it.
    Remove { region: MarkId },
    /// The section moved before `before` (none: to the end).
    Move { region: MarkId, before: Option<MarkId> },
    /// `bars` more bars (fewer when negative) at bar `at` (from 0) of the
    /// section, and of every section linked to the same content.
    Resize { region: MarkId, at: u32, bars: i32 },
    /// The section made a copy of its own.
    Unlink { region: MarkId },
}

/// What an edit came to: the song's actions (one step), what needs a look,
/// and the song with them applied (made on the way: a long song's edit is
/// thousands of moves, not to be applied twice).
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub actions: Vec<ProjectAction>,
    pub needs_a_look: Vec<NeedsALook>,
    pub song: ProjectState,
}

/// Why an edit can't be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SongEditError {
    #[error("the song has no chart")]
    NoChart,
    #[error("no section of the chart is the region {region:?}")]
    NoSection { region: MarkId },
    #[error("{0}")]
    Structure(String),
    #[error("{0}")]
    Chart(String),
}

/// A number past every id the song and its chart have.
fn ids(project: &ProjectState, chart: &ChartDocument) -> impl FnMut() -> u64 {
    let marks = project
        .marks
        .markers()
        .iter()
        .map(|m| m.id.0)
        .chain(project.marks.regions().iter().map(|r| r.id.0));
    let items = project.items.all().iter().map(|item| item.id.0);
    let mut next = marks.chain(items).max().unwrap_or(0).max(chart.largest_id());
    move || {
        next += 1;
        next
    }
}

fn section_of(chart: &ChartDocument, region: MarkId) -> Result<&Section, SongEditError> {
    chart
        .sections
        .iter()
        .find(|section| section.region == region)
        .ok_or(SongEditError::NoSection { region })
}

/// `edit` as the song's actions: its regions, items, automation, tempo and
/// markers moved, and its typed chart set to match. One step.
///
/// # Errors
///
/// [`SongEditError`]: no chart, no such section, or the structure's own
/// refusal (a section shrunk to nothing, moved before itself).
pub fn edit(project: &ProjectState, edit: &SongEdit) -> Result<Done, SongEditError> {
    let chart = open(project).ok_or(SongEditError::NoChart)?;
    let mut fresh = ids(project, &chart);
    let mut song = project.clone();
    let mut actions = Vec::new();
    let mut needs_a_look = Vec::new();
    let mut moved =
        |edit: StructureEdit, song: &mut ProjectState, fresh: &mut dyn FnMut() -> u64| -> Result<Option<MarkId>, SongEditError> {
            let planned = song_structure::plan(song, &edit, fresh).map_err(|why| SongEditError::Structure(why.to_string()))?;
            *song = song
                .apply_all(&planned.actions)
                .map_err(|why| SongEditError::Structure(why.to_string()))?;
            actions.extend(planned.actions);
            needs_a_look.extend(planned.needs_a_look);
            Ok(planned.region)
        };
    let chart_edit =
        |chart: &ChartDocument, action: ChartDocumentAction| chart.apply(&action).map_err(|why| SongEditError::Chart(why.to_string()));
    let typed = match edit {
        SongEdit::Duplicate { region } => {
            let section = section_of(&chart, *region)?;
            let bars = u32::try_from(chart.bars_of(section).len()).unwrap_or(u32::MAX);
            let name = project
                .marks
                .regions()
                .iter()
                .find(|r| r.id == *region)
                .map(|r| r.name.clone())
                .unwrap_or_default();
            let regions = section_regions(&project.marks);
            let next = regions
                .iter()
                .position(|r| r.id == *region)
                .and_then(|at| regions.get(at + 1))
                .map(|r| r.id);
            let new_region = moved(StructureEdit::Insert { before: next, name, bars }, &mut song, &mut fresh)?
                .ok_or(SongEditError::Structure("no region was made".into()))?;
            let id = SectionId(fresh());
            let copy = Section {
                id,
                region: new_region,
                note: section.note.clone(),
                key: None,
                bars: vec![Bar {
                    id: BarId(fresh()),
                    events: vec![],
                    meter: None,
                    before: vec![],
                }],
                link: None,
                after: vec![],
            };
            let added = chart_edit(
                &chart,
                ChartDocumentAction::AddSection {
                    after: Some(section.id),
                    section: copy,
                },
            )?;
            chart_edit(
                &added,
                ChartDocumentAction::LinkSection {
                    section: id,
                    to: section.id,
                    content: ContentId(fresh()),
                },
            )?
        }
        SongEdit::Remove { region } => {
            let section = section_of(&chart, *region)?.id;
            moved(StructureEdit::Remove { region: *region }, &mut song, &mut fresh)?;
            chart_edit(&chart, ChartDocumentAction::RemoveSection { section })?
        }
        SongEdit::Move { region, before } => {
            let section = section_of(&chart, *region)?.id;
            let before_section = before.map(|before| section_of(&chart, before).map(|s| s.id)).transpose()?;
            moved(
                StructureEdit::Move {
                    region: *region,
                    before: *before,
                },
                &mut song,
                &mut fresh,
            )?;
            chart_edit(
                &chart,
                ChartDocumentAction::MoveSection {
                    section,
                    before: before_section,
                },
            )?
        }
        SongEdit::Resize { region, at, bars } => {
            let section = section_of(&chart, *region)?;
            // Every section that is these bars: each region resized the same.
            let sharing: Vec<MarkId> = match &section.link {
                Some(link) => chart
                    .sections
                    .iter()
                    .filter(|s| s.link.as_ref().is_some_and(|l| l.content == link.content))
                    .map(|s| s.region)
                    .collect(),
                None => vec![*region],
            };
            for shared in &sharing {
                moved(
                    StructureEdit::Resize {
                        region: *shared,
                        at: Some(*at),
                        bars: *bars,
                    },
                    &mut song,
                    &mut fresh,
                )?;
            }
            let mut typed = chart.clone();
            let held = chart.bars_of(section);
            if *bars > 0 {
                let after = (*at as usize).checked_sub(1).and_then(|k| held.get(k)).map(|bar| bar.id);
                // Each new bar after the one before it: in order at `at`.
                let mut after = after;
                for _ in 0..*bars {
                    // Empty until a chord is written on it: a bar of rest.
                    let bar = Bar {
                        id: BarId(fresh()),
                        events: vec![chart_document::Event::Rest {
                            length: chart_document::Length::default(),
                        }],
                        meter: None,
                        before: vec![],
                    };
                    let id = bar.id;
                    typed = chart_edit(
                        &typed,
                        ChartDocumentAction::AddBar {
                            section: section.id,
                            after,
                            bar,
                        },
                    )?;
                    after = Some(id);
                }
            } else {
                for bar in held.iter().skip(*at as usize).take(bars.unsigned_abs() as usize) {
                    typed = chart_edit(&typed, ChartDocumentAction::RemoveBar { bar: bar.id })?;
                }
            }
            typed
        }
        SongEdit::Unlink { region } => {
            let section = section_of(&chart, *region)?.id;
            chart_edit(
                &chart,
                ChartDocumentAction::Unlink {
                    section,
                    first_id: fresh() + 1,
                },
            )?
        }
    };
    let set = ProjectAction::SongChart(SongChartAction::SetDocument { document: typed });
    let song = song.apply(&set).map_err(|why| SongEditError::Structure(why.to_string()))?;
    actions.push(set);
    Ok(Done {
        actions,
        needs_a_look,
        song,
    })
}
