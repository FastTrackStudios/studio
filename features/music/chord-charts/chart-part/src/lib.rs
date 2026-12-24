//! The song's chord chart as a part of the engine ([`engine_part::Part`]):
//! the chart the song shows and where it is in it (`read.get_chart`,
//! `read.get_chart_at`), and a chart edit as the document steps it is
//! (`chart.*`: its chart item's MIDI written again, the song laid out by
//! the chart). Moved out of `studio-engine`'s `parts/chart.rs` as it was;
//! registered by the assemblies of the apps that show charts, so an app
//! without it links none of the chart code.

use actions::read::ReadAction;
use actions::{Action, Refusal};
use engine_part::{CHART, Core, Part, PartName};
use project::{ProjectAction, ProjectState};

/// The chart part.
pub struct ChartPart;

impl Part for ChartPart {
    fn name(&self) -> PartName {
        CHART
    }

    fn run(&self, core: &dyn Core, action: &Action) -> Result<Option<serde_json::Value>, Refusal> {
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The chart the song shows (its own, or generated from its
            // sections and tempo map), and where it is now or at `at`.
            Action::Read(ReadAction::GetChart) => Ok(answer(serde_json::to_value(chart(core).summary))),
            Action::Read(ReadAction::GetChartAt { at }) => {
                let at = at.unwrap_or_else(|| core.playhead());
                Ok(answer(serde_json::to_value(chart(core).at(at))))
            }
            other => Err(engine_part::not_in_this_app(other, "the core")),
        }
    }

    fn document_actions(&self, state: &ProjectState, action: &Action) -> Result<Vec<ProjectAction>, Refusal> {
        match action {
            // A chart edit is its chart item's MIDI written again, the song
            // laid out by the chart.
            Action::Chart(edit) => Ok(chart_editing::edit_song(state, edit)?),
            other => Err(engine_part::not_in_this_app(other, "the core")),
        }
    }
}

/// The chart the song shows: its own, or, when it has none that reads,
/// the one its chart item's MIDI holds, or failing that the one generated
/// from its sections, tempo map and key, its bars holding the chords its
/// MIDI sounds (`chart_heard`).
#[must_use]
pub fn chart(core: &dyn Core) -> chart_reader::Read {
    let span = tracing::debug_span!(
        "engine.chart",
        chart.notes_heard = tracing::field::Empty,
        chart.from_item = tracing::field::Empty
    );
    let _entered = span.enter();
    let state = core.state();
    let notes = chart_heard::heard(&state);
    span.record("chart.notes_heard", notes.len());
    let title = core.song_title();
    let chart_item = state
        .items
        .all()
        .iter()
        .find(|item| midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart))
        .and_then(midi_item::MidiItem::of);
    span.record("chart.from_item", chart_item.is_some());
    chart_reader::shown_with(
        &state.chart,
        &chart_reader::Song {
            title: &title,
            regions: state.marks.regions(),
            tempo: &state.tempo,
            key: state.key.key(),
            notes: &notes,
        },
        chart_item.as_ref(),
    )
}
