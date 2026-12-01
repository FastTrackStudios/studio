//! The chart view: the engraved page, edited on the page in four input
//! modes, MuseScore's (keyflow-lang's note input): **Normal** (select,
//! move, type a chord symbol, delete), **by note name** (N: a duration,
//! then a letter), **by duration** (Shift+N: the pitch, then the
//! duration) and **via syntax** (Ctrl+T: Keyflow's text typed at the
//! cursor). A whole chart is still read and written as `.kf` (import,
//! export); there is no second, synced text pane.
//!
//! What draws what (#945, the decision): the engraver owns the music's
//! geometry; the look's pages draw everything else. The paper is the
//! page `notation.paper`, whose slot `engraving` the engraver's page fills;
//! the selection, the caret, what is being typed, the bar playing and the
//! status line are the pages `notation.selection`, `notation.caret`,
//! `notation.typing`, `notation.playing` and `notation.status`, placed on
//! the published geometry. A theme restyles
//! all of it except where a notehead sits; a page a pack lacks is FTS's.
//!
//! - [`engraving`]: the chart engraved, and its geometry.
//! - [`geometry`]: the published shape (#1138's).
//! - [`gesture`]: Normal mode's presses and keys, pure functions.
//! - [`modes`]: the input modes, on keyflow-lang's note input; [`keys`]
//!   their keys.

pub mod engraving;
pub mod geometry;
pub mod gesture;
pub mod keys;
pub mod modes;

use std::cell::RefCell;
use std::rc::Rc;

use ::theme::look::Look;
use ::theme::pages::Values;
use chart::{ChartAction, ChartPage};
use dioxus::prelude::*;
use keyflow_lang::edit::Mode;

use crate::engraving::{Engraved, engrave};
use crate::geometry::{Anchor, Point, Rect};
use crate::gesture::{Editing, Held, Selected};
use crate::modes::{Input, Model};

/// The names scripts and the showcase find things by (the same names the
/// retired bars-and-chords view had, where the thing is still there).
pub const POINTING: &[(&str, &str)] = &[
    ("the chart", "[data-engraved-page]"),
    ("the engraved page", "[data-engraved-page]"),
    ("the status line", "[data-notation-status]"),
    ("the page's press layer", "[data-engraved-press]"),
    ("bar {bar} of the chart", "[data-kind=bar][data-bar={bar}]"),
    ("beat {beat} of bar {bar}", "[data-kind=beat][data-bar={bar}][data-beat={beat}]"),
    ("the chord on beat {beat} of bar {bar}", "[data-kind=chord][data-bar={bar}][data-beat={beat}]"),
    ("the heading of section {section}", "[data-kind=section][data-section={section}]"),
    ("the {name} heading", "[data-kind=section][data-name={name}]"),
    ("the bar playing", "[data-overlay=notation-playing]"),
    ("the bar selected", "[data-overlay=notation-selection]"),
];

/// The kinds of anchor a press can land on.
const PRESSABLE: &[&str] = &["bar", "beat", "chord", "rest", "cue", "text", "dynamic", "mark", "section", "lyrics"];

/// The status line's height, pixels.
const STATUS_H: f64 = 24.0;

/// The page's margin in its scroller, pixels.
const MARGIN: f64 = 16.0;

