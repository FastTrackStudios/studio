//! The song's clips ([`clip_grid`]) on screen: a column for each track, a
//! row for each scene, in the arrangement's order, colours and folders. A
//! slot's button launches its clip on the beat; its name chooses it, and
//! what's chosen is set in the row underneath. The same on a phone and a
//! desktop, a phone's rows tall enough for a finger.

mod model;
pub mod picture;
#[cfg(test)]
mod tests;

use clip_grid::{ClipGridAction, ClipLaunchAction, Follow, FollowTo, Quantize, SceneId};
use components::{Dropdown, DropdownRoom, choices};
use dioxus::prelude::*;
use track::TrackId;
use window_parts::{Button, Field, Tone};

pub use model::{
    AFTER, Arranged, Ask, Chosen, Column, Doing, Filled, Over, Row, Shown, Slot, add_scene, after_words, empty, fill, follow, laid, moved,
    over_pressed, pressed, scene_from, scene_words,
};

const LIST: &str = "flex:none; width:92px; height:22px; padding:0 8px; border:1px solid #2a2c31; border-radius:5px; background:#26282d; color:#e8e9ec; font:inherit;";

/// What needs the song to work out: where the playhead is, what's selected.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    AddScene,
    /// A scene of what the song plays at the playhead.
    SceneFromHere,
    /// The slot filled with the item selected on its track.
    Fill(Slot),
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

const WHITE: u32 = 0x00ff_ffff;
const DARK: u32 = 0x0012_1316;
/// What an armed slot and a recording are marked with.
const RED: &str = "#e5484d";
/// Stopping or going back while nothing plays, and while a clip does.
const QUIET: &str = "#969eab";
const AMBER: &str = "#f59e0b";

/// `part` of `colour`, the rest `with`, as CSS.
fn mix(colour: u32, with: u32, part: f32) -> String {
    let channel = |shift: u32| {
        let of = |colour: u32| (colour >> shift & 0xff) as f32;
        (of(colour) * part + of(with) * (1.0 - part)).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(16), channel(8), channel(0))
}

/// What's read on `colour`: dark on a light one.
fn ink(colour: u32) -> &'static str {
    let of = |shift: u32| (colour >> shift & 0xff) as f32;
    let bright = of(16) * 0.299 + of(8) * 0.587 + of(0) * 0.114;
    if bright > 130.0 { "#0b0c0e" } else { "#ffffff" }
}

/// How a slot is drawn.
struct Look {
    sign: Sign,
    /// Its sign's colour.
    mark: String,
    /// Its box's own colours.
    style: String,
    /// Its picture's colour, and how much of it.
    picture: (String, f32),
    /// What its button does, in words.
    words: String,
}

/// A clip is its colour: all of it while it plays, a shade of it while it's
/// still, its outline going on and off while it waits.
fn look(slot: &Slot) -> Look {
    let Some(filled) = &slot.filled else {
        let recording = slot.doing == Doing::Recording;
        let (sign, mark, words) = if slot.records.is_some() || recording {
            (Sign::Record, RED, "Record a clip here")
        } else {
            (Sign::Stop, "#34373e", "Stop this track's clip")
        };
        return Look {
            sign,
            mark: mark.into(),
            style: if recording { "background:#5b1f26;".into() } else { String::new() },
            picture: (String::new(), 0.0),
            words: words.into(),
        };
    };
    let colour = filled.colour;
    let words = format!("Launch {}", filled.name);
    let pale = mix(colour, WHITE, 0.7);
    let still = mix(colour, DARK, 0.3);
    match slot.doing {
        Doing::Playing { .. } | Doing::Recording => Look {
            sign: Sign::Launch,
            mark: ink(colour).into(),
            style: format!("background:#{colour:06x};color:{};", ink(colour)),
            picture: (ink(colour).into(), 0.3),
            words,
        },
        Doing::Queued { lit } => {
            let line = if lit { pale.clone() } else { mix(colour, DARK, 0.5) };
            Look {
                sign: Sign::Queued,
                mark: pale,
                style: format!("background:{still};box-shadow:inset 0 0 0 2px {line};"),
                picture: (format!("#{colour:06x}"), 0.6),
                words,
            }
        }
        Doing::Still => Look {
            sign: Sign::Launch,
            mark: pale,
            style: format!("background:{still};"),
            picture: (format!("#{colour:06x}"), 0.6),
            words,
        },
    }
}

