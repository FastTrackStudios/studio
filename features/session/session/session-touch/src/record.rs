//! Recording: the tracks to arm, and each one's takes to choose from.

use comping::{Choice, CompingAction, LaneId};
use dioxus::prelude::*;
use mixer::{MixerAction, StripId};
use mixer_view_model::{input::input_text, strips};
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use track::TrackId;

use crate::{Touch, play};

/// A track to record on, and what's been taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Armable {
    pub track: TrackId,
    pub name: String,
    pub input: String,
    pub armed: bool,
    pub takes: Vec<Take>,
}

/// One take: a lane of the track.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub lane: LaneId,
    pub name: String,
    /// How long what's on it runs, first to last.
    pub seconds: f64,
    /// It's the one heard.
    pub on: bool,
}

/// The tracks that record (no groups), the latest take first in each.
pub fn armables(project: &ProjectState) -> Vec<Armable> {
    strips(project, None)
        .into_iter()
        .filter(|strip| !strip.is_folder)
        .filter_map(|strip| {
            let StripId::Track(track) = strip.id else { return None };
            Some(Armable {
                track,
                input: input_text(&strip),
                name: strip.name,
                armed: strip.armed,
                takes: takes(project, track),
            })
        })
        .collect()
}

fn takes(project: &ProjectState, track: TrackId) -> Vec<Take> {
    let Some(comping) = project.compings.get(Owner::Track(track)) else {
        return Vec::new();
    };
    let active = comping.active();
    let lanes = comping.lanes().iter().map(|lane| {
        let on_it = || project.items.on(track).filter(|item| item.lane == Some(lane.id));
        let start = on_it().map(|item| item.position).fold(f64::INFINITY, f64::min);
        let end = on_it().map(|item| item.position + item.length).fold(0.0, f64::max);
        Take {
            lane: lane.id,
            name: lane.name.clone(),
            seconds: (end - start).max(0.0),
            on: active == Some(Choice::Lane(lane.id)),
        }
    });
    let mut takes: Vec<Take> = lanes.collect();
    takes.reverse();
    takes
}

/// Whether anything would be recorded.
pub fn is_armed(project: &ProjectState) -> bool {
    strips(project, None).iter().any(|strip| strip.armed && !strip.is_folder)
}

/// `take` of `track` heard.
pub fn choose(track: TrackId, take: LaneId) -> ProjectAction {
    ProjectAction::Lanes(LaneAction {
        owner: Owner::Track(track),
        action: CompingAction::PlayLane { lane: take },
    })
}

#[component]
pub fn TakesPage() -> Element {
    let touch = use_context::<Touch>();
    let tracks = use_memo(move || armables(&touch.project.read()));
    let mut open = use_signal(|| None::<TrackId>);
    rsx! {
        div { class: "st-scroll",
            div { class: "st-rows",
                for row in tracks() {
                    div { key: "{row.track.0}",
                        div { class: if row.armed { "st-arm on" } else { "st-arm" }, "data-touch-arm": "{row.name}",
                            button { class: "dot", "data-touch": "arm", aria_label: "Arm {row.name}", aria_pressed: "{row.armed}",
                                onclick: move |_| touch.run.call(ProjectAction::from(MixerAction::SetRecordArm { id: row.track, armed: !row.armed }).into()),
                                i {}
                            }
                            span { style: "min-width:0",
                                div { class: "n", "{row.name}" }
                                div { class: "s", "{row.input}" }
                            }
                            if !row.takes.is_empty() {
                                button { class: "takes num", "data-touch": "takes", aria_expanded: "{open() == Some(row.track)}",
                                    onclick: move |_| {
                                        let next = (*open.peek() != Some(row.track)).then_some(row.track);
                                        open.set(next);
                                    },
                                    if row.takes.len() == 1 { "1 take" } else { "{row.takes.len()} takes" }
                                }
                            }
                        }
                        if open() == Some(row.track) {
                            for take in row.takes.clone() {
                                button { key: "{take.lane.0}", class: "st-take", "data-touch-take": "{take.name}", aria_pressed: "{take.on}",
                                    onclick: move |_| touch.run.call(choose(row.track, take.lane).into()),
                                    span { style: "flex:1 1 0; min-width:0", "{take.name}" }
                                    span { class: "num", {play::minutes(take.seconds)} }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
