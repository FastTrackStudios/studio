//! The song's clips ([`clip_grid`]) on screen: a column for each track, a
//! row for each scene. A slot's button launches its clip on the beat; its
//! name chooses it, and what's chosen is set in the row underneath. The same
//! on a phone and a desktop.

mod model;
#[cfg(test)]
mod tests;

use clip_grid::{ClipGridAction, ClipLaunchAction, Follow, FollowTo, Quantize, SceneId};
use components::{Dropdown, DropdownRoom, choices};
use dioxus::prelude::*;
use track::TrackId;
use window_parts::{Button, Field, Tone};

pub use model::{
    AFTER, Ask, Chosen, Column, Doing, Filled, Row, Shown, Slot, add_scene, after_words, empty, fill, follow, moved, pressed, scene_from,
    scene_words, shown,
};

const LIST: &str = "flex:none; width:92px; height:22px; padding:0 8px; border:1px solid #2a2c31; border-radius:5px; background:#26282d; color:#e8e9ec; font:inherit;";

/// What needs the song to work out: where the playhead is, what's selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    AddScene,
    /// A scene of what the song plays at the playhead.
    SceneFromHere,
    /// The slot filled with the item selected on its track.
    Fill(TrackId, SceneId),
}

/// What a slot's button shows: a triangle to launch, a dot to record, a
/// square to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Launch,
    Queued,
    Record,
    Stop,
}

#[component]
fn SignOf(sign: Sign, colour: String) -> Element {
    rsx! {
        svg { width: "12", height: "12", view_box: "0 0 12 12", style: "width:12px;height:12px;pointer-events:none;",
            match sign {
                Sign::Launch => rsx! { path { d: "M2.5 1.5l8 4.5l-8 4.5z", fill: "{colour}" } },
                // Not there yet: its outline.
                Sign::Queued => rsx! { path { d: "M2.5 1.5l8 4.5l-8 4.5z", fill: "none", stroke: "{colour}", stroke_width: "1.5" } },
                Sign::Record => rsx! { circle { cx: "6", cy: "6", r: "4", fill: "{colour}" } },
                Sign::Stop => rsx! { rect { x: "2.5", y: "2.5", width: "7", height: "7", fill: "{colour}" } },
            }
        }
    }
}

/// A slot's sign, its colour, and what its button does in words.
fn sign(slot: &Slot) -> (Sign, String, String) {
    match &slot.filled {
        Some(filled) => {
            let sign = if slot.doing == Doing::Queued { Sign::Queued } else { Sign::Launch };
            (sign, filled.colour.clone(), format!("Launch {}", filled.name))
        }
        None if slot.records || slot.doing == Doing::Recording => (Sign::Record, "#e5484d".into(), "Record a clip here".into()),
        None => (Sign::Stop, "#4a4e57".into(), "Stop this track's clip".into()),
    }
}

/// The grid of `shown`. `onask` runs what a press asks for, `onwish` what
/// needs the song.
#[component]
pub fn ClipGridView(shown: ReadSignal<Shown>, onask: EventHandler<Ask>, onwish: EventHandler<Wish>) -> Element {
    let chosen = use_signal(|| None::<Chosen>);
    let grid = shown.read();
    let quantize = grid.quantize;
    let is_out = grid.is_out();
    let launch = move |action| onask.call(Ask::Launch(action));
    let set_quantize = move |quantize| onask.call(Ask::Edit(vec![ClipGridAction::SetQuantize { quantize }]));
    rsx! {
        style { {include_str!("view.css")} }
        DropdownRoom { class: "fts-w-panel", "data-clips": "true",
            div { class: "fts-w-list-head",
                span { class: "fts-w-list-title", "Clips" }
                Dropdown {
                    style: LIST,
                    aria_label: "Launches wait for",
                    shown: quantize.words().to_owned(),
                    rows: choices(Quantize::ALL.map(Quantize::words), Quantize::ALL.iter().position(|one| *one == quantize)),
                    onpick: move |n: usize| if let Some(quantize) = Quantize::ALL.get(n) { set_quantize(*quantize) },
                    onreset: move |()| set_quantize(Quantize::default()),
                }
                Button { bar: true, disabled: !is_out, "data-clips-stop": "", onpress: move |()| launch(ClipLaunchAction::StopClips), "Stop all" }
                Button { bar: true, disabled: !is_out, tone: if is_out { Tone::Main } else { Tone::Plain },
                    "data-clips-back": "", title: "Every track plays its items on the timeline again",
                    onpress: move |()| launch(ClipLaunchAction::BackToArrangement { track: None }),
                    "To arrangement"
                }
                Button { bar: true, "data-clips-add": "", onpress: move |()| onwish.call(Wish::AddScene), "+ Scene" }
                Button { bar: true, "data-clips-here": "", title: "A scene of what the song plays at the playhead",
                    onpress: move |()| onwish.call(Wish::SceneFromHere),
                    "Scene from here"
                }
            }
            div { class: "clip-grid",
                div { class: "clip-scenes",
                    div { class: "clip-row head" }
                    for (row, line) in grid.rows.iter().enumerate() {
                        SceneCell { key: "{line.scene.id.0}", id: line.scene.id, words: scene_words(row, &line.scene), chosen, onask }
                    }
                }
                div { class: "clip-tracks",
                    div { class: "clip-row head",
                        for column in &grid.columns {
                            TrackCell { key: "{column.track.0}", column: column.clone(), onask }
                        }
                    }
                    for line in &grid.rows {
                        div { key: "{line.scene.id.0}", class: "clip-row",
                            for slot in &line.slots {
                                SlotCell { key: "{slot.track.0}", slot: slot.clone(), chosen, onask }
                            }
                        }
                    }
                    if grid.rows.is_empty() {
                        div { class: "fts-w-none", "Add a scene, or make one from what plays at the playhead" }
                    }
                }
            }
            Foot { shown, chosen, onask, onwish }
        }
    }
}