/// The grid of `shown`. `onask` runs what a press asks for, `onwish` what
/// needs the song, `icon` is a track's own as the window draws it.
#[component]
pub fn ClipGridView(
    shown: ReadSignal<Shown>,
    icon: Callback<TrackId, Element>,
    onask: EventHandler<Ask>,
    onwish: EventHandler<Wish>,
) -> Element {
    let chosen = use_signal(|| None::<Chosen>);
    // Click, count, guide and references: put away until they're asked for.
    let mut guides = use_signal(|| false);
    let grid = shown.read();
    let is_shown = |column: &Column| !column.is_guide || guides();
    let guide_plays = grid.columns.iter().any(|column| column.is_guide && column.over != Over::Nothing);
    let quantize = grid.quantize;
    let is_out = grid.is_out();
    let launch = move |action| onask.call(Ask::Launch(vec![action]));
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
                Button { bar: true, disabled: !is_out, "data-clips-stop": "", title: "Every clip stops on the beat, and its track stays silent",
                    onpress: move |()| launch(ClipLaunchAction::StopClips),
                    "Stop all"
                }
                Button { bar: true, disabled: !is_out, tone: if is_out { Tone::Main } else { Tone::Plain },
                    "data-clips-back": "", title: "Every track plays its own items on the timeline again",
                    onpress: move |()| launch(ClipLaunchAction::BackToArrangement { track: None }),
                    "Back to song"
                }
                Button { bar: true, "data-clips-add": "", title: "An empty scene at the bottom",
                    onpress: move |()| onwish.call(Wish::AddScene),
                    "+ Scene"
                }
                Button { bar: true, "data-clips-here": "", title: "A new scene of what the song plays at the playhead",
                    onpress: move |()| onwish.call(Wish::SceneFromHere),
                    "Scene at playhead"
                }
                if grid.columns.iter().any(|column| column.is_guide) {
                    Button { bar: true, tone: if guides() { Tone::Main } else { Tone::Plain }, aria_pressed: "{guides}",
                        "data-clips-guides": "", title: "Show the click, the count, the guide and the references, after the other tracks",
                        onpress: move |()| guides.toggle(),
                        if guide_plays && !guides() {
                            SignOf { sign: Sign::Stop, colour: AMBER }
                        }
                        "Guides"
                    }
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
                        for column in grid.columns.iter().filter(|column| is_shown(column)) {
                            TrackCell { key: "{column.track.0}", column: column.clone(), icon, onask }
                        }
                    }
                    for line in &grid.rows {
                        div { key: "{line.scene.id.0}", class: "clip-row",
                            for (column, slot) in grid.columns.iter().zip(&line.slots).filter(|(column, _)| is_shown(column)) {
                                if slot.tracks.is_empty() {
                                    div { key: "{slot.track.0}", class: "clip-cell clip-open", style: "background:{mix(column.colour, DARK, 0.12)};" }
                                } else {
                                    SlotCell { key: "{slot.track.0}", slot: slot.clone(), chosen, onask }
                                }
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
            button { class: "clip-go", r#type: "button", "data-scene-go": "{id.0}", aria_label: "Launch {words}", title: "Launch {words}",
                onclick: move |_| onask.call(Ask::Launch(vec![ClipLaunchAction::LaunchScene { scene: id }])),
                SignOf { sign: Sign::Launch, colour: "#e8e9ec" }
            }
            button { class: "clip-name", r#type: "button", "data-scene": "{id.0}", title: "{words}",
                onclick: move |_| chosen.set(this),
                "{words}"
            }
        }
    }
}

/// A track over its column: its icon (a folder's opens and shuts it), its
/// name, and its way to stop or back to the song while there is one.
#[component]
fn TrackCell(column: Column, icon: Callback<TrackId, Element>, onask: EventHandler<Ask>) -> Element {
    let track = column.track;
    let name = &column.name;
    let class = if column.tracks.is_empty() {
        "clip-cell clip-open"
    } else {
        "clip-cell"
    };
    let (sign, colour, words) = match column.over {
        Over::Stop { plays } => (Sign::Stop, if plays { AMBER } else { QUIET }, "Stop"),
        Over::Back | Over::Nothing => (Sign::Launch, QUIET, "Back to the song:"),
    };
    let ask = over_pressed(&column);
    rsx! {
        div { class, "data-column": "{track.0}", style: "box-shadow:inset 0 2px 0 #{column.colour:06x};",
            if let Some(shut) = column.shut {
                button { class: "clip-go", r#type: "button", "data-column-fold": "{track.0}", aria_expanded: "{!shut}",
                    aria_label: if shut { "Open {name}" } else { "Shut {name}" },
                    title: if shut { "Open {name}: a column for each of its tracks" } else { "Shut {name}: one column" },
                    style: "color:{mix(column.colour, WHITE, 0.7)};",
                    onclick: move |_| onask.call(Ask::Fold(track, !shut)),
                    {icon.call(track)}
                }
            } else {
                span { class: "clip-icon", style: "color:{mix(column.colour, WHITE, 0.7)};", {icon.call(track)} }
            }
            if !column.tracks.is_empty() {
                span { class: "clip-track", title: "{name}", "{name}" }
            }
            if let Some(ask) = ask {
                button { class: "clip-go", r#type: "button", "data-track-out": "{track.0}", aria_label: "{words} {name}", title: "{words} {name}",
                    onclick: move |_| onask.call(ask.clone()),
                    SignOf { sign, colour }
                }
            }
        }
    }
}

#[component]
fn SlotCell(slot: Slot, chosen: Signal<Option<Chosen>>, onask: EventHandler<Ask>) -> Element {
    let this = Some(Chosen::Slot(slot.track, slot.scene));
    let at = format!("{}:{}", slot.track.0, slot.scene.0);
    let look = look(&slot);
    let state = match slot.doing {
        Doing::Still => "",
        Doing::Playing { .. } => "playing",
        Doing::Queued { .. } => "queued",
        Doing::Recording => "recording",
    };
    let is_chosen = if chosen() == this { " chosen" } else { "" };
    let name = match (&slot.filled, slot.doing) {
        (_, Doing::Recording) => "Recording",
        (Some(filled), _) => filled.name.as_str(),
        (None, _) => "",
    };
    let picture = slot.filled.as_ref().and_then(|filled| filled.picture.clone());
    let (colour, much) = look.picture;
    let ask = pressed(&slot);
    rsx! {
        div { class: "clip-cell{is_chosen}", style: "{look.style}", "data-slot-is": "{state}",
            if let Some(picture) = picture {
                svg { class: "clip-picture", view_box: "0 0 {picture::WIDE} {picture::TALL}", preserve_aspect_ratio: "none",
                    style: "opacity:{much};",
                    path { d: "{picture}", fill: "{colour}" }
                }
            }
            if let Doing::Playing { percent } = slot.doing {
                div { class: "clip-through", style: "left:{percent}%;background:{look.mark};" }
            }
            button { class: "clip-go", r#type: "button", "data-slot-go": "{at}", aria_label: "{look.words}", title: "{look.words}",
                onclick: move |_| onask.call(ask.clone()),
                SignOf { sign: look.sign, colour: look.mark.clone() }
            }
            button { class: "clip-name", r#type: "button", "data-slot": "{at}", aria_label: if name.is_empty() { "Empty slot" } else { name }, title: "{name}",
                onclick: move |_| chosen.set(this),
                "{name}"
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
                        Follows { slot: slot.clone(), now: filled.clips.first().and_then(|clip| clip.follow), onask }
                    }
                    Button { bar: true, "data-slot-fill": "", title: "Put the item selected on this track here",
                        onpress: {
                            let slot = slot.clone();
                            move |()| onwish.call(Wish::Fill(slot.clone()))
                        },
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
