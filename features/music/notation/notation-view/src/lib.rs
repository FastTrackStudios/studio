//! The chart view: the engraved master rhythm chart, edited on the page in
//! four input modes, MuseScore's (keyflow-lang's note input): **Normal**
//! (select, move, type a chord symbol, a key, words, rename and move
//! sections, delete), **by note name** (N: a duration, then a letter),
//! **by duration** (Shift+N: the pitch, then the duration) and **via
//! syntax** (Ctrl+T: Keyflow's text typed at the cursor). A whole chart is
//! still read and written as `.kf` (import, export); there is no second,
//! synced text pane. It is also the performer's Music Stand: the bar
//! playing is lit and followed, a press on a bar seeks there.
//!
//! What draws what (#945, the decision): the engraver owns the music's
//! geometry; the look's pages draw everything else. The paper is the
//! page `notation.paper` (its slot `engraving` the engraver's page); the
//! bar playing and the status line are `notation.playing` and
//! `notation.status`; the selection, the caret and what is typed are the
//! chart tool's marks (`notation.selection`, `notation.caret`,
//! `notation.typing`), drawn by the tool host on the published geometry.
//! A theme restyles all of it except where a notehead sits.
//!
//! Editing goes through the shared tool interface (#1138): the page
//! publishes `tool::Geometry`, its tools ([`tools::ChartTool`],
//! `keyflow.chart`) are mounted in a `tool_host` host, and what they
//! commit is the chart's actions.
//!
//! - [`engraving`]: the chart engraved, and its geometry.
//! - [`tools`]: the chart's tool; [`gesture`] (Normal mode) and [`modes`]
//!   (the note input modes, on keyflow-lang's) are its pure steps, [`keys`]
//!   their keys.

pub mod engraving;
pub mod gesture;
pub mod keys;
pub mod modes;
pub mod tools;

use std::cell::RefCell;
use std::rc::Rc;

use ::theme::look::Look;
use ::theme::pages::Values;
use chart::{ChartAction, ChartPage};
use dioxus::prelude::*;
use tool::{Anchor, Geometry, Point, Profile, Rect};
use tool_host::host::{Host, Raw};

use crate::engraving::{Engraved, engrave};
use crate::modes::Model;
use crate::tools::{ChartTool, Context, PRESSABLE, Shared};

/// The names scripts and the showcase find things by (the same names the
/// retired bars-and-chords view had, where the thing is still there).
pub const POINTING: &[(&str, &str)] = &[
    ("the chart", "[data-engraved-page]"),
    ("the engraved page", "[data-engraved-page]"),
    ("the status line", "[data-notation-status]"),
    ("the page's press layer", "[data-engraved-press]"),
    ("bar {bar} of the chart", "[data-kind=bar][data-bar={bar}]"),
    ("the number of bar {bar}", "[data-kind=measure-number][data-bar={bar}]"),
    ("beat {beat} of bar {bar}", "[data-kind=beat][data-bar={bar}][data-beat={beat}]"),
    ("the chord on beat {beat} of bar {bar}", "[data-kind=chord][data-bar={bar}][data-beat={beat}]"),
    ("the heading of section {section}", "[data-kind=section][data-section={section}]"),
    ("the {name} heading", "[data-kind=section][data-name={name}]"),
    ("the bar playing", "[data-overlay=notation-playing]"),
];

/// The status line's height, pixels.
const STATUS_H: f64 = 24.0;

/// The page's margin in its scroller, pixels.
const MARGIN: f64 = 16.0;

/// The tool profile: a press on anything the chart publishes takes up the
/// chart's tool, whatever keys are held. A theme's profile goes over it.
pub fn profile() -> Profile {
    let mut picks = Vec::new();
    for over in PRESSABLE.iter().copied().chain(["page"]) {
        for (shift, ctrl, alt, meta) in [(false, false, false, false), (true, false, false, false), (false, true, false, false), (false, false, true, false), (false, false, false, true)] {
            picks.push(tool::Pick { over: over.into(), held: tool::Held { shift, ctrl, alt, meta }, tool: tools::ID.into() });
        }
    }
    Profile { name: "keyflow".into(), picks }
}

/// The chart view's tools and what they work over, made once.
#[derive(Clone)]
struct Tools {
    host: Rc<RefCell<Host<ChartAction>>>,
    context: Shared,
    /// The same tool, for the keys the host doesn't route while no tool
    /// holds the input (see [`tools`]).
    keyboard: Rc<RefCell<ChartTool>>,
}

impl Tools {
    /// The selection, what is typed and the input mode: what a key the
    /// chart uses changes.
    fn state(&self) -> (gesture::Editing, modes::Input) {
        let context = self.context.borrow();
        (context.editing.clone(), context.input.clone())
    }