/// A scene at its row's left: launched by its button, chosen by its name.
#[component]
fn SceneCell(id: SceneId, words: String, chosen: Signal<Option<Chosen>>, onask: EventHandler<Ask>) -> Element {
    let this = Some(Chosen::Scene(id));
    let class = if chosen() == this {
        "clip-row clip-scene chosen"
    } else {
        "clip-row clip-scene"
    };
    rsx! {
        div { class,
            button { class: "clip-go", r#type: "button", "data-scene-go": "{id.0}", aria_label: "Launch {words}",
                onclick: move |_| onask.call(Ask::Launch(ClipLaunchAction::LaunchScene { scene: id })),
                SignOf { sign: Sign::Launch, colour: "#e8e9ec" }
            }
            button { class: "clip-name", r#type: "button", "data-scene": "{id.0}", title: "{words}",
                onclick: move |_| chosen.set(this),
                "{words}"
            }
        }
    }
}

/// A track over its column, with its way back to the arrangement.
#[component]
fn TrackCell(column: Column, onask: EventHandler<Ask>) -> Element {
    let track = column.track;
    // Silent since its clip was stopped, or on its way out: only back.
    let (sign, action, words) = if column.stops && !column.leaves {
        (Sign::Stop, ClipLaunchAction::StopTrack { track }, "Stop")
    } else {
        (
            Sign::Launch,
            ClipLaunchAction::BackToArrangement { track: Some(track) },
            "Back to the arrangement:",
        )
    };
    rsx! {
        div { class: "clip-cell",
            if column.is_out || column.stops {
                button { class: "clip-go", r#type: "button", "data-track-out": "{track.0}", aria_label: "{words} {column.name}", title: "{words} {column.name}",
                    onclick: move |_| onask.call(Ask::Launch(action)),
                    SignOf { sign, colour: "#f59e0b" }
                }
            }
            span { style: "flex:1 1 0; min-width:0; padding:0 6px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", title: "{column.name}", "{column.name}" }
        }
    }
}

#[component]
fn SlotCell(slot: Slot, chosen: Signal<Option<Chosen>>, onask: EventHandler<Ask>) -> Element {
    let this = Some(Chosen::Slot(slot.track, slot.scene));
    let at = format!("{}:{}", slot.track.0, slot.scene.0);
    let (sign, colour, words) = sign(&slot);
    let state = match slot.doing {
        Doing::Still => "",
        Doing::Playing { .. } => "playing",
        Doing::Queued => "queued",
        Doing::Recording => "recording",
    };
    let is_chosen = if chosen() == this { " chosen" } else { "" };
    let name = match (&slot.filled, slot.doing) {
        (_, Doing::Recording) => "Recording",
        (Some(filled), _) => filled.name.as_str(),
        (None, _) => "",
    };
    let ask = pressed(&slot);
    rsx! {
        div { class: "clip-cell {state}{is_chosen}", "data-slot-is": "{state}",
            button { class: "clip-go", r#type: "button", "data-slot-go": "{at}", aria_label: "{words}", title: "{words}",
                onclick: move |_| onask.call(ask.clone()),
                SignOf { sign, colour: colour.clone() }
            }
            button { class: "clip-name", r#type: "button", "data-slot": "{at}", aria_label: if name.is_empty() { "Empty slot" } else { name }, title: "{name}",
                onclick: move |_| chosen.set(this),
                "{name}"
            }
            if let Doing::Playing { percent } = slot.doing {
                div { class: "clip-through", style: "width:{percent}%;" }
            }
        }
    }
}