/// The chart view of `text` (the chart as `.kf`, read from the chart
/// item), edited in the input modes: every change to the chart goes to
/// `execute` as a [`ChartAction`]. `page` is the same chart as the chart's
/// page reads it (bar numbers, beats, what's pushed).
#[component]
pub fn EngravedPage(
    text: String,
    page: ChartPage,
    execute: Callback<ChartAction, Result<(), String>>,
    /// A count of the chart's changes: the geometry's revision.
    #[props(default)]
    revision: u64,
    /// The width it has, pixels: the printed page is fitted to it (never
    /// above 100%), or on a narrow screen the chart is laid out again at
    /// that width (`engraving::Room`). None draws the page at 100%.
    #[props(default)]
    width: Option<f32>,
    /// Where the song is, seconds (negative: nowhere): the bar playing is
    /// lit and the page follows it, as a Music Stand does.
    #[props(default = -1.0)]
    playhead: f64,
    /// Told the time a pressed bar plays at: the song goes there.
    #[props(default)]
    onseek: Option<EventHandler<f64>>,
) -> Element {
    let look = ::theme::current::use_look();
    let mut editing = use_signal(Editing::default);
    let mut input = use_signal(Input::default);
    let mut said = use_signal(|| None::<String>);
    // A section's label pressed, until the release: dropped on another's,
    // the section moves there.
    let mut held_label = use_signal(|| None::<String>);
    let mut scroller: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    // The page, to take the keys: focused when it mounts and on every press.
    let mut root: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let focus = move || {
        if let Some(root) = root.peek().clone() {
            spawn(async move {
                // A page that can't take focus keeps the keys where they are.
                let _ = root.set_focus(true).await;
            });
        }
    };
    // The last engraving that worked: a text that doesn't read yet keeps it
    // on screen (the page never vanishes mid-thought).
    let last = use_hook(|| Rc::new(RefCell::new(None::<Rc<Engraved>>)));
    let room = width.map_or(engraving::Room::FULL, |width| engraving::Room::for_width(f64::from(width) - 2.0 * MARGIN));
    let engraved = use_memo(use_reactive((&text, &revision, &room), move |(text, revision, room)| engrave(&text, revision, room).map(Rc::new)));
    let model = use_memo(use_reactive((&text,), move |(text,)| Model::read(&text).ok().map(Rc::new)));
    let (shown, problem) = match &*engraved.read() {
        Ok(fresh) => {
            *last.borrow_mut() = Some(fresh.clone());
            (Some(fresh.clone()), None)
        }
        Err(why) => (last.borrow().clone(), Some(why.clone())),
    };
    let Some(shown) = shown else {
        return rsx! {
            div { "data-engraved-page": "none", style: "padding:16px;", {problem.clone().unwrap_or_default()} }
        };
    };
    let geometry = Rc::new(shown.geometry.clone());
    let now = editing.read().clone();
    let entering = input.read().clone();
    let read = model.read().clone();
    let status = match (said.read().clone(), &problem, &read) {
        (Some(why), _, _) => why,
        (None, Some(why), _) => format!("Doesn't read: {why}"),
        (None, None, Some(model)) if entering.mode().is_input() => modes::status(model, &entering),
        (None, None, _) => format!("Normal mode · {}", gesture::status(&now)),
    };
    // What one input does, and its edit sent: the one way anything here
    // changes the chart.
    let mut run = move |step: modes::Step| {
        if *input.peek() != step.input {
            input.set(step.input);
        }
        let refused = step.action.and_then(|action| execute.call(action).err());
        said.set(refused.or(step.said));
    };
    let keyed = (page.clone(), read.clone());
    let pressing = (geometry.clone(), read.clone(), page.clone());
    let releasing = geometry.clone();
    // The bar playing, lit, and where the page scrolls to keep it in view.
    let playing = page.playing(playhead).and_then(|bar| geometry.get(&format!("bar:{}", bar.number))).map(|a| a.rect);
    let follow = playing.map(|rect| (rect.y - 120.0).max(0.0) as i64);
    use_effect(use_reactive!(|follow| {
        let (Some(y), Some(data)) = (follow, scroller.peek().clone()) else { return };
        spawn(async move {
            // A view that can't scroll stays where it is.
            let _ = data.scroll(dioxus::html::geometry::PixelsVector2D::new(0.0, y as f64), ScrollBehavior::Instant).await;
        });
    }));
    rsx! {
        div {
            "data-engraved-page": "{entering.mode().name()}",
            tabindex: 0,
            style: "position:relative; width:100%; height:100%; min-height:0; display:flex; flex-direction:column; outline:none;",
            onmounted: move |event: MountedEvent| {
                root.set(Some(event.data()));
                focus();
            },
            onkeydown: move |event: KeyboardEvent| {
                let held = held_of(&event.modifiers());
                let key = event.key().to_string();
                event.prevent_default();
                // Into an input mode from a selection: the input starts there.
                let mut entering = input.peek().clone();
                if !entering.mode().is_input()
                    && let Some((bar, beat)) = start_of(editing.peek().selected, &keyed.0)
                {
                    entering.state.cursor = keyflow_lang::edit::Pos { bar: bar as usize - 1, tick: beat };
                }
                // Something typed takes every key until it's put or dropped.
                let typing = editing.peek().typing.is_some();
                if let Some(step) = keyed.1.as_deref().filter(|_| !typing).and_then(|model| modes::key(model, &entering, &key, held)) {
                    run(step);
                    return;
                }
                let out = gesture::key(&keyed.0, &editing.peek(), &key, held);
                if *editing.peek() != out.editing {
                    editing.set(out.editing);
                }
                said.set(out.action.and_then(|action| execute.call(action).err()));
            },
            {status_line(&look, &status)}
            div {
                style: "flex:1 1 0; min-height:0; overflow:auto; position:relative;",
                onmounted: move |event: MountedEvent| scroller.set(Some(event.data())),
                div {
                    style: "position:relative; margin:{MARGIN}px auto; width:{shown.geometry.size.0}px; height:{shown.geometry.size.1}px;",
                    for (n, sheet) in shown.pages.iter().enumerate() {
                        div {
                            key: "{n}",
                            style: "position:absolute; left:0; top:{sheet.top}px; width:{sheet.width}px; height:{sheet.height}px; line-height:0; pointer-events:none;",
                            dangerous_inner_html: paper(&look, sheet),
                        }
                    }
                    if let Some(rect) = playing {
                        {overlay(&look, "notation.playing", rect, &Values::new(), "playing")}
                    }
                    if !entering.mode().is_input() {
                        for bar in now.selected.bars() {
                            if let Some(anchor) = geometry.get(&format!("bar:{bar}")) {
                                {overlay(&look, "notation.selection", anchor.rect, &Values::new().flag("person.is_me", true), &anchor.id)}
                            }
                        }
                    }
                    if let Some(caret) = caret_of(&geometry, &now, &entering) {
                        {overlay(&look, "notation.caret", caret, &Values::new().flag("typing", now.typing.is_some() || entering.mode().is_input()), "caret")}
                        if let Some(typed) = typing_of(&now, &entering) {
                            {overlay(&look, "notation.typing", Rect { x: caret.x, y: caret.y - 30.0, w: 60.0_f64.max(9.0 * typed.chars().count() as f64 + 24.0), h: 26.0 }, &Values::new().text("typed", &typed), "typing")}
                        }
                    }
                    // What scripts find a thing by; the pointer passes through.
                    for anchor in pressable(&geometry) {
                        div {
                            key: "{anchor.id}",
                            "data-anchor": "{anchor.id}",
                            "data-kind": "{anchor.kind}",
                            "data-bar": named_number(&anchor, if anchor.kind == "bar" { "number" } else { "bar" }),
                            "data-beat": named_number(&anchor, "beat"),
                            "data-section": named_number(&anchor, "section"),
                            "data-name": if anchor.kind == "section" { page.sections.get((anchor.num("section") as usize).wrapping_sub(1)).map_or(String::new(), |s| s.name.clone()) } else { String::new() },
                            style: "position:absolute; left:{anchor.rect.x}px; top:{anchor.rect.y}px; width:{anchor.rect.w}px; height:{anchor.rect.h}px; pointer-events:none;",
                        }
                    }
                    // One layer over the page takes every press, and the
                    // published geometry says what is under it.
                    div {
                        "data-engraved-press": "",
                        style: "position:absolute; left:0; top:0; width:100%; height:100%; cursor:pointer;",
                        onmousedown: move |event: MouseEvent| {
                            focus();
                            let at = event.element_coordinates();
                            let held = held_of(&event.modifiers());
                            let under: Vec<String> = pressing.0.at(Point { x: at.x, y: at.y }).into_iter().filter(|a| PRESSABLE.contains(&a.kind.as_str())).map(|a| a.id.clone()).collect();
                            let entering = input.peek().clone();
                            if entering.mode().is_input() {
                                let place = under.iter().find_map(|id| pressing.0.get(id)).filter(|a| a.num("bar") > 0.0 || a.kind == "bar");
                                if let (Some(model), Some(anchor)) = (pressing.1.as_deref(), place) {
                                    let bar = if anchor.kind == "bar" { anchor.num("number") } else { anchor.num("bar") } as u32;
                                    if let Some(step) = modes::press(model, &entering, modes::pos(bar, anchor.num("tick") as i32)) {
                                        run(step);
                                    }
                                }
                                return;
                            }
                            let ids: Vec<&str> = under.iter().map(String::as_str).collect();
                            let next = gesture::press(&pressing.0, &editing.peek(), &ids, held);
                            said.set(None);
                            // A pressed bar: the song goes there.
                            if let (Some(onseek), Some(bar)) = (onseek, next.selected.bar().filter(|_| !held.shift))
                                && let Some((start, _)) = pressing.2.bar(bar).and_then(|b| b.plays.first())
                            {
                                onseek.call(*start);
                            }
                            held_label.set(ids.iter().find(|id| id.starts_with("section:")).map(|id| (*id).to_owned()));
                            editing.set(next);
                        },
                        onmouseup: move |event: MouseEvent| {
                            let Some(from) = held_label.peek().clone() else { return };
                            held_label.set(None);
                            let at = event.element_coordinates();
                            let under: Vec<String> = releasing.at(Point { x: at.x, y: at.y }).into_iter().map(|a| a.id.clone()).collect();
                            let ids: Vec<&str> = under.iter().map(String::as_str).collect();
                            if let Some(action) = gesture::drop(&releasing, &from, &ids) {
                                editing.set(Editing::default());
                                said.set(execute.call(action).err());
                            }
                        },
                    }
                }
            }
        }
    }
}