    fn new() -> Tools {
        let context: Shared = Rc::new(RefCell::new(Context::default()));
        let host = Host::new(vec![Box::new(ChartTool::new(context.clone()))], profile());
        Tools { host: Rc::new(RefCell::new(host)), keyboard: Rc::new(RefCell::new(ChartTool::new(context.clone()))), context }
    }
}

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
    let tools = use_hook(Tools::new);
    // Bumped after every input: what the tool draws and says is read again.
    let mut moved = use_signal(|| 0_u64);
    let mut refused = use_signal(|| None::<String>);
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
    // What the tool works over, kept current.
    {
        let mut context = tools.context.borrow_mut();
        context.page = page.clone();
        context.model = model.read().clone();
    }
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
    let _ = moved();
    let status = match (refused.read().clone(), &problem) {
        (Some(why), _) => why,
        (None, Some(why)) => format!("Doesn't read: {why}"),
        (None, None) => ChartTool::status(&tools.context.borrow()),
    };
    let mode = tools.context.borrow().input.mode().name();
    let marks = tools.host.borrow().marks(&geometry);
    // What the host says after an input: the edits written (one step), and
    // what the tools draw read again.
    let mut apply = move |commit: Vec<ChartAction>| {
        let mut why = None;
        for action in commit {
            if let Err(refusal) = execute.call(action) {
                why = Some(refusal);
                break;
            }
        }
        refused.set(why);
        *moved.write() += 1;
    };
    let keyed = (tools.clone(), geometry.clone());
    let pressing = (tools.clone(), geometry.clone(), page.clone());
    let releasing = (tools.clone(), geometry.clone());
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
            "data-engraved-page": "{mode}",
            tabindex: 0,
            style: "position:relative; width:100%; height:100%; min-height:0; display:flex; flex-direction:column; outline:none;",
            onmounted: move |event: MountedEvent| {
                root.set(Some(event.data()));
                focus();
            },
            onkeydown: move |event: KeyboardEvent| {
                let (name, held) = (event.key().to_string(), held_of(&event.modifiers()));
                let before = keyed.0.state();
                let effects = keyed.0.host.borrow_mut().input(&keyed.1, &Raw::Key { name: name.clone(), held });
                let commit = if effects.holding.is_some() || !effects.commit.is_empty() {
                    effects.commit
                } else {
                    // No tool holds the input: the chart's tool takes the key.
                    match keyed.0.keyboard.borrow_mut().key(&name, tools::held_of(held)) {
                        tool::Out::Commit(actions) => actions,
                        _ => Vec::new(),
                    }
                };
                // A key the chart used stops here; any other (Space to play,
                // the window's own keys) goes on to the window.
                if !commit.is_empty() || keyed.0.state() != before {
                    event.prevent_default();
                    event.stop_propagation();
                }
                apply(commit);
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
                    tool_host::Marks { marks }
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
                    // One layer over the page takes every press and release
                    // and hands them to the tool host, which asks the
                    // published geometry what is under them.
                    div {
                        "data-engraved-press": "",
                        style: "position:absolute; left:0; top:0; width:100%; height:100%; cursor:pointer;",
                        onmousedown: move |event: MouseEvent| {
                            // A press on the chart is the chart's (the window's mouse map doesn't see it).
                            event.stop_propagation();
                            focus();
                            let c = event.element_coordinates();
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            let effects = pressing.0.host.borrow_mut().input(&pressing.1, &Raw::Down { at, held, button: 0 });
                            // A pressed bar: the song goes there (the Music Stand).
                            let selected = pressing.0.context.borrow().editing.selected.bar();
                            if let (Some(onseek), Some(bar), false) = (onseek, selected, held.shift)
                                && let Some((start, _)) = pressing.2.bar(bar).and_then(|b| b.plays.first())
                            {
                                onseek.call(*start);
                            }
                            apply(effects.commit);
                        },
                        onclick: move |event: MouseEvent| event.stop_propagation(),
                        ondoubleclick: move |event: MouseEvent| event.stop_propagation(),
                        onmouseup: move |event: MouseEvent| {
                            event.stop_propagation();
                            let c = event.element_coordinates();
                            let effects = releasing.0.host.borrow_mut().input(&releasing.1, &Raw::Up { at: Point { x: c.x, y: c.y }, held: held_of(&event.modifiers()) });
                            apply(effects.commit);
                        },
                    }
                }
            }
        }
    }
}

/// The anchors scripts find things by.
fn pressable(geometry: &Geometry) -> Vec<Anchor> {
    PRESSABLE.iter().flat_map(|kind| geometry.of_kind(kind).cloned()).collect()
}

/// The keys held, as the tool interface has them.
fn held_of(modifiers: &Modifiers) -> tool::Held {
    tool::Held { shift: modifiers.shift(), ctrl: modifiers.ctrl(), alt: modifiers.alt(), meta: modifiers.meta() }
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
