//! A song's chart opened from its session and edited there, as typed data
//! (`chart-document`): what Keyflow and Session's chart both do.
//!
//! - [`open`]: the song's typed chart; a song charted before it was typed
//!   is read from its chart (the chart item, or the written text) with its
//!   sections bound to the song's section regions, in order.
//! - [`edit`]: an edit on the page (`chart::ChartAction`) as the song's own
//!   actions, one step: laid over the song as every chart edit is
//!   (`chart_editing`; its regions changed in place, their ids kept), then
//!   the typed chart read again with its ids kept and set.
//! - [`text_of`]: the chart as Keyflow text, each section headed with its
//!   region's name (`VS 1` is headed `VS`; a name of its own `[Tag]`).
//!
//! The section's name is never stored in the chart: it's the region's.

use chart::{ChartAction, ChartRefusal};
use chart_document::ChartDocument;
use marker::{MarkId, Marks, Region};
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;

pub mod structure;

#[cfg(test)]
mod tests;

/// The section kinds a Keyflow header names (`VS 8`).
const KINDS: [&str; 12] = ["IN", "INTRO", "VS", "PRE", "CH", "BR", "INST", "SOLO", "INT", "OUT", "OUTRO", "TAG"];

/// The song's title as its chart names it.
fn title(project: &ProjectState) -> String {
    project
        .chart
        .document
        .as_ref()
        .map(|document| document.header.title.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| chart_editing::UNTITLED.to_owned())
}

/// The song's section regions, in time order.
fn section_regions(marks: &Marks) -> Vec<&Region> {
    let mut regions: Vec<&Region> = marks
        .regions()
        .iter()
        .filter(|region| region.lane == Some(chart_apply::SECTIONS_LANE))
        .collect();
    regions.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
    regions
}

