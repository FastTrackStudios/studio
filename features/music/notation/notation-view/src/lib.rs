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
use std::sync::Arc;

use ::theme::look::Look;
use ::theme::pages::Values;
use chart::{ChartAction, ChartPage};
use keyflow_lang::edit::Mode;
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
    let picks = PRESSABLE.iter().copied().chain(["page"]).map(|over| tool::Pick { over: over.into(), held: None, on: tool::Trigger::default(), tool: tools::ID.into() }).collect();
    Profile { name: "keyflow".into(), picks }
}

/// The chart view's tools and what they work over, made once.
#[derive(Clone)]
struct Tools {
    host: Rc<RefCell<Host<ChartAction>>>,
    context: Shared,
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
        Tools { host: Rc::new(RefCell::new(host)), context }
    }

    /// The chart's tool armed: it has the keys while no gesture holds them.
    fn arm(&self) {
        self.host.borrow_mut().arm(tools::ID);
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
    /// A music stand's page (a stage's chart screen): the page fitted so
    /// a whole page and the first line of the next fill the view's height
    /// (above 100% too), centred; while editing (an input mode, or
    /// something selected) the input sidebar takes the width it leaves.
    #[props(default)]
    stand: bool,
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
    let drawings = use_hook(|| Rc::new(RefCell::new(None::<Drawn>)));
    // The view's own size, as laid out (a stand fits its page to it).
    let mut pane = use_signal(|| None::<(f64, f64)>);
    let full = use_memo(use_reactive((&text, &revision, &stand), move |(text, revision, stand)| {
        stand.then(|| engrave(&text, revision, engraving::Room::FULL).ok().map(Rc::new)).flatten()
    }));
    let room = match (stand, full.read().as_ref(), pane()) {
        (true, Some(full), Some((w, h))) => {
            // Rounded: a pixel's resize doesn't engrave the chart again.
            let zoom = (engraving::standing_zoom(full, w, h, MARGIN) * 1000.0).round() / 1000.0;
            engraving::Room::Page { zoom }
        }
        _ => width.map_or(engraving::Room::FULL, |width| engraving::Room::for_width(f64::from(width) - 2.0 * MARGIN)),
    };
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
    // Each page's picture, the geometry and the anchors scripts find, made
    // once an engraving and look: a render for the playhead (every frame
    // while playing) draws none of it again.
    let drawn = {
        let mut cache = drawings.borrow_mut();
        match &*cache {
            Some(drawn) if Rc::ptr_eq(&drawn.engraved, &shown) && (Arc::ptr_eq(&drawn.look, &look) || *drawn.look == *look) => drawn.clone(),
            _ => {
                let fresh = Drawn::of(&shown, &look, &page);
                *cache = Some(fresh.clone());
                fresh
            }
        }
    };
    let geometry = drawn.geometry.clone();
    let _ = moved();
    let status = match (refused.read().clone(), &problem) {
        (Some(why), _) => why,
        (None, Some(why)) => format!("Doesn't read: {why}"),
        (None, None) => ChartTool::status(&tools.context.borrow()),
    };
    let (input, selected) = {
        let context = tools.context.borrow();
        (context.input.mode(), context.editing.selected)
    };
    let mode = input.name();
    // The input sidebar, in the width the page leaves (a stand's, editing).
    let editing = input.is_input() || selected != gesture::Selected::Nothing;
    let sidebar = match pane() {
        Some((w, _)) if stand && editing => Some(w - shown.geometry.size.0 - 2.0 * MARGIN).filter(|w| *w >= SIDEBAR_LEAST),
        _ => None,
    };
    let switching = (tools.clone(), geometry.clone());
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
    let doubling = (tools.clone(), geometry.clone());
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
            onmounted: {
                let arming = tools.clone();
                move |event: MountedEvent| {
                    root.set(Some(event.data()));
                    arming.arm();
                    focus();
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                let (name, held) = (event.key().to_string(), held_of(&event.modifiers()));
                let before = keyed.0.state();
                let commit = keyed.0.host.borrow_mut().input(&keyed.1, &Raw::Key { name, held }).commit;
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
                style: "flex:1 1 0; min-height:0; display:flex; flex-direction:row;",
                onresize: move |event: ResizeEvent| {
                    if let Ok(size) = event.get_content_box_size()
                        && size.width > 0.0
                        && size.height > 0.0
                        && pane.peek().is_none_or(|(w, h)| (w - size.width).abs() >= 1.0 || (h - size.height).abs() >= 1.0)
                    {
                        pane.set(Some((size.width, size.height)));
                    }
                },
                // Measured as it's laid out, and again as the window is made
                // full-screen or resized: asked twice a second (a resize
                // isn't always told, headless or as a window manager places it).
                onmounted: move |event: MountedEvent| {
                    if !stand {
                        return;
                    }
                    spawn(async move {
                        loop {
                            if let Ok(rect) = event.get_client_rect().await
                                && rect.size.width > 0.0
                                && rect.size.height > 0.0
                                && pane.peek().is_none_or(|(w, h)| (w - rect.size.width).abs() >= 1.0 || (h - rect.size.height).abs() >= 1.0)
                            {
                                pane.set(Some((rect.size.width, rect.size.height)));
                            }
                            let wait = if pane.peek().is_none() { 50 } else { 500 };
                            futures_timer::Delay::new(std::time::Duration::from_millis(wait)).await;
                        }
                    });
                },
            if let Some(width) = sidebar {
                InputSidebar {
                    width,
                    mode: input,
                    status: status.clone(),
                    press: move |wanted: Mode| {
                        let now = switching.0.context.borrow().input.mode();
                        if let Some((name, held)) = mode_key(now, wanted) {
                            let commit = switching.0.host.borrow_mut().input(&switching.1, &Raw::Key { name: name.into(), held }).commit;
                            apply(commit);
                        }
                        focus();
                    },
                }
            }
            div {
                style: "flex:1 1 0; min-width:0; min-height:0; overflow:auto; position:relative;",
                onmounted: move |event: MountedEvent| scroller.set(Some(event.data())),
                div {
                    style: "position:relative; margin:{MARGIN}px auto; width:{shown.geometry.size.0}px; height:{shown.geometry.size.1}px;",
                    for (n, (sheet, picture)) in shown.pages.iter().zip(drawn.pictures.iter()).enumerate() {
                        Sheet { key: "{n}", top: sheet.top, width: sheet.width, height: sheet.height, picture: picture.clone() }
                    }
                    if let Some(rect) = playing {
                        {overlay(&look, "notation.playing", rect, &Values::new(), "playing")}
                    }
                    tool_host::Marks { marks }
                    // What scripts find a thing by; the pointer passes through.
                    Anchors { anchors: drawn.anchors.clone() }
                    // One layer over the page takes every press and release
                    // and hands them to the tool host, which asks the
                    // published geometry what is under them.
                    div {
                        "data-engraved-press": "",
                        style: "position:absolute; left:0; top:0; width:100%; height:100%; cursor:pointer;",
                        onmousedown: move |event: MouseEvent| {
                            // A press on the chart is the chart's (the window's mouse map doesn't see it).
                            event.stop_propagation();
                            pressing.0.arm();
                            focus();
                            let c = event.element_coordinates();
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            let effects = pressing.0.host.borrow_mut().input(&pressing.1, &Raw::Down { at, held, button: button_of(&event), clicks: 1 });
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
                        // The second press of a double-click: what's there typed again.
                        ondoubleclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            let c = event.element_coordinates();
                            let (at, held) = (Point { x: c.x, y: c.y }, held_of(&event.modifiers()));
                            let effects = doubling.0.host.borrow_mut().input(&doubling.1, &Raw::Down { at, held, button: button_of(&event), clicks: 2 });
                            doubling.0.host.borrow_mut().input(&doubling.1, &Raw::Up { at, held });
                            apply(effects.commit);
                        },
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
}

/// The narrowest the input sidebar is drawn, pixels: narrower, the page's
/// margin is left as it is.
const SIDEBAR_LEAST: f64 = 140.0;

/// The input modes, in the sidebar's order: what scripts find each button
/// by, and what it says.
const MODES: [(Mode, &str, &str); 4] =
    [(Mode::Normal, "normal", "Normal · Esc"), (Mode::NoteName, "note-name", "Note name · N"), (Mode::Duration, "duration", "Duration · Shift+N"), (Mode::Syntax, "syntax", "Syntax · Ctrl+T")];

/// The key that takes the chart from mode `now` to `wanted`: each input
/// mode's own key, which toggles it (so back to Normal is the key of the
/// mode it's in). None: there already.
fn mode_key(now: Mode, wanted: Mode) -> Option<(&'static str, tool::Held)> {
    let toggled = if wanted == Mode::Normal { now } else { wanted };
    if now == wanted {
        return None;
    }
    let held = tool::Held::default();
    match toggled {
        Mode::Normal => None,
        Mode::NoteName => Some(("n", held)),
        Mode::Duration => Some(("N", tool::Held { shift: true, ..held })),
        Mode::Syntax => Some(("t", tool::Held { ctrl: true, ..held })),
    }
}

/// The input sidebar (a music stand's, while editing): the input modes,
/// the one on lit, each a press away (the same keys the chart takes), and
/// where the selection is or what's being typed.
#[component]
fn InputSidebar(width: f64, mode: Mode, status: String, press: EventHandler<Mode>) -> Element {
    let look = ::theme::current::use_look();
    let (ground, rule, ink, faint, accent) = (look.chrome.surface_sunken.css(), look.chrome.border.css(), look.chrome.text_bright.css(), look.chrome.text_faint.css(), look.chrome.accent.css());
    rsx! {
        div {
            "data-input-sidebar": "{mode.name()}",
            style: "flex:0 0 {width}px; width:{width}px; box-sizing:border-box; padding:12px; display:flex; flex-direction:column; gap:6px; \
                    background:{ground}; border-right:1px solid {rule}; color:{ink}; font-size:13px; overflow:hidden;",
            div { style: "font-size:11px; font-weight:700; letter-spacing:1px; text-transform:uppercase; color:{faint}; margin-bottom:4px;", "Input" }
            for (each, slug, label, lit) in MODES.map(|(each, slug, label)| (each, slug, label, if each == mode { accent.clone() } else { "transparent".to_owned() })) {
                div {
                    key: "{slug}",
                    "data-input-mode": "{slug}",
                    "data-lit": "{each == mode}",
                    style: "padding:8px 10px; border-radius:6px; cursor:pointer; border:1px solid {rule}; background:{lit};",
                    onmousedown: move |event: MouseEvent| {
                        event.stop_propagation();
                        press.call(each);
                    },
                    "{label}"
                }
            }
            div { style: "margin-top:8px; color:{faint}; font-size:12px; line-height:1.4;", "{status}" }
        }
    }
}

/// The anchors scripts find things by.
fn pressable(geometry: &Geometry) -> Vec<Anchor> {
    PRESSABLE.iter().flat_map(|kind| geometry.of_kind(kind).cloned()).collect()
}

thread_local! {
    // layout:allow(static) a count of page pictures drawn on this thread, what a test reads to see a render drew none again
    static PICTURES_DRAWN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many page pictures the chart view has drawn on this thread (the
/// window's): a render for the playhead draws none.
pub fn pictures_drawn() -> u64 {
    PICTURES_DRAWN.with(std::cell::Cell::get)
}

/// What an engraving draws, made once an engraving and look: each page's
/// picture, its geometry, and the anchors scripts find.
#[derive(Clone)]
struct Drawn {
    engraved: Rc<Engraved>,
    look: Arc<Look>,
    pictures: Rc<[Rc<str>]>,
    geometry: Rc<Geometry>,
    anchors: Same<[Found]>,
}

/// A shared value compared by identity: the same one, nothing to do.
struct Same<T: ?Sized>(Rc<T>);

impl<T: ?Sized> Clone for Same<T> {
    fn clone(&self) -> Self {
        Same(self.0.clone())
    }
}

impl<T: ?Sized> PartialEq for Same<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Drawn {
    fn of(engraved: &Rc<Engraved>, look: &Arc<Look>, page: &ChartPage) -> Drawn {
        let pictures = engraved.pages.iter().map(|sheet| Rc::from(paper(look, sheet, engraved.painted.as_deref()))).collect();
        let anchors = Same(pressable(&engraved.geometry).into_iter().map(|anchor| Found::of(anchor, page)).collect());
        Drawn { engraved: engraved.clone(), look: look.clone(), pictures, geometry: Rc::new(engraved.geometry.clone()), anchors }
    }
}

/// An anchor as scripts find it: its data attributes.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    anchor: Anchor,
    bar: String,
    beat: String,
    section: String,
    name: String,
}

impl Found {
    fn of(anchor: Anchor, page: &ChartPage) -> Found {
        let name = if anchor.kind == "section" { page.sections.get((anchor.num("section") as usize).wrapping_sub(1)).map_or(String::new(), |s| s.name.clone()) } else { String::new() };
        Found {
            bar: named_number(&anchor, if anchor.kind == "bar" { "number" } else { "bar" }),
            beat: named_number(&anchor, "beat"),
            section: named_number(&anchor, "section"),
            name,
            anchor,
        }
    }
}

/// One page's picture, placed: drawn again only when the picture is
/// another (a render for the playhead leaves it).
#[component]
fn Sheet(top: f64, width: f64, height: f64, picture: Rc<str>) -> Element {
    rsx! {
        div {
            style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{height}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{picture}",
        }
    }
}

/// The anchors scripts find things by, placed: the same list, nothing done.
#[component]
fn Anchors(anchors: Same<[Found]>) -> Element {
    rsx! {
        for found in anchors.0.iter() {
            div {
                key: "{found.anchor.id}",
                "data-anchor": "{found.anchor.id}",
                "data-kind": "{found.anchor.kind}",
                "data-bar": "{found.bar}",
                "data-beat": "{found.beat}",
                "data-section": "{found.section}",
                "data-name": "{found.name}",
                style: "position:absolute; left:{found.anchor.rect.x}px; top:{found.anchor.rect.y}px; width:{found.anchor.rect.w}px; height:{found.anchor.rect.h}px; pointer-events:none;",
            }
        }
    }
}

/// The button a press was, as the tool interface has it.
fn button_of(event: &MouseEvent) -> tool::Button {
    use dioxus::html::input_data::MouseButton;
    match event.trigger_button() {
        Some(MouseButton::Secondary) => tool::Button::Right,
        Some(MouseButton::Auxiliary) => tool::Button::Middle,
        Some(MouseButton::Fourth) => tool::Button::Back,
        Some(MouseButton::Fifth) => tool::Button::Forward,
        Some(MouseButton::Primary | MouseButton::Unknown) | None => tool::Button::Left,
    }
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

/// The paper (`notation.paper`) with the engraving painted in its slot
/// `engraving` through Frame's canvas (`engraving_canvas`), as every page's
/// slot is painted; a white sheet with the page's SVG when no pack draws
/// the paper.
fn paper(look: &Look, sheet: &engraving::Page, painted: Option<&engraving_canvas::Painted>) -> String {
    PICTURES_DRAWN.with(|drawn| drawn.set(drawn.get() + 1));
    let (x, y, w, h) = sheet.area;
    let area = kurbo::Rect::new(x, y, x + w, y + h);
    let mut filled = false;
    let drawn = look.pages.draw("notation.paper", (sheet.width, sheet.height), &Values::new(), "paper", look.chrome.text, &mut |canvas, slot| {
        if slot.name == "engraving"
            && let Some(painted) = painted
        {
            painted.paint_in(area, canvas, slot.rect, slot.at);
            filled = true;
        }
    });
    match drawn {
        Some(drawn) if filled => drawn.svg,
        _ => format!("<div style=\"background:#ffffff; width:{}px; height:{}px;\">{}</div>", sheet.width, sheet.height, sheet.svg),
    }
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