/// An anchor's number field as a data attribute: `3`, `2.5`, or nothing.
fn named_number(anchor: &Anchor, name: &str) -> String {
    let n = anchor.num(name);
    match n {
        n if n <= 0.0 => String::new(),
        n if n.fract().abs() < 1e-6 => format!("{}", n as i64),
        n => format!("{n:.2}").trim_end_matches('0').to_owned(),
    }
}

/// The keys held, as the input modes read them.
fn held_of(modifiers: &Modifiers) -> Held {
    Held { shift: modifiers.shift(), ctrl: modifiers.ctrl() || modifiers.meta(), alt: modifiers.alt() }
}

/// Where an input mode entered from `selected` starts: its bar (from 1)
/// and the tick of its beat (keyflow's 384 a whole).
fn start_of(selected: Selected, page: &ChartPage) -> Option<(u32, u32)> {
    let (bar, beat) = match selected {
        Selected::Nothing | Selected::Section(_) => return None,
        Selected::Beat { bar, beat } => (bar, beat),
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => (bar, 1),
    };
    let per_beat = page.bar(bar).map_or(96, chart::PageBar::beat_ticks);
    Some((bar, (beat - 1) * per_beat))
}

/// Where the caret is: the input's cursor in an input mode, else the
/// selected beat, or where something is typed (a bar, a section's label).
fn caret_of(geometry: &geometry::Geometry, editing: &Editing, input: &Input) -> Option<Rect> {
    if input.mode().is_input() {
        let (bar, tick) = modes::place(input.state.cursor);
        return slot_at(geometry, bar, |slot| slot.num("tick") >= f64::from(tick) - 1e-6);
    }
    match (editing.selected, editing.typing.is_some()) {
        (Selected::Beat { bar, beat }, _) => slot_at(geometry, bar, |slot| slot.num("beat") >= f64::from(beat) - 1e-6),
        (Selected::Bar(bar), true) => slot_at(geometry, bar, |_| true),
        (Selected::Section(n), true) => geometry.get(&format!("section:{n}")).map(|a| a.rect),
        _ => None,
    }
}

