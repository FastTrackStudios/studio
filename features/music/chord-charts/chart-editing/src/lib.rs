//! The song's chart read as a page and edited, with the chart item's
//! notated MIDI the one truth.
//!
//! - **Its text** ([`chart_text`]): the chart item's MIDI read back
//!   (`chart_midi::read`), else the song's written chart, else the chart
//!   generated from its sections; always in the one form `chart_midi`
//!   writes (one bar a line), so every edit finds a bar by its line.
//! - **Its page** ([`page`]): the sections, bars and chord lines the chart
//!   view draws, each bar timed on the song's tempo map.
//! - **An edit** ([`edit`]): the page's rule first (`chart`), the text
//!   changed ([`edit_text`]), then laid over the song as `chart_apply` lays
//!   any chart (its sections, bars and keys follow), the chart item's MIDI
//!   written again in place (a change of its data, so two people's edits
//!   to different bars meet note by note), and any written chart cleared:
//!   from the first edit on, the MIDI is the chart. One step.
//!
//! The chord band in the arrangement, the chart view and a named action
//! all come here, so an edit is the same edit wherever it's made.

mod bars;
mod chords_copied;
mod clef;
mod leave_out;
mod lines;
mod marks;
mod page;
mod part;
mod pickup;
mod snippet;
mod spelled;
mod syllables;
mod text;
mod transpose;

pub use bars::{bars_put, section_again};
pub use chords_copied::{Chords, chords_in, chords_over};
pub use clef::section_clef;
pub use leave_out::leaving_out;
pub use lines::{Header, header_of, retitled, setting_of};
pub use marks::bar_marks;
pub use page::{opening_of, page_of};
pub use part::{Part, part_of};
pub use snippet::{bars_text, snippet_of};
pub use spelled::{Spelled, spelled};
pub use text::{articulations_at, edit_text, long_rest_at, reads, rests_over};
pub use transpose::{in_key, key_at, transpose};

use chart::{ChartAction, ChartPage, ChartRefusal};
use item::{Item, ItemAction, ItemId};
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;

/// The song's chart item: its MIDI is the chart.
pub fn chart_item(project: &ProjectState) -> Option<&Item> {
    project
        .items
        .all()
        .iter()
        .find(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart))
}

