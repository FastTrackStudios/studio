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
            // spelling kept); none, the chart's own.
            let name = match (region, &own) {
                (Some(region), Some(own)) if plain(&region.name) == plain(own) || kind(&region.name) == kind(own) => Some(own.clone()),
                (Some(region), _) => Some(heading(&region.name)),
                (None, own) => own.clone(),
            };
            (section.region, name)
        })
        .collect();
    // The writer names a section by its region: an unbound one is named by
    // its place, through a region id of its own for the writing.
    let mut unbound = document.clone();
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
    let mut actions = chart_editing::edit(project, &title, action, &mut fresh)?;
    let after = project
        .apply_all(&actions)
        .map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
    let text = chart_editing::chart_text(&after, &title).ok_or(ChartRefusal::NoChart)?;
    let previous = open(project).unwrap_or_default();
    let read = chart_document_text::reread(&text, &previous, &mut fresh).map_err(ChartRefusal::does_not_read)?;
    let document = bound(read.document, &read.names, &after.marks);
    if after.chart.document.as_ref() != Some(&document) {
        actions.push(ProjectAction::SongChart(SongChartAction::SetDocument { document }));
    }
    Ok(actions)
}