/// What is being typed: a chord symbol in Normal mode, the syntax in the
/// syntax mode.
fn typing_of(editing: &Editing, input: &Input) -> Option<String> {
    match input.mode() {
        Mode::Syntax => Some(input.typed.clone()),
        mode if mode.is_input() => None,
        _ => editing.typing.as_ref().map(|typed| typed.text.clone()),
    }
}

/// The first beat slot of bar `bar` that `from` keeps, else its last, else
/// the bar.
fn slot_at(geometry: &geometry::Geometry, bar: u32, from: impl Fn(&Anchor) -> bool) -> Option<Rect> {
    let parent = format!("bar:{bar}");
    let mut slots: Vec<&Anchor> = geometry.of_kind("beat").filter(|a| a.parent.as_deref() == Some(parent.as_str())).collect();
    slots.sort_by(|a, b| a.num("tick").total_cmp(&b.num("tick")));
    slots.iter().find(|a| from(a)).or(slots.last()).map(|a| a.rect).or_else(|| geometry.get(&parent).map(|a| a.rect))
}

/// The anchors a press lands on, largest kind first.
fn pressable(geometry: &geometry::Geometry) -> Vec<Anchor> {
    PRESSABLE.iter().flat_map(|kind| geometry.of_kind(kind).cloned()).collect()
}

