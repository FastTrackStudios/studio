//! Recording: the tracks to arm, each one's takes to choose from, record,
//! and undo.

use comping::{Choice, CompingAction, LaneId};
use dioxus::prelude::*;
use mixer::{MixerAction, StripId};
use mixer_view_model::{input::record_input_name, strips};
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use track::TrackId;
use transport::TransportAction;

use crate::icon::{I, Icon};
use crate::{Strip, Touch, play};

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
                name: strip.name,
                input: record_input_name(strip.record_input),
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

/// `take` of `track` heard.
pub fn choose(track: TrackId, take: LaneId) -> ProjectAction {
    ProjectAction::Lanes(LaneAction {
        owner: Owner::Track(track),
        action: CompingAction::PlayLane { lane: take },
    })
}

#[component]
pub fn RecordPage() -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<play::Place>();
    let tracks = use_memo(move || armables(&touch.project.read()));
    let mut open = use_signal(|| None::<TrackId>);
    let playing = (touch.playing)();
    let recording = (touch.recording)();
    let armed = tracks.read().iter().any(|track| track.armed);
    rsx! {
        Strip {}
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
        div { class: "st-transport",
            button { "data-touch": "undo", aria_label: "Undo", onclick: move |_| touch.undo.call(true), Icon { name: I::Undo, size: 26 } }
            button { "data-touch": "back", aria_label: "The section before",
                onclick: move |_| {
                    let seconds = play::back(&place.song.peek(), *touch.playhead.peek());
                    touch.run.call(TransportAction::Seek { seconds }.into());
                },
                Icon { name: I::Back, size: 26 }
            }
            if let Some(record) = touch.record {
                button { class: "st-rec", "data-touch": "record", aria_label: if recording { "Stop recording" } else { "Record" }, aria_pressed: "{recording}", disabled: !armed && !recording,
                    onclick: move |_| record.call(()),
                    Icon { name: I::Dot, size: 34 }
                }
                button { "data-touch": "play-stop", aria_label: if playing { "Pause" } else { "Play" }, onclick: move |_| play::toggle(touch), Icon { name: if playing { I::Pause } else { I::Play }, size: 28 } }
            } else {
                button { class: "play", "data-touch": "play-stop", aria_label: if playing { "Pause" } else { "Play" }, onclick: move |_| play::toggle(touch), Icon { name: if playing { I::Pause } else { I::Play }, size: 34 } }
                button { "data-touch": "forward", aria_label: "The section after",
                    onclick: move |_| {
                        if let Some(seconds) = play::forward(&place.song.peek(), *touch.playhead.peek()) {
                            touch.run.call(TransportAction::Seek { seconds }.into());
                        }
                    },
                    Icon { name: I::Forward, size: 26 }
                }
            }
            button { "data-touch": "redo", aria_label: "Redo", onclick: move |_| touch.undo.call(false), Icon { name: I::Redo, size: 26 } }
        }
    }
}