/// What's chosen, and what can be set of it.
#[component]
fn Foot(shown: ReadSignal<Shown>, chosen: Signal<Option<Chosen>>, onask: EventHandler<Ask>, onwish: EventHandler<Wish>) -> Element {
    let grid = shown.read();
    match chosen() {
        Some(Chosen::Scene(id)) => {
            let Some(scene) = grid.scene(id) else { return rsx! {} };
            let (up, down) = (moved(&grid, id, false), moved(&grid, id, true));
            rsx! {
                div { class: "clip-foot",
                    SceneName { key: "{id.0}", id, name: scene.name.clone(), onask }
                    for (words, to) in [("Up", up), ("Down", down)] {
                        Button { key: "{words}", bar: true, disabled: to.is_none(), "data-scene-move": "{words}",
                            onpress: move |()| if let Some(to) = to.clone() { onask.call(to) },
                            "{words}"
                        }
                    }
                    Button { bar: true, "data-scene-remove": "", title: "Its clips' items stay on the timeline",
                        onpress: move |()| onask.call(Ask::Edit(vec![ClipGridAction::RemoveScene { id }])),
                        "Remove scene"
                    }
                }
            }
        }
        Some(Chosen::Slot(track, scene)) => {
            let Some(slot) = grid.slot(track, scene).cloned() else {
                return rsx! {};
            };
            rsx! {
                div { class: "clip-foot",
                    if let Some(filled) = &slot.filled {
                        Follows { slot: slot.clone(), now: filled.clip.follow, onask }
                    }
                    Button { bar: true, "data-slot-fill": "", title: "Put the item selected on this track here",
                        onpress: move |()| onwish.call(Wish::Fill(track, scene)),
                        "Use selected item"
                    }
                    if slot.filled.is_some() {
                        Button { bar: true, "data-slot-empty": "", title: "The item stays on the timeline",
                            onpress: move |()| onask.call(empty(&slot)),
                            "Empty slot"
                        }
                    }
                }
            }
        }
        None => rsx! {},
    }
}

/// A scene's name, typed; it's set as the field is left.
#[component]
fn SceneName(id: SceneId, name: String, onask: EventHandler<Ask>) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or_else(|| name.clone());
    let set = move |()| {
        if let Some(name) = typed.take() {
            onask.call(Ask::Edit(vec![ClipGridAction::RenameScene { id, name }]));
        }
    };
    rsx! {
        Field { value: shown, placeholder: "Scene name", "data-scene-name": "", style: "flex:1 1 96px; width:96px; height:22px;",
            oninput: move |now| typed.set(Some(now)),
            onenter: set,
            onleave: set,
        }
    }
}

/// What the clip goes on to by itself, and when.
#[component]
fn Follows(slot: Slot, now: Option<Follow>, onask: EventHandler<Ask>) -> Element {
    let forever = "Go round";
    let names = std::iter::once(forever).chain(FollowTo::ALL.map(FollowTo::words));
    let at = now.and_then(|now| FollowTo::ALL.iter().position(|to| *to == now.to));
    let after = now.and_then(|now| now.after_bars);
    let (to_slot, again_slot, bars_slot) = (slot.clone(), slot.clone(), slot);
    rsx! {
        span { class: "fts-w-note", "Then" }
        Dropdown {
            style: LIST,
            aria_label: "Then",
            "data-follow-to": "",
            shown: now.map_or(forever, |now| now.to.words()).to_owned(),
            rows: choices(names, Some(at.map_or(0, |at| at + 1))),
            onpick: move |n: usize| {
                let to = n.checked_sub(1).and_then(|n| FollowTo::ALL.get(n));
                onask.call(follow(&to_slot, to.map(|to| Follow { after_bars: after, to: *to })));
            },
            onreset: move |()| onask.call(follow(&again_slot, None)),
        }
        if let Some(now) = now {
            span { class: "fts-w-note", "after" }
            Dropdown {
                style: LIST,
                aria_label: "After",
                "data-follow-after": "",
                shown: after_words(after),
                rows: choices(AFTER.map(after_words), AFTER.iter().position(|one| *one == after)),
                onpick: move |n: usize| if let Some(after_bars) = AFTER.get(n) {
                    onask.call(follow(&bars_slot, Some(Follow { after_bars: *after_bars, ..now })));
                },
            }
        }
    }
}
