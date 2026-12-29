//! The line that says which recorded parts play late: somebody plays live
//! through the same rig and can't be heard past the mix, so the part gives
//! way to them. Without the line the song only sounds out of time.

use dioxus::prelude::*;
use project::ProjectState;

use crate::{listed_line::ListedLine, screen::Screen};

/// A part that plays late, as the list has it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LatePart {
    /// Where the rig is, as a person names it.
    pub on: String,
    pub ms: f64,
    pub why: String,
}

/// The parts the engine says are late, by the song's names, at `rate` Hz.
#[must_use]
pub fn of_the_song(project: &ProjectState, late: &[studio_engine::PartLate], rate: u32) -> Vec<LatePart> {
    late.iter()
        .map(|part| LatePart {
            on: crate::effects_not_running::place(project, part.on),
            ms: f64::from(part.frames) * 1_000.0 / f64::from(rate.max(1)),
            why: part.why.clone(),
        })
        .collect()
}

/// What the line says; none when every part is in time.
#[must_use]
pub fn says(parts: &[LatePart]) -> Option<String> {
    match parts {
        [] => None,
        [one] => Some(format!(
            "{}: the recorded part plays {:.1} ms late while you play live",
            one.on, one.ms
        )),
        more => Some(format!("{} recorded parts play late while you play live", more.len())),
    }
}

/// A part's row in the list, with the way out of it.
#[must_use]
pub fn row(part: &LatePart) -> String {
    format!(
        "{} · {:.1} ms late · disarm the track to hear it in time · {}",
        part.on, part.ms, part.why
    )
}

#[component]
pub(crate) fn LatePartsHere() -> Element {
    let screen: Screen = use_context();
    let parts = screen.status.late_parts.read();
    rsx! {
        ListedLine { name: "late-parts", says: says(&parts), rows: parts.iter().map(row).collect::<Vec<_>>() }
    }
}
