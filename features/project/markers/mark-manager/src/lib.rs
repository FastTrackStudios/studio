//! The Marker Manager (REAPER's Region/Marker Manager): every marker,
//! region and section as a row of a table, by time. A row pressed is
//! selected, as its flag on the ruler is; double-clicked, the song goes
//! there (a region is the time selection too). The marks selected are edited
//! at its foot ([`MarkEditor`], the inspector's too): what they are to the
//! song, name, number, place, lane and colour.
//!
//! The ruler's lanes are named, added and shown or hidden from its Lanes
//! list: a name is the song's, what's shown is this window's.
//!
//! Every gesture is one `execute` of named actions, worked out first as
//! plain values ([`model`]).

mod editor;
mod model;
#[cfg(test)]
mod tests;

pub use editor::MarkEditor;
pub use model::*;

use dioxus::prelude::*;
use marker::{MarkId, MarkerAction};
use project::ProjectState;
use timeline::TimelineAction;
use window_parts::{Button, Choices, ListHead, ListRow, Parts, Tick, Tone, counted};

use actions::Action;

/// The editor's look too, for a page that shows it alone.
pub const STYLE: &str = include_str!("mark_manager.css");

/// The table, over `project`'s marks, the session's `selected` ones marked
/// and this window's `hidden` lanes unticked; every gesture sends its
/// actions to `execute`, one call each.
#[component]
pub fn MarkManager(project: ProjectState, selected: Vec<MarkId>, hidden: Vec<u32>, execute: EventHandler<Vec<Action>>) -> Element {
    let mut words = use_signal(String::new);
    let mut which = use_signal(Which::default);
    let mut anchor = use_signal(|| None::<MarkId>);
    let mut lanes_open = use_signal(|| false);
    let all = rows(&project.marks, &selected);
    let shown = filtered(&all, &words.read(), which());
    let listed: Vec<MarkId> = shown.iter().map(|row| row.id).collect();
    let picked: Vec<Row> = all.iter().filter(|row| row.selected).cloned().collect();

    rsx! {
        Parts {}
        style { {STYLE} }
        div { class: "fts-w-panel fts-mm", "data-mark-manager": "",
            ListHead {
                title: "Markers",
                mark: "marks",
                hint: "Find name, kind or lane",
                words: words(),
                onwords: move |typed| words.set(typed),
                count: counted(shown.len(), all.len(), "marks"),
                Choices {
                    mark: "marks",
                    names: Which::ALL.map(|each| each.label().to_owned()).to_vec(),
                    lit: Which::ALL.iter().position(|each| *each == which()).into_iter().collect::<Vec<_>>(),
                    onpick: move |n: usize| which.set(Which::ALL[n]),
                }
                Button {
                    bar: true,
                    tone: if lanes_open() { Tone::Main } else { Tone::Plain },
                    "data-mark-lanes": "",
                    title: "The ruler's lanes: named, added, shown here",
                    onpress: move |()| lanes_open.toggle(),
                    "Lanes"
                }
            }
            if lanes_open() {
                Lanes { project: project.clone(), hidden, execute }
            }
            div { class: "fts-w-columns",
                span { class: "c-swatch" }
                span { class: "c-num", "#" }
                span { class: "c-name", "Name" }
                span { class: "c-kind", "Kind" }
                span { class: "c-place", "Start" }
                span { class: "c-place", "End" }
                span { class: "c-time", "Time" }
                span { class: "c-lane", "Lane" }
            }
            div { class: "fts-w-lines",
                if shown.is_empty() {
                    div { class: "fts-w-none", if all.is_empty() { "No markers or regions" } else { "No mark matches" } }
                }
                for row in shown {
                    ListRow {
                        key: "{row.id.0}",
                        picked: row.selected,
                        "data-mark-row": "{row.id.0}",
                        onpress: {
                            let listed = listed.clone();
                            let id = row.id;
                            move |keys: Modifiers| {
                                let (action, next) = press(id, how(keys), anchor(), &listed);
                                anchor.set(Some(next));
                                execute.call(vec![action]);
                            }
                        },
                        onopen: {
                            let row = row.clone();
                            move |()| execute.call(gone_to(&row))
                        },
                        span { class: "c-swatch", span { class: "swatch", style: "background:{css(row.colour)};" } }
                        span { class: "c-num", {row.number.map(|number| number.to_string()).unwrap_or_default()} }
                        span { class: "c-name", "{row.name}" }
                        span { class: "c-kind", "{row.kind.label()}" }
                        span { class: "c-place", {place(&project.tempo, row.start)} }
                        span { class: "c-place", {row.end.map(|end| place(&project.tempo, end)).unwrap_or_default()} }
                        span { class: "c-time", {clock(row.start)} }
                        span { class: "c-lane", "{row.lane_name}" }
                    }
                }
            }
            if !picked.is_empty() {
                div { class: "fts-mm-foot", MarkEditor { project, rows: picked, execute } }
            }
        }
    }
}

/// How a press with these keys held picks.
fn how(keys: Modifiers) -> Press {
    if keys.shift() {
        Press::Range
    } else if keys.meta() || keys.ctrl() {
        Press::Toggle
    } else {
        Press::Only
    }
}

/// The ruler's lanes: each shown here or not, its name, how many marks are
/// on it; and one more.
#[component]
fn Lanes(project: ProjectState, hidden: Vec<u32>, execute: EventHandler<Vec<Action>>) -> Element {
    let listed = lanes(&project.marks, &hidden);
    let another = another_lane(&project.marks);
    rsx! {
        div { class: "fts-mm-lanes",
            for each in listed {
                div { key: "{each.lane}", class: "lane", "data-mark-lane": "{each.lane}",
                    Tick {
                        "data-mark-lane-shown": "{each.lane}",
                        on: each.shown,
                        label: "",
                        title: if each.shown { "Hide its marks in this window" } else { "Show its marks" },
                        ontick: move |shown| execute.call(vec![TimelineAction::ShowMarkLane { lane: each.lane, shown }.into()]),
                    }
                    editor::Typed {
                        value: each.name.clone(),
                        placeholder: format!("Lane {}", each.lane + 1),
                        mark: format!("lane-{}", each.lane),
                        ontyped: move |name: String| {
                            let name = name.trim().to_owned();
                            execute.call(vec![MarkerAction::NameRulerLane { lane: each.lane, name }.into()]);
                        },
                    }
                    span { class: "many", "{each.marks}" }
                }
            }
            Button { bar: true, tone: Tone::Quiet, "data-mark-lane-add": "", onpress: move |()| execute.call(vec![another.clone()]), "+ Lane" }
        }
    }
}
