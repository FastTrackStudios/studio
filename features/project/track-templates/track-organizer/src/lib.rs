//! Organize Tracks: what the song's template would change on the selected
//! tracks, a row a change, before any of it is made. A row is ticked or
//! not; the button makes the ticked ones as one step. What someone chose
//! by hand, and a move that would leave others behind, starts unticked.
//!
//! The template the song goes by is chosen here (the golden one, one of
//! your own, or none), and the selection is saved as a template of your
//! own. All of it is worked out as plain values first ([`model`]).

mod model;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use components::{Dropdown, DropdownRoom, choices};
use dioxus::prelude::*;
use project::{ProjectAction, ProjectState, SongTracks, SongTracksAction};
use track::TrackId;
use track_template::TrackTemplate;

pub use model::{Kept, Part, Plan, Row, RowId, actions, capture, plan};

const STYLE: &str = include_str!("track_organizer.css");

/// The names of what a song can go by, `own` last, and which it is.
fn offered(song: &SongTracks, own: &[TrackTemplate]) -> (Vec<String>, usize) {
    let mut names = vec!["Golden template".to_owned(), "No template".to_owned()];
    names.extend(own.iter().map(|template| template.name.clone()));
    let at = match song {
        SongTracks::Golden => 0,
        SongTracks::Plain => 1,
        SongTracks::Own(template) => own.iter().position(|mine| *mine == **template).map_or_else(
            || {
                // The song's own, from someone else or changed here since.
                names.push(format!("{} (in this song)", template.name));
                names.len() - 1
            },
            |at| at + 2,
        ),
    };
    (names, at)
}

/// The action choosing the `n`th of [`offered`] is (none: it's the song's
/// already).
fn chosen(n: usize, own: &[TrackTemplate]) -> Option<SongTracksAction> {
    match n {
        0 => Some(SongTracksAction::UseGoldenTemplate),
        1 => Some(SongTracksAction::UseNoTemplate),
        _ => own.get(n - 2).map(|template| SongTracksAction::UseTemplate {
            template: Box::new(template.clone()),
        }),
    }
}

