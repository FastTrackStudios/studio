//! The chart the song shows, and where it is in it.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s chart actions (its arms, as they were).
    pub(crate) fn run_chart(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The chart the song shows (its own, or generated from its
            // sections and tempo map), and where it is now or at `at`.
            Action::Read(ReadAction::GetChart) => Ok(answer(serde_json::to_value(self.chart().summary))),
            Action::Read(ReadAction::GetChartAt { at }) => {
                let at = at.unwrap_or_else(|| self.playhead());
                Ok(answer(serde_json::to_value(self.chart().at(at))))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The chart the song shows: its own, or, when it has none that reads,
    /// the one its chart item's MIDI holds, or failing that the one generated from its sections, tempo map and key, its bars
    /// holding the chords its MIDI sounds (`heard`).
    pub fn chart(&self) -> chart_reader::Read {
        let span = tracing::debug_span!(
            "engine.chart",
            chart.notes_heard = tracing::field::Empty,
            chart.from_item = tracing::field::Empty
        );
        let _entered = span.enter();
        let state = self.project.state();
        let notes = heard::heard(&state);
        span.record("chart.notes_heard", notes.len());
        let title = self.song_title();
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
}
