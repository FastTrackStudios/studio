//! The engraved page as an editor: the chart engraved (the engraver lays
//! the music out, print equals screen), every bar, beat and chord on it
//! published as geometry with a stable id, and pressing and typing on it
//! editing the chart through the chart's own actions.
//!
//! What draws what (#945, the decision): the engraver owns the music's
//! geometry; the look's pages draw everything else. The paper is the
//! page `notation.paper`, whose slot `engraving` the engraver's page fills;
//! the selection, the caret, the chord being typed and the status line are
//! the pages `notation.selection`, `notation.caret`, `notation.typing` and
//! `notation.status`, placed on the published geometry. A theme restyles
//! all of it except where a notehead sits; a page a pack lacks is FTS's.
//!
//! - [`engraving`]: the chart engraved, and its geometry.
//! - [`geometry`]: the published shape (#1138's).
//! - [`gesture`]: every press and key as a pure function.

pub mod engraving;
pub mod geometry;
pub mod gesture;

use std::cell::RefCell;
use std::rc::Rc;

use ::theme::look::Look;
use ::theme::pages::Values;
use chart::{ChartAction, ChartPage};
use dioxus::prelude::*;

use crate::engraving::{Engraved, engrave};
use crate::geometry::{Anchor, Rect};
use crate::gesture::{Editing, Held, Selected};

/// The names scripts and the showcase find things by.
pub const POINTING: &[(&str, &str)] = &[
    ("the engraved page", "[data-engraved-page]"),
    ("the status line", "[data-notation-status]"),
];

/// The kinds of anchor a press can land on, largest first (so a smaller
/// one, drawn later, is on top).
const PRESSABLE: &[&str] = &["bar", "beat", "chord", "rest", "cue", "text", "dynamic", "mark", "section", "lyrics"];

/// The status line's height, pixels.
const STATUS_H: f64 = 24.0;

/// The engraved page of `text` (the chart as `.kf`, read from the chart
/// item), editable: a press selects, keys move and type, and every change
/// to the chart goes to `execute` as a [`ChartAction`]. `page` is the same
/// chart as the chart view reads it (bar numbers, beats, what's pushed).
#[component]
pub fn EngravedPage(
    text: String,
    page: ChartPage,
    execute: Callback<ChartAction, Result<(), String>>,
    /// A count of the chart's changes: the geometry's revision.
    #[props(default)]
    revision: u64,
    /// Told the source line (from 1) of what a press landed on, when it
    /// has one: the text mode puts its caret there.
    #[props(default)]
    on_line: Option<EventHandler<u32>>,
) -> Element {
    let look = ::theme::current::use_look();
    let mut editing = use_signal(Editing::default);
    let mut refused = use_signal(|| None::<String>);
    // The last engraving that worked: a text that doesn't read yet keeps it
    // on screen (the page never vanishes mid-thought).
    let last = use_hook(|| Rc::new(RefCell::new(None::<Rc<Engraved>>)));
    let engraved = use_memo(use_reactive((&text, &revision), move |(text, revision)| engrave(&text, revision).map(Rc::new)));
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
    let status = match (refused.read().clone(), &problem) {
        (Some(why), _) => why,
        (None, Some(why)) => format!("Doesn't read: {why}"),
        (None, None) => gesture::status(&now),
    };
    let keyed = (page.clone(), execute);
    let pressing = geometry.clone();
    rsx! {
        div {
            "data-engraved-page": "",
            tabindex: 0,
            style: "position:relative; width:100%; height:100%; min-height:0; display:flex; flex-direction:column; outline:none;",
            onkeydown: move |event: KeyboardEvent| {
                let held = Held { shift: event.modifiers().shift(), ctrl: event.modifiers().ctrl() || event.modifiers().meta() };
                let out = gesture::key(&keyed.0, &editing.peek(), &event.key().to_string(), held);
                event.prevent_default();
                if *editing.peek() != out.editing {
                    editing.set(out.editing);
                }
                if let Some(action) = out.action {
                    refused.set(keyed.1.call(action).err());
                }
            },
            {status_line(&look, &status)}
            div { style: "flex:1 1 0; min-height:0; overflow:auto; position:relative;",
                div {
                    style: "position:relative; margin:16px auto; width:{shown.geometry.size.0}px; height:{shown.geometry.size.1}px;",
                    for (n, sheet) in shown.pages.iter().enumerate() {
                        div {
                            key: "{n}",
                            style: "position:absolute; left:0; top:{sheet.top}px; width:{sheet.width}px; height:{sheet.height}px; line-height:0;",
                            onmousedown: move |_| editing.set(Editing::default()),
                            dangerous_inner_html: paper(&look, sheet),
                        }
                    }
                    for bar in now.selected.bars() {
                        if let Some(anchor) = geometry.get(&format!("bar:{bar}")) {
                            {overlay(&look, "notation.selection", anchor.rect, &Values::new().flag("person.is_me", true), &anchor.id)}
                        }
                    }
                    if let Some(caret) = caret(&geometry, now.selected) {
                        {overlay(&look, "notation.caret", caret, &Values::new().flag("typing", now.typing.is_some()), "caret")}
                    }
                    if let (Some(typed), Some(caret)) = (&now.typing, caret(&geometry, now.selected)) {
                        {overlay(&look, "notation.typing", Rect { x: caret.x, y: caret.y - 30.0, w: 120.0, h: 26.0 }, &Values::new().text("typed", typed), "typing")}
                    }
                    for anchor in pressable(&geometry) {
                        div {
                            key: "{anchor.id}",
                            "data-anchor": "{anchor.id}",
                            "data-kind": "{anchor.kind}",
                            style: "position:absolute; left:{anchor.rect.x}px; top:{anchor.rect.y}px; width:{anchor.rect.w}px; height:{anchor.rect.h}px; cursor:pointer;",
                            onmousedown: {
                                let (geometry, id) = (pressing.clone(), anchor.id.clone());
                                move |event: MouseEvent| {
                                    event.stop_propagation();
                                    let held = Held { shift: event.modifiers().shift(), ctrl: event.modifiers().ctrl() || event.modifiers().meta() };
                                    let next = gesture::press(&geometry, &editing.peek(), &[id.as_str()], held);
                                    refused.set(None);
                                    editing.set(next);
                                    let line = geometry.get(&id).map_or(0.0, |anchor| anchor.num("line"));
                                    if let Some(on_line) = on_line.filter(|_| line > 0.0) {
                                        on_line.call(line as u32);
                                    }
                                }
                            },
                        }
                    }
                }
            }
        }
    }
}