/// How a section whose region is called `name` is headed in Keyflow text.
#[must_use]
pub fn heading(name: &str) -> String {
    let word = name.split_whitespace().next().unwrap_or_default();
    if KINDS.contains(&word.to_uppercase().as_str()) {
        word.to_owned()
    } else {
        // What a header can hold: brackets, parentheses and commas mean
        // something there.
        let kept: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '&' | '.'))
            .collect();
        format!("[{}]", kept.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

/// The chart as Keyflow text, each section headed with its region's name;
/// one the song has no region for, with the name its chart gave it.
#[must_use]
pub fn text_of(project: &ProjectState, document: &ChartDocument) -> String {
    let regions = project.marks.regions();
    let written = chart_editing::chart_text(project, chart_editing::UNTITLED)
        .and_then(|text| chart_document_text::read(&text, &mut || 0).ok())
        .map(|read| read.names)
        .unwrap_or_default();
    let names: Vec<(MarkId, Option<String>)> = document
        .sections
        .iter()
        .enumerate()
        .map(|(n, section)| {
            let region = regions.iter().find(|region| region.id == section.region && section.region.0 != 0);
            let own = written.get(n).cloned();
            // The region's name, unless the chart names it alike (its
            // spelling kept); none, the chart's own. A built-in kind is
            // headed bare (`CH`, not `CH 1B`): Keyflow numbers and letters
            // those itself, and a numbered header can't recall (`= CH`).
            let name = match (region, &own) {
                (Some(region), Some(own)) if plain(&region.name) == plain(own) || kind(&region.name) == kind(own) => Some(heading(own)),
                (Some(region), _) => Some(heading(&region.name)),
                (None, own) => own.clone(),
            };
            (section.region, name)
        })
        .collect();
    // The writer names a section by its region: an unbound one is named by
    // its place, through a region id of its own for the writing.
    let mut unbound = document.clone();
    // The song's tempo is the song's: the chart's header says what it plays
    // at (Session's tempo changed, the chart's follows).
    if unbound.header.tempo.is_some() {
        let opening = project
            .tempo
            .points()
            .first()
            .filter(|point| point.at <= 0.0)
            .map_or(project.tempo.bpm, |point| point.bpm);
        unbound.header.tempo = Some(opening);
    }
    let mut named: Vec<(MarkId, Option<String>)> = Vec::new();
    for (n, (section, (region, name))) in unbound.sections.iter_mut().zip(names).enumerate() {
        let id = if region.0 == 0 { MarkId(u64::MAX - n as u64) } else { region };
        section.region = id;
        named.push((id, name));
    }
    chart_document_text::write(&unbound, &|id: MarkId| {
        named.iter().find(|(had, _)| *had == id).and_then(|(_, name)| name.clone())
    })
}

/// A number past every id the song and its chart have.
/// `action` on a bar of a linked section (not its content's home) as that
/// occurrence's override: the edit made on a copy where the section's bars
/// are its own, and the bar it gives set over the content's. None when the
/// action isn't on such a bar.
fn in_a_linked_section(
    project: &ProjectState,
    document: &ChartDocument,
    action: &ChartAction,
    fresh: &mut dyn FnMut() -> u64,
) -> Option<Result<ChartDocument, ChartRefusal>> {
    use chart_document::ChartDocumentAction as Typed;
    let page_bar = match action {
        ChartAction::SetChord { bar, .. }
        | ChartAction::SetRest { bar, .. }
        | ChartAction::CarryOver { bar, .. }
        | ChartAction::SetPush { bar, .. }
        | ChartAction::SetLyric { bar, .. }
        | ChartAction::SetBarMark { bar, .. }
        | ChartAction::SetCue { bar, .. }
        | ChartAction::SetArticulation { bar, .. } => *bar,
        ChartAction::SetSyllables { syllables, .. } => {
            let bar = syllables.first()?.bar;
            // Over several bars: `along_linked_sections`.
            syllables.iter().all(|syllable| syllable.bar == bar).then_some(bar)?
        }
        ChartAction::AddSection { .. } | ChartAction::SetHeader { .. } => return None,
        ChartAction::AddBar { .. }
        | ChartAction::RemoveBar { .. }
        | ChartAction::NameSection { .. }
        | ChartAction::MoveSection { .. }
        | ChartAction::SetKey { .. }
        | ChartAction::WriteBars { .. }
        | ChartAction::SetChartText { .. } => return None,
    };
    let (index, at) = place(document, page_bar)?;
    let section = &document.sections[index];
    let link = section.link.as_ref()?;
    if document.home_of(link.content) == Some(section.id) {
        return None;
    }
    let refused = |why: String| ChartRefusal::CannotEdit { bar: page_bar, why };
    Some((|| {
        let apart = document
            .apply(&Typed::Unlink {
                section: section.id,
                first_id: document.largest_id() + 1,
            })
            .map_err(|why| refused(why.to_string()))?;
        let edited = chart_editing::edit_text(&text_of(project, &apart), action)?;
        let read = chart_document_text::reread(&edited, &apart, fresh).map_err(ChartRefusal::does_not_read)?;
        let bar = read
            .document
            .sections
            .get(index)
            .and_then(|own| read.document.bars_of(own).get(at).cloned())
            .ok_or_else(|| refused("the edit changed the section's bars".to_owned()))?;
        document
            .apply(&Typed::SetOverride {
                section: section.id,
                bar: at,
                with: Some(bar),
            })
            .map_err(|why| refused(why.to_string()))
    })())
}

/// Syllables over several bars, one of them at least in a linked section:
/// each written in its turn, on its section or as its override. None when
/// the action isn't that.
fn along_linked_sections(
    project: &ProjectState,
    document: &ChartDocument,
    action: &ChartAction,
    fresh: &mut dyn FnMut() -> u64,
) -> Option<Result<ChartDocument, ChartRefusal>> {
    let ChartAction::SetSyllables { verse, syllables } = action else {
        return None;
    };
    let linked = |bar: u32| {
        place(document, bar).is_some_and(|(index, _)| {
            let section = &document.sections[index];
            section
                .link
                .as_ref()
                .is_some_and(|link| document.home_of(link.content) != Some(section.id))
        })
    };
    syllables.iter().any(|syllable| linked(syllable.bar)).then_some(())?;
    Some(syllables.iter().try_fold(document.clone(), |document, syllable| {
        let one = ChartAction::SetSyllables {
            verse: *verse,
            syllables: vec![syllable.clone()],
        };
        if let Some(overridden) = in_a_linked_section(project, &document, &one, fresh) {
            return overridden;
        }
        let edited = chart_editing::edit_text(&text_of(project, &document), &one)?;
        let read = chart_document_text::reread(&edited, &document, fresh).map_err(ChartRefusal::does_not_read)?;
        Ok(bound(read.document, &read.names, &project.marks))
    }))
}

/// Page bar `bar` (from 1) as its section's index and its place in it
/// (from 0).
fn place(document: &ChartDocument, bar: u32) -> Option<(usize, usize)> {
    let mut left = usize::try_from(bar.checked_sub(1)?).ok()?;
    for (index, section) in document.sections.iter().enumerate() {
        let count = document.bars_of(section).len();
        if left < count {
            return Some((index, left));
        }
        left -= count;
    }
    None
}

fn next_id(project: &ProjectState) -> impl FnMut() -> u64 {
    let tracks = project.tracks.all().iter().map(|track| track.id.0);
    let items = project.items.all().iter().map(|item| item.id.0);
    let marks = project
        .marks
        .markers()
        .iter()
        .map(|mark| mark.id.0)
        .chain(project.marks.regions().iter().map(|region| region.id.0));
    let chart = project.chart.document.as_ref().map_or(0, ChartDocument::largest_id);
    let mut next = tracks.chain(items).chain(marks).max().unwrap_or(0).max(chart);
    move || {
        next += 1;
        next
    }
}

/// A name as it's matched: its letters and digits, lowercase.
fn plain(name: &str) -> String {
    name.trim_matches(|c| c == '[' || c == ']')
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect()
}

/// A name's kind: its first word, plain (`VS 1` and `VS` are both `vs`).
fn kind(name: &str) -> String {
    plain(
        name.trim_matches(|c| c == '[' || c == ']')
            .split_whitespace()
            .next()
            .unwrap_or_default(),
    )
}

/// The sections `read` (named `names`) bound to the song's section
/// regions: the region of the same name first, else the next of the same
/// kind (the second `VS` the region `VS 2`). A section with neither (the
/// song has no region for it) is left unbound: `MarkId(0)`.
fn bound(mut document: ChartDocument, names: &[String], marks: &Marks) -> ChartDocument {
    let regions = section_regions(marks);
    let mut taken = vec![false; regions.len()];
    for (n, section) in document.sections.iter_mut().enumerate() {
        let name = names.get(n).map_or("", String::as_str);
        let same = regions
            .iter()
            .enumerate()
            .position(|(r, region)| !taken[r] && plain(&region.name) == plain(name));
        let next_of_kind = || {
            regions
                .iter()
                .enumerate()
                .position(|(r, region)| !taken[r] && kind(&region.name) == kind(name))
        };
        let found = same.or_else(next_of_kind);
        if let Some(r) = found {
            taken[r] = true;
        }
        section.region = found.map_or(MarkId(0), |r| regions[r].id);
    }
    document
}

/// The song's chart as typed data: its own, else read from its chart with
/// its sections bound to the song's regions. None: it has no chart.
#[must_use]
pub fn open(project: &ProjectState) -> Option<ChartDocument> {
    if let Some(document) = &project.chart.document {
        return Some(document.clone());
    }
    let text = chart_editing::chart_text(project, chart_editing::UNTITLED)?;
    let read = chart_document_text::read(&text, &mut next_id(project)).ok()?;
    Some(bound(read.document, &read.names, &project.marks))
}

/// `action` done to the song's chart, as the song's own actions (one
/// step): the chart laid over the song as every chart edit is, then its
/// typed form read again (its ids kept) and set.
///
/// # Errors
///
/// [`ChartRefusal`]: the chart's rule, or a text the edit can't make.
pub fn edit(project: &ProjectState, action: &ChartAction) -> Result<Vec<ProjectAction>, ChartRefusal> {
    let title = title(project);
    let mut fresh = next_id(project);
    let previous = open(project);
    // A typed chart is the truth: the edit is made on its text (a structure
    // change moves the chart's item whole, so the item's own text can be
    // behind it), and that text laid over the song.
    let typed = previous.as_ref().map(|document| text_of(project, document));
    if let Some(document) = &previous
        && let Some(overridden) = in_a_linked_section(project, document, action, &mut fresh)
            .or_else(|| along_linked_sections(project, document, action, &mut fresh))
    {
        let document = overridden?;
        let text = text_of(project, &document);
        let mut actions = chart_editing::edit(project, &title, &ChartAction::SetChartText { text }, &mut fresh)?;
        actions.push(ProjectAction::SongChart(SongChartAction::SetDocument { document }));
        return Ok(actions);
    }
    // The text the typed chart is read again from: the one edited (its
    // links and overrides as written), never the item's, which plays every
    // linked section out.
    let (mut actions, text) = match (typed, action) {
        (Some(text), edit) if !matches!(edit, ChartAction::SetChartText { .. }) => {
            let edited = chart_editing::edit_text(&text, action)?;
            let actions = chart_editing::edit(project, &title, &ChartAction::SetChartText { text: edited.clone() }, &mut fresh)?;
            (actions, Some(edited))
        }
        (_, ChartAction::SetChartText { text }) => (chart_editing::edit(project, &title, action, &mut fresh)?, Some(text.clone())),
        _ => (chart_editing::edit(project, &title, action, &mut fresh)?, None),
    };
    let after = project
        .apply_all(&actions)
        .map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
    let text = match text {
        Some(text) => text,
        None => chart_editing::chart_text(&after, &title).ok_or(ChartRefusal::NoChart)?,
    };
    let previous = previous.unwrap_or_default();
    let read = chart_document_text::reread(&text, &previous, &mut fresh).map_err(ChartRefusal::does_not_read)?;
    let document = bound(read.document, &read.names, &after.marks);
    if after.chart.document.as_ref() != Some(&document) {
        actions.push(ProjectAction::SongChart(SongChartAction::SetDocument { document }));
    }
    Ok(actions)
}