/// The paper (`notation.paper`) with the engraving over its slot
/// `engraving`; a white sheet when no pack draws the paper. The slot is
/// painted onto the page's canvas by its owner; until the engraver paints
/// through a canvas (#1139), its page is placed over the slot's box.
fn paper(look: &Look, sheet: &engraving::Page) -> String {
    let drawn = look.pages.draw("notation.paper", (sheet.width, sheet.height), &Values::new(), "paper", look.chrome.text, &mut |_, _| {});
    match drawn {
        Some(drawn) => match drawn.slots.iter().find(|(name, _)| name == "engraving") {
            Some((_, at)) => format!(
                "<div style=\"position:relative; width:{w}px; height:{h}px;\"><div style=\"position:absolute; inset:0;\">{paper}</div><div style=\"position:absolute; left:{x}px; top:{y}px;\">{music}</div></div>",
                w = sheet.width,
                h = sheet.height,
                paper = drawn.svg,
                x = at.x0,
                y = at.y0,
                music = placed(&sheet.svg, 0.0, 0.0, at.width(), at.height()),
            ),
            None => drawn.svg,
        },
        None => format!("<div style=\"background:#ffffff; width:{}px; height:{}px;\">{}</div>", sheet.width, sheet.height, sheet.svg),
    }
}

/// An engraved page's `<svg>` placed in a slot: at `x, y`, `width` ×
/// `height`, its view box kept (so it scales to the slot).
fn placed(svg: &str, x: f64, y: f64, width: f64, height: f64) -> String {
    let Some(open) = svg.find("<svg") else { return String::new() };
    let close = svg[open..].find('>').map_or(svg.len(), |at| open + at);
    let mut head = svg[open..close].to_owned();
    for (name, value) in [("width", width), ("height", height)] {
        let key = format!(" {name}=\"");
        if let Some(at) = head.find(&key) {
            let start = at + key.len();
            let end = head[start..].find('"').map_or(head.len(), |e| start + e);
            head.replace_range(start..end, &format!("{value:.2}"));
        }
    }
    head.push_str(&format!(" x=\"{x:.2}\" y=\"{y:.2}\""));
    // An XML prolog can't sit inside another SVG.
    format!("{}{}", head, &svg[close..])
}

/// A page of the look over `rect` (the pointer passing through).
fn overlay(look: &Look, role: &str, rect: Rect, values: &Values, key: &str) -> Element {
    let Some(drawn) = look.pages.draw(role, (rect.w, rect.h), values, key, look.chrome.text, &mut |_, _| {}) else {
        return rsx! {};
    };
    rsx! {
        div {
            key: "{role}-{key}",
            "data-overlay": role.replace('.', "-"),
            style: "position:absolute; left:{rect.x}px; top:{rect.y}px; width:{rect.w}px; height:{rect.h}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// The status line (`notation.status`): where the selection is, what is
/// being typed, or why an edit was refused.
fn status_line(look: &Look, text: &str) -> Element {
    let drawn = look.pages.draw("notation.status", (1600.0, STATUS_H), &Values::new().text("status.text", text), "status", look.chrome.text, &mut |_, _| {});
    rsx! {
        div {
            "data-notation-status": "{text}",
            style: "flex:0 0 auto; height:{STATUS_H}px; overflow:hidden; line-height:0;",
            if let Some(drawn) = drawn {
                div { dangerous_inner_html: "{drawn.svg}" }
            } else {
                div { style: "line-height:{STATUS_H}px; padding:0 8px; font-size:12px;", "{text}" }
            }
        }
    }
}