/// The page, over `project` with its tracks `selected`; `own` are this
/// computer's templates. `execute` runs one step; `on_save` keeps a
/// template with the others and answers why it couldn't.
#[component]
pub fn TrackOrganizer(
    project: ProjectState,
    selected: Vec<TrackId>,
    own: Vec<TrackTemplate>,
    execute: EventHandler<Vec<ProjectAction>>,
    on_save: Callback<TrackTemplate, Result<(), String>>,
) -> Element {
    // Only what was changed from how it starts, so a rename or another
    // selection starts from what's right for it.
    let mut turned = use_signal(BTreeSet::<RowId>::new);
    let mut name = use_signal(String::new);
    let mut said = use_signal(|| None::<String>);
    let (names, at) = offered(&project.song_tracks, &own);
    let template = track_colours::template_of(&project);
    let plan = match &template {
        Some(template) => model::plan(&project, template, &selected),
        None => Ok(Plan::default()),
    };
    let (plan, refused) = match plan {
        Ok(plan) => (plan, None),
        Err(why) => (Plan::default(), Some(why)),
    };
    let ticked: BTreeSet<RowId> = {
        let turned = turned.read();
        let rows = plan.rows.iter().filter(|row| row.kept.is_none() != turned.contains(&row.id()));
        rows.map(Row::id).collect()
    };
    let nothing = match (selected.is_empty(), &template, plan.rows.is_empty()) {
        (true, ..) => Some("Select tracks to organize"),
        (_, None, _) => Some("This song goes by no template"),
        (_, _, true) => Some("Nothing to change"),
        _ => None,
    };
    let count = ticked.len();
    let making = {
        let (project, plan, ticked) = (project.clone(), plan.clone(), ticked.clone());
        move |_| {
            let Some(template) = &template else { return };
            match model::actions(&project, template, &plan, &ticked) {
                Ok(actions) => {
                    execute.call(actions);
                    turned.write().clear();
                    said.set(None);
                }
                Err(why) => said.set(Some(why)),
            }
        }
    };
    let mine = own.clone();
    let current = match &project.song_tracks {
        SongTracks::Own(template) => Some((**template).clone()),
        SongTracks::Golden | SongTracks::Plain => None,
    };
    let adding = project.clone();
    let mut save = {
        let (project, selected) = (project.clone(), selected.clone());
        move || {
            let kept = model::capture(&project, &selected, &name.peek()).and_then(|template| on_save.call(template));
            match kept {
                Ok(()) => {
                    name.set(String::new());
                    said.set(None);
                }
                Err(why) => said.set(Some(why)),
            }
        }
    };
    let mut save_key = save.clone();
    rsx! {
        style { {STYLE} }
        DropdownRoom { class: "fts-to", "data-track-organizer": "",
            div { class: "fts-to-bar",
                Dropdown {
                    shown: names[at].clone(),
                    rows: choices(&names, Some(at)),
                    style: "flex:1 1 0; height:28px; padding:0 9px; border:1px solid #3a3d44; border-radius:6px; background:#111214; color:#e8e9ec; font-size:12px;",
                    "data-song-template": "{names[at]}",
                    onpick: move |n| {
                        if let Some(action) = chosen(n, &mine) {
                            execute.call(vec![action.into()]);
                        }
                    },
                }
                if let Some(template) = current {
                    button {
                        class: "fts-to-button",
                        "data-template-add": "",
                        title: "Add its tracks to the song",
                        onclick: move |_| match timeline_view_model::templates::insert(&adding, &template) {
                            Ok(timeline_view_model::Edit::Together(actions)) => execute.call(actions),
                            Ok(_) => {}
                            Err(why) => said.set(Some(why)),
                        },
                        "Add tracks"
                    }
                }
            }
            div { class: "fts-to-rows",
                if let Some(nothing) = nothing {
                    div { class: "fts-to-empty", {nothing} }
                } else {
                    for row in plan.rows.clone() {
                        PlanRow {
                            key: "{row.track.0}-{row.part.name()}",
                            on: ticked.contains(&row.id()),
                            on_turn: {
                                let id = row.id();
                                move |()| {
                                    let mut turned = turned.write();
                                    if !turned.remove(&id) {
                                        turned.insert(id);
                                    }
                                }
                            },
                            row,
                        }
                    }
                }
                if !plan.unknown.is_empty() {
                    div { class: "fts-to-empty", "data-unknown": "{plan.unknown.len()}", "No match: {plan.unknown.join(\", \")}" }
                }
            }
            if let Some(why) = refused.or_else(|| said.read().clone()) {
                div { class: "fts-to-said", "data-said": "", {why} }
            }
            div { class: "fts-to-bar foot",
                input {
                    class: "fts-to-name",
                    "data-template-name": "",
                    placeholder: "Save selection as template",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key() == Key::Named(NamedKey::Enter) {
                            save_key();
                        }
                    },
                }
                button {
                    class: "fts-to-button",
                    "data-template-save": "",
                    disabled: selected.is_empty() || name.read().trim().is_empty(),
                    onclick: move |_| save(),
                    "Save"
                }
                button { class: "fts-to-button main", "data-organize": "{count}", disabled: count == 0, onclick: making, "Organize {count}" }
            }
        }
    }
}

/// One change, pressed anywhere to tick it.
#[component]
fn PlanRow(row: Row, on: bool, on_turn: EventHandler<()>) -> Element {
    let why = match &row.kept {
        None => None,
        Some(Kept::ByHand) => Some("chosen by hand".to_owned()),
        Some(Kept::Splits(folder)) => Some(format!("leaves others in {folder}")),
    };
    let side = |says: &str| match (row.part, says) {
        (_, "") => rsx! { span { class: "none", "none" } },
        (Part::Colour, says) => rsx! { span { class: "swatch", style: "background:{says};", title: says } },
        (_, says) => rsx! { span { class: "says", {says} } },
    };
    rsx! {
        button {
            class: if on { "fts-to-row on" } else { "fts-to-row" },
            role: "checkbox",
            "aria-checked": "{on}",
            "data-change": "{row.track.0}-{row.part.name()}",
            onclick: move |_| on_turn.call(()),
            span { class: "tick",
                if on {
                    svg { width: "10", height: "10", view_box: "0 0 10 10", style: "width:10px; height:10px; pointer-events:none;",
                        path { d: "M2 5.2l2.1 2.1L8 3.2", fill: "none", stroke: "#ffffff", stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                }
            }
            span { class: "name", "{row.name}" }
            span { class: "part", {row.part.name()} }
            span { class: "change",
                {side(&row.before)}
                span { class: "to", "→" }
                {side(&row.after)}
                if let Some(why) = why {
                    span { class: "why", {why} }
                }
            }
        }
    }
}