/// The anchors a press lands on, largest kind first.
fn pressable(geometry: &geometry::Geometry) -> Vec<Anchor> {
    PRESSABLE.iter().flat_map(|kind| geometry.of_kind(kind).cloned()).collect()
}

/// Where the caret is: the selected beat's slot (the first slot on or
/// after the beat), else nothing.
fn caret(geometry: &geometry::Geometry, selected: Selected) -> Option<Rect> {
    let Selected::Beat { bar, beat } = selected else { return None };
    let parent = format!("bar:{bar}");
    let slots: Vec<&Anchor> = geometry.of_kind("beat").filter(|a| a.parent.as_deref() == Some(parent.as_str())).collect();
    let on = slots.iter().filter(|a| a.num("beat") >= f64::from(beat) - 1e-6).min_by(|a, b| a.num("beat").total_cmp(&b.num("beat")));
    on.or(slots.last()).map(|a| a.rect).or_else(|| geometry.get(&parent).map(|a| a.rect))
}

/// The paper (`notation.paper`) with the engraving in its slot; a white
/// sheet when no pack draws the paper.
fn paper(look: &Look, sheet: &engraving::Page) -> String {
    let drawn = look.pages.draw("notation.paper", (sheet.width, sheet.height), &Values::new(), "paper", look.chrome.text, &mut |slot, at| {
        if slot == "engraving" { placed(&sheet.svg, at.x0, at.y0, at.width(), at.height()) } else { String::new() }
    });
    match drawn {
        Some(drawn) if drawn.slots.iter().any(|(name, _)| name == "engraving") => drawn.svg,
        _ => format!("<div style=\"background:#ffffff; width:{}px; height:{}px;\">{}</div>", sheet.width, sheet.height, sheet.svg),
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
    let Some(drawn) = look.pages.draw(role, (rect.w, rect.h), values, key, look.chrome.text, &mut |_, _| String::new()) else {
        return rsx! {};
    };
    rsx! {
        div {
            key: "{role}-{key}",
            "data-overlay": "{role}",
            style: "position:absolute; left:{rect.x}px; top:{rect.y}px; width:{rect.w}px; height:{rect.h}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// The status line (`notation.status`): where the selection is, what is
/// being typed, or why an edit was refused.
fn status_line(look: &Look, text: &str) -> Element {
    let drawn = look.pages.draw("notation.status", (1600.0, STATUS_H), &Values::new().text("status.text", text), "status", look.chrome.text, &mut |_, _| String::new());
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
