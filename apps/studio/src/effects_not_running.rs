//! The line that says which of a song's effects aren't running: a plug-in
//! this computer doesn't have, or one that wouldn't start. Its sound passes
//! through untouched, so without the line a mix only sounds wrong.

use dioxus::prelude::*;
use effect_chains::Owner;
use project::ProjectState;

use crate::{listed_line::ListedLine, screen::Screen};

/// An effect that isn't running, wherever the song uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRunning {
    pub name: String,
    pub why: String,
    /// The tracks (or items, or the master) it's on, in the song's order,
    /// each as often as it holds one.
    pub on: Vec<String>,
}

/// The effects of the engine's `slots` (each with why it isn't running), as
/// the song has them: one of each, those bypassed left out (they'd be as
/// silent running).
#[must_use]
pub fn of_the_song(project: &ProjectState, slots: &[(u64, String)]) -> Vec<NotRunning> {
    let mut all: Vec<NotRunning> = Vec::new();
    for (slot, why) in slots {
        let Some((owner, _, block)) = project
            .effects
            .block(*slot)
            .filter(|(_, _, block)| !block.bypass && !block.unloaded)
        else {
            continue;
        };
        let name = if block.name.is_empty() {
            block.kind.processor().to_string()
        } else {
            block.name.clone()
        };
        let on = place(project, owner);
        match all.iter_mut().find(|one| one.name == name && one.why == *why) {
            Some(one) => one.on.push(on),
            None => all.push(NotRunning {
                name,
                why: why.clone(),
                on: vec![on],
            }),
        }
    }
    all
}

/// Where a chain is, as a person names it.
pub(crate) fn place(project: &ProjectState, owner: Owner) -> String {
    let track = |id| {
        project
            .tracks
            .get(id)
            .map(|track| track.name.trim().to_owned())
            .filter(|name| !name.is_empty())
    };
    let named = match owner {
        Owner::Track(id) => track(id),
        Owner::Input(id) => track(id).map(|name| format!("{name}, input")),
        Owner::Item(id) => project
            .items
            .get(id)
            .and_then(|item| track(item.track))
            .map(|name| format!("{name}, item")),
        Owner::Master => Some("Master".to_owned()),
        Owner::Monitoring => Some("Monitoring".to_owned()),
    };
    named.unwrap_or_else(|| effect_chains::owner_name(owner))
}

/// What the line says; none when every effect runs.
#[must_use]
pub fn says(effects: &[NotRunning]) -> Option<String> {
    match effects.iter().map(|one| one.on.len()).sum::<usize>() {
        0 => None,
        1 => Some("1 effect isn't running".to_owned()),
        n => Some(format!("{n} effects aren't running")),
    }
}

/// An effect's row in the list: `Gone ×2 · not on this computer · Kick, Snare`:
/// the tracks last, as a long row is cut there.
#[must_use]
pub fn row(effect: &NotRunning) -> String {
    let times = if effect.on.len() > 1 {
        format!(" ×{}", effect.on.len())
    } else {
        String::new()
    };
    let mut places = effect.on.clone();
    places.dedup();
    format!("{}{times} · {} · {}", effect.name, effect.why, places.join(", "))
}

/// The list of inserts still unavailable, with a shortcut to replacement review.
#[component]
pub(crate) fn EffectsNotRunningHere(mut review: Signal<Option<crate::replace::Choice>>) -> Element {
    let screen: Screen = use_context();
    let effects = (screen.effects_not_running)();
    let mut open = screen.status.open;
    rsx! {
        ListedLine {
            name: "effects-not-running", says: says(&effects),
            rows: effects.iter().map(row).collect::<Vec<_>>(),
            onreview: move |_| {
                open.set(false);
                review.set(Some(Default::default()));
            }
        }
    }
}