/// The whole chart drawn on its folder (#1139): the one chart-part item
/// on the track the chart item's track is in.
fn folder_view(project: &ProjectState) -> Option<&Item> {
    let folder = project.tracks.get(chart_item(project)?.track)?.parent?;
    let mut views = project
        .items
        .on(folder)
        .filter(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::ChartPart));
    match (views.next(), views.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// The chart's text as edits see it: the chart item's MIDI read back, else
/// the song's written chart, else the one generated from its sections, in
/// `chart_midi`'s one-bar-a-line form. None when none of them reads.
pub fn chart_text(project: &ProjectState, title: &str) -> Option<String> {
    if let Some(text) = chart_item(project)
        .and_then(midi_item::MidiItem::of)
        .and_then(|content| chart_midi::read(&content).ok())
    {
        return Some(text);
    }
    let regions = project.marks.regions();
    let song = chart_reader::Song {
        title,
        regions,
        tempo: &project.tempo,
        key: project.key.key(),
        notes: &[],
    };
    let shown = chart_reader::shown_marked(&project.chart, &song, project.marks.markers());
    match shown.summary.source {
        // A song with no chords written: its structure chart as generated
        // (one bar a line already; its silent bars and cues don't come back
        // through the chart's MIDI the same), never no chart at all.
        song_chart::ChartSource::Generated if shown.summary.sections.is_empty() => None,
        song_chart::ChartSource::Generated => canonical(&shown.summary.text).or(Some(shown.summary.text)),
        _ => canonical(&shown.summary.text),
    }
}

/// The chart as its author wrote it, for the text mode: the `.kf` the
/// chart item keeps beside its MIDI (`midi_conventions::chart::SOURCE`,
/// written whenever a text is laid) when it still says what the MIDI says
/// (the same `chart_midi::shape`), else [`chart_text`]. So what was typed
/// comes back as typed (its lines, comments, `x2` and `%`) until the chart
/// is changed some other way; then it is the MIDI's text again, one bar a
/// line (#946 patches the source in place instead).
///
/// OWNER #946 Q1 (store the text's form with the chart item, checked
/// against the MIDI): built on the recommendation, yes. If the answer is
/// no, this is `chart_text` and the text mode shows the MIDI's text only.
pub fn chart_source(project: &ProjectState, title: &str) -> Option<String> {
    let midi = chart_text(project, title)?;
    let stored = chart_item(project).and_then(|item| match item.data.get(midi_conventions::chart::SOURCE) {
        Some(item::KindValue::Text(text)) => Some(text.clone()),
        _ => None,
    });
    let same = |a: &str, b: &str| {
        let shape = |text: &str| {
            keyflow_lang::text::chart::read_chart(text)
                .ok()
                .map(|chart| chart_midi::shape::shape(&chart))
        };
        matches!((shape(a), shape(b)), (Some(a), Some(b)) if a == b)
    };
    Some(stored.filter(|stored| same(stored, &midi)).unwrap_or(midi))
}

/// `text` as `chart_midi` writes it back: what it holds, one bar a line.
fn canonical(text: &str) -> Option<String> {
    let chart = keyflow_lang::text::chart::read_chart(text).ok()?;
    let layout = chart_apply::layout(text).ok()?;
    chart_midi::read(&chart_midi::write(&chart, &layout.bars)).ok()
}

/// The page the song's chart draws. An empty page when it has none.
pub fn page(project: &ProjectState, title: &str) -> ChartPage {
    chart_text(project, title)
        .and_then(|text| page_of(&text, &project.tempo, title).ok())
        .unwrap_or_default()
}

/// `action` done to the song's chart, as the project's actions: one step.
/// `fresh` gives ids for what laying it over the song adds (a section's
/// region, the chart's track and item when the song has none yet).
///
/// # Errors
///
/// [`ChartRefusal`]: the chart's rule, or a text the edit can't make.
pub fn edit(
    project: &ProjectState,
    title: &str,
    action: &ChartAction,
    fresh: &mut dyn FnMut() -> u64,
) -> Result<Vec<ProjectAction>, ChartRefusal> {
    // A whole text: read, then laid over the song as any chart is. A song
    // with no chart gets one.
    if let ChartAction::SetChartText { text } = action {
        text::reads(text)?;
        let applied =
            chart_apply::apply_on_its_tempo(text, title, project, fresh).map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
        return Ok(in_place(project, applied.actions, Relays::of(action)));
    }
    let text = chart_text(project, title).ok_or(ChartRefusal::NoChart)?;
    let page = page_of(&text, &project.tempo, title).map_err(ChartRefusal::does_not_read)?;
    page.check(action)?;
    let edited = edit_text(&text, action)?;
    let applied =
        chart_apply::apply_on_its_tempo(&edited, title, project, fresh).map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
    Ok(in_place(project, applied.actions, Relays::of(action)))
}

/// A chart for a song that has none, from `text`: its chart item (and the
/// track it's on), nothing else of the song changed. One step.
///
/// # Errors
///
/// [`ChartRefusal::DoesNotRead`]: the text isn't a chart.
pub fn begin(project: &ProjectState, title: &str, text: &str, fresh: &mut dyn FnMut() -> u64) -> Result<Vec<ProjectAction>, ChartRefusal> {
    let applied =
        chart_apply::apply_on_its_tempo(text, title, project, fresh).map_err(|why| ChartRefusal::does_not_read(why.to_string()))?;
    Ok(in_place(project, applied.actions, Relays::default()))
}

/// What of the song an edit lays again besides the chart item: its
/// sections when bars or sections changed, its key when a key did. Never
/// its tempo map: no chart edit changes a tempo, and a song's own map
/// (its tempo points, its meters) stays as it is.
#[derive(Debug, Clone, Copy, Default)]
struct Relays {
    sections: bool,
    key: bool,
}

impl Relays {
    fn of(action: &ChartAction) -> Relays {
        match action {
            ChartAction::AddBar { .. }
            | ChartAction::RemoveBar { .. }
            | ChartAction::SetPickup { .. }
            | ChartAction::InsertBars { .. }
            | ChartAction::RemoveBars { .. }
            | ChartAction::NameSection { .. }
            | ChartAction::MoveSection { .. } => Relays { sections: true, key: true },
            ChartAction::SetKey { .. } => Relays {
                sections: false,
                key: true,
            },
            ChartAction::TransposeChart { .. } | ChartAction::TransposeChartTo { .. } => Relays {
                sections: false,
                key: true,
            },
            // A whole new text may change anything its bars and keys say.
            ChartAction::SetChartText { .. } => Relays { sections: true, key: true },
            // Bars written past the end are new bars.
            ChartAction::WriteBars { .. } => Relays { sections: true, key: true },
            ChartAction::AddSection { .. } => Relays { sections: true, key: true },
            ChartAction::SetChord { .. }
            | ChartAction::SetRest { .. }
            | ChartAction::CarryOver { .. }
            | ChartAction::SetPush { .. }
            | ChartAction::SetLyric { .. }
            | ChartAction::SetSyllables { .. }
            | ChartAction::SetBarMark { .. }
            | ChartAction::SetCue { .. }
            | ChartAction::SetArticulation { .. }
            | ChartAction::SetHeader { .. } => Relays::default(),
        }
    }
}

/// What a song with no title of its own is called on its chart.
pub const UNTITLED: &str = "Song";

/// [`edit`] with ids counted on from the highest the project has (a track,
/// an item, a marker or region) and the song called what its chart says
/// (else [`UNTITLED`]): what every front end does.
///
/// # Errors
///
/// As [`edit`].
pub fn edit_song(project: &ProjectState, action: &ChartAction) -> Result<Vec<ProjectAction>, ChartRefusal> {
    let tracks = project.tracks.all().iter().map(|track| track.id.0);
    let items = project.items.all().iter().map(|item| item.id.0);
    let marks = project
        .marks
        .markers()
        .iter()
        .map(|mark| mark.id.0)
        .chain(project.marks.regions().iter().map(|region| region.id.0));
    let mut next = tracks.chain(items).chain(marks).max().unwrap_or(0);
    edit(project, UNTITLED, action, &mut || {
        next += 1;
        next
    })
}

/// `actions` (what `chart_apply` lays) with the chart kept as MIDI only:
/// its written text not set (and cleared if the song has one), the chart
/// item written again in place of being removed and added, and of the rest
/// only what `relays` says.
fn in_place(project: &ProjectState, actions: Vec<ProjectAction>, relays: Relays) -> Vec<ProjectAction> {
    let old = chart_item(project);
    let old_view = folder_view(project);
    let is_old = |id: ItemId| old.is_some_and(|item| item.id == id) || old_view.is_some_and(|item| item.id == id);
    let mut out = Vec::new();
    for action in actions {
        match action {
            ProjectAction::SongChart(_) | ProjectAction::Tempo(_) => {}
            // Its sections' own levels go only with them.
            ProjectAction::Marker(_) | ProjectAction::Automation(_) if !relays.sections => {}
            ProjectAction::SongKey(_) if !relays.key => {}
            ProjectAction::Item(ItemAction::RemoveItem { id }) if is_old(id) => {}
            ProjectAction::Item(ItemAction::AddItem { item })
                if midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart) =>
            {
                write_again(old, item, &mut out);
            }
            ProjectAction::Item(ItemAction::AddItem { item })
                if old_view.is_some_and(|view| view.track == item.track)
                    && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::ChartPart) =>
            {
                write_again(old_view, item, &mut out);
            }
            other => out.push(other),
        }
    }
    if project.chart.text.is_some() {
        out.push(ProjectAction::SongChart(SongChartAction::ClearChart));
    }
    out
}

/// `item` written over `old` (its data, then its span if that moved), or
/// added when there is no `old`.
fn write_again(old: Option<&Item>, item: Item, out: &mut Vec<ProjectAction>) {
    let Some(old) = old else {
        out.push(ProjectAction::Item(ItemAction::AddItem { item }));
        return;
    };
    let moved = (old.position - item.position).abs() > 1e-9;
    let resized = (old.length - item.length).abs() > 1e-9;
    out.push(ProjectAction::Item(ItemAction::SetItemData {
        id: old.id,
        data: item.data,
    }));
    // Moved whole, never trimmed to where it starts: what's written on it is
    // counted from its start, and there is nothing before that to bring in.
    if moved {
        out.push(ProjectAction::Item(ItemAction::MoveItem {
            id: old.id,
            track: old.track,
            position: item.position,
        }));
    }
    // One whose start was cut plays from its data's start again.
    if old.offset.abs() > 1e-9 {
        out.push(ProjectAction::Item(ItemAction::SetItemOffset { id: old.id, offset: 0.0 }));
    }
    if resized {
        out.push(ProjectAction::Item(ItemAction::TrimItem {
            id: old.id,
            start: item.position,
            end: item.position + item.length,
        }));
    }
}

#[cfg(test)]
mod tests;
