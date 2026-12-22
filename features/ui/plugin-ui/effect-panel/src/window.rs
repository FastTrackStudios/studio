//! The panel in a window (Blitz): a header strip, the view switch, the
//! "set in Pro" mark and a value readout, over the package drawn live by
//! frame into the page's scene.
//!
//! Standard controls, on every package: double-click resets a control to
//! its default; Alt+double-click, a click on the readout, or Enter types
//! its value. Keys go through the plug-in's own keymap (`plugin-input`'s
//! `control` context: Enter is `control.type_value`, the arrows step,
//! Backspace resets), on the control last touched.
//!
//! It is painted while something in it moves, and not otherwise
//! ([`PanelSurface::needs_draw`]).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyrender::Scene;
use blitz_dom::Widget;
use blitz_dom::node::ComputedStyles;
use blitz_traits::events::{BlitzPointerId, BlitzWheelDelta, UiEvent};
use dioxus::prelude::*;
use effect_face::Held;
use face_library::Library;
use frame::embed::{AnyRender, Button, Modifiers, Pointer};
use kurbo::Affine;

use crate::surface::PanelSurface;
use crate::view::{self, Change};

/// Two presses this close in time and place are a double-click.
const DOUBLE_MS: u128 = 320;
const DOUBLE_PX: f64 = 5.0;
/// How often the library folders are looked at for a saved file.
const RELOAD: Duration = Duration::from_millis(400);

/// The faces library a window's panels draw from: installed once, near the
/// root ([`use_faces_provider`]).
#[derive(Clone)]
pub struct Faces {
    pub library: Arc<RwLock<Library>>,
    /// Bumped each time the library is read again (a file saved).
    pub generation: Signal<u64>,
}

/// The tempo every panel below reads, quarter notes a minute, from its
/// host (Session's song, Signal's rig): what their pictures' beat grids,
/// their synced times and a note value typed on a time follow. `None` (or
/// no host saying) is [`effect_face::DEFAULT_TEMPO`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo(pub Option<f64>);

/// Give every panel below the host's tempo, `bpm()`: read in an effect, so
/// it is kept current as what it reads changes without re-rendering the
/// component that calls this.
pub fn use_tempo(bpm: impl Fn() -> Option<f64> + 'static) {
    let mut shared = use_context_provider(|| Signal::new(Tempo(None)));
    use_effect(move || {
        let now = Tempo(bpm());
        if *shared.peek() != now {
            shared.set(now);
        }
    });
}

/// `held` with the host's tempo in it ([`effect_face::TEMPO`]), unless its
/// host put one there itself.
fn use_held_tempo(mut held: Held) -> Held {
    let tempo = try_use_context::<Signal<Tempo>>().and_then(|t| t.read().0);
    if let Some(bpm) = tempo {
        held.entry(effect_face::TEMPO.to_string()).or_insert(bpm);
    }
    held
}

/// Install `library` for every panel below, reading its folders again when
/// a file in them changes.
pub fn use_faces_provider(library: impl FnOnce() -> Library) -> Faces {
    let library = use_hook(|| Arc::new(RwLock::new(library())));
    let generation = use_signal(|| 0_u64);
    let faces = use_context_provider(|| Faces {
        library: Arc::clone(&library),
        generation,
    });
    use_future(move || {
        let library = Arc::clone(&library);
        let mut generation = generation;
        async move {
            loop {
                futures_timer::Delay::new(RELOAD).await;
                let changed = library.write().map(|mut l| l.reload_if_changed()).unwrap_or(false);
                if changed {
                    for refusal in library.read().map(|l| l.refused().to_vec()).unwrap_or_default() {
                        tracing::warn!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "face package refused");
                    }
                    *generation.write() += 1;
                }
            }
        }
    });
    faces
}

/// What the widget heard, for the component to hand on.
#[derive(Default)]
struct Heard {
    changes: Vec<Change>,
    /// A control asked to be typed into (Alt+double-click).
    entry: Option<String>,
    /// The control last touched, for the readout.
    touched: Option<String>,
}

/// A block of `effect` holding `held`, shown through `face` (a face
/// package's id, `None` its Pro). `feeds` are the effect's analysis feeds
/// now (`gain_reduction` → its values). `on_change` hears every change a
/// gesture or the header asks for, together (send them as one undo step).
#[component]
pub fn EffectPanel(
    effect: String,
    held: Held,
    face: Option<String>,
    #[props(default)] feeds: Vec<(String, Vec<f64>)>,
    /// The block's files (its asset, its state): what its file pickers show.
    #[props(default)]
    files: effect_face::Files,
    on_change: EventHandler<Vec<Change>>,
) -> Element {
    let faces = use_context::<Faces>();
    let held = use_held_tempo(held);
    let generation = *faces.generation.read();
    let mut entry: Signal<Option<(String, String)>> = use_signal(|| None);
    // Over the whole window, for a place too small for the view (an iPad's
    // FX row): the header's expand button.
    let mut expanded = use_signal(|| false);
    let mut touched: Signal<Option<String>> = use_signal(|| None);
    // The file picker open, by its key, and what's typed to narrow it.
    let mut picking: Signal<Option<String>> = use_signal(|| None);
    let mut narrow: Signal<String> = use_signal(String::new);
    // The panel's own element: it takes the keyboard back from a value
    // typed, so the next key is the panel's again.
    let mut root: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    // The plug-in's keymap: the editor's (a person's changes over the
    // factory's), else the factory's.
    let input = use_hook(|| {
        try_consume_context::<plugin_input::SharedInput>()
            .unwrap_or_else(|| plugin_input::SharedInput::new(plugin_input::PluginInput::factory(plugin_input::Offered::new("effects"))))
    });
    let library = faces.library.read().map_err(|_| ());
    let Ok(library) = library else {
        return rsx! { div { "The faces library is unavailable." } };
    };
    let Some(package) = view::shown(&library, &effect, face.as_deref()).cloned() else {
        return rsx! { div { style: "color:#8b93a3; padding:8px;", "No interface for {effect}." } };
    };
    let choices = view::choices(&library, &effect, &held);
    drop(library);
    let shown_id = package.face.id().to_string();
    let marked = view::pro_settings(&package.face, &held);
    let held_now = held.clone();
    let key = format!("{shown_id}@{generation}");
    let algorithm = package
        .face
        .schema()
        .selected_algorithm(&held)
        .map(str::to_string)
        .unwrap_or_default();

    let switch_to = {
        let (faces, effect, held) = (faces.clone(), effect.clone(), held.clone());
        move |to: Option<String>| {
            let changes = faces
                .library
                .read()
                .map(|l| view::switch(&l, &effect, to.as_deref(), &held))
                .unwrap_or_default();
            if !changes.is_empty() {
                on_change.call(changes);
            }
        }
    };
    let clear = {
        let (package, held) = (package.clone(), held.clone());
        move |_| on_change.call(view::clear_pro_settings(&package.face, &held))
    };
    let readout = touched.read().as_ref().and_then(|address| {
        let control = package.face.control(address)?;
        Some((address.clone(), control.label.clone(), package.face.text(address, &held_now)?))
    });
    let commit = {
        let package = package.clone();
        #[allow(unused_mut, reason = "the closure sets the entry signal")]
        move |(address, text): (String, String)| {
            match package.face.typed(&address, &text, effect_face::tempo(&held_now)) {
                Ok(edits) => on_change.call(view::changes(edits)),
                Err(why) => tracing::info!(target: "faces", %why, "typed value refused"),
            }
            entry.set(None);
            if let Some(root) = root.peek().clone() {
                spawn(async move {
                    let _ = root.set_focus(true).await;
                });
            }
        }
    };
    let on_heard = move |heard: Heard| {
        if let Some(address) = heard.touched {
            touched.set(Some(address));
        }
        if let Some(address) = heard.entry {
            entry.set(Some((address, String::new())));
        }
        let (picks, changes): (Vec<Change>, Vec<Change>) = heard.changes.into_iter().partition(|c| matches!(c, Change::Pick(_)));
        if let Some(Change::Pick(key)) = picks.into_iter().last() {
            narrow.set(String::new());
            picking.set(Some(key));
        }
        if !changes.is_empty() {
            on_change.call(changes);
        }
    };
    let picker = picking.read().clone().and_then(|key| {
        let (_, spec) = package.face.files().find(|(k, _)| *k == key)?;
        Some((key, spec.label.clone(), spec.accepts.clone()))
    });
    let sources = try_use_context::<FileSources>();
    let bar = "display:flex; align-items:center; gap:6px; padding:4px 8px; background:#121419; border-bottom:1px solid #2c313b; font-size:11px; color:#d9dde5; font-family:Fira Sans, DejaVu Sans, sans-serif;";
    let chip = |on: bool| {
        if on {
            "padding:2px 9px; border-radius:4px; border:1px solid #38bdf8; background:#38bdf830; color:#d9dde5;"
        } else {
            "padding:2px 9px; border-radius:4px; border:1px solid #2c313b; background:#14171c; color:#8b93a3;"
        }
    };
    rsx! {
        div { "data-effect-panel": "{effect}", "data-face": "{shown_id}", "data-algorithm": "{algorithm}", "data-expanded": "{expanded}",
            style: if expanded() { "position:fixed; left:0; top:0; width:100vw; height:100vh; z-index:1000; display:flex; flex-direction:column; background:#121419; outline:none;" } else { "position:relative; display:flex; flex-direction:column; width:100%; height:100%; background:#121419; outline:none;" },
            // Takes the keyboard on a click: a key is the plug-in keymap's
            // (a key it doesn't bind goes on to the host).
            tabindex: "0",
            onmounted: move |e: MountedEvent| root.set(Some(e.data())),
            onkeydown: {
                let (package, held, mut commit) = (package.clone(), held.clone(), commit.clone());
                move |e: KeyboardEvent| {
                    let mods = e.modifiers();
                    let mods = key_bindings::Modifiers { ctrl: mods.ctrl(), alt: mods.alt(), shift: mods.shift(), meta: mods.meta() };
                    let plugin_input::KeyDown::Run(call) = input.key_down(&plugin_input::controls::context(), &e.key().to_string(), mods) else { return };
                    let Some(key) = plugin_input::controls::ControlKey::named(&call.name) else { return };
                    // Typing, the field keeps every key but the one that
                    // commits it (Enter).
                    let typing = entry.peek().clone();
                    if let Some(typed) = typing {
                        if key == plugin_input::controls::ControlKey::TypeValue {
                            e.prevent_default();
                            commit(typed);
                        }
                        return;
                    }
                    let plugin = input.read().plugin().to_owned();
                    let keyed = plugin_input::traced(&plugin, &call.name, plugin_input::Source::Key, || view::keyed(&package, &held, touched.peek().as_deref(), key));
                    match keyed {
                        Some(view::Keyed::Type(address)) => entry.set(Some((address, String::new()))),
                        Some(view::Keyed::Changes(changes)) => on_change.call(changes),
                        None => return,
                    }
                    e.prevent_default();
                }
            },
            div { style: "{bar}",
                for choice in choices {
                    {
                        let on = choice.id.as_deref() == face.as_deref() || (choice.id.is_none() && package.face.kind() == effect_face::PackageKind::Pro && face.is_none());
                        let to = choice.id.clone();
                        let switch_to = switch_to.clone();
                        let title = if choice.fits { String::new() } else { format!("Switches the algorithm to {}", choice.algorithm.clone().unwrap_or_default()) };
                        rsx! {
                            button { "data-view": "{choice.id.clone().unwrap_or_else(|| \"pro\".into())}", title: "{title}", style: "{chip(on)}", onclick: move |_| switch_to(to.clone()), "{choice.name}" }
                        }
                    }
                }
                div { style: "flex:1;" }
                if !marked.is_empty() {
                    span { "data-pro-settings": "{marked.len()}", title: "Set in Pro and kept: {marked.join(\", \")}", style: "padding:2px 8px; border-radius:4px; border:1px solid #f7b955; color:#f7b955;",
                        "Pro settings active · {marked.len()}"
                    }
                    button { "data-clear-pro-settings": "", style: "{chip(false)}", onclick: clear, "Clear" }
                }
                if let Some((address, text)) = entry.read().clone() {
                    // A form: Enter submits it, as a text field's own; leaving
                    // the field lets the entry go.
                    ValueEntry { address, text, entry }
                } else if let Some((address, label, text)) = readout {
                    button { "data-readout": "{address}", title: "Type a value", style: "{chip(false)} min-width:150px; text-align:right;",
                        onclick: move |_| entry.set(Some((address.clone(), String::new()))),
                        "{label}: {text}"
                    }
                }
                button { "data-panel-expand": "{expanded}", title: if expanded() { "Back to its place" } else { "Over the whole window" }, style: "{chip(expanded())}",
                    onclick: move |_| expanded.toggle(),
                    if expanded() { "Close" } else { "Expand" }
                }
            }
            div { style: "flex:1; min-height:0;",
                // Keyed by the package and the library's read: another one is a
                // new surface, not the last one kept (a key counts in a list).
                for key in [key.clone()] {
                    Drawn { key: "{key}", package: Shared(Arc::clone(&package)), held: held.clone(), feeds: feeds.clone(), files: files.clone(), on_heard }
                }
            }
            if let Some((key, label, accepts)) = picker {
                FilePicker {
                    label,
                    offered: sources.as_ref().map_or_else(|| crate::files::in_signal_home(&accepts), |s| (s.0)(&accepts)),
                    chosen: package.face.file(&key, &files),
                    narrow,
                    on_pick: {
                        let (package, files) = (package.clone(), files.clone());
                        move |path: String| {
                            if let Some(change) = view::choose_file(&package.face, &key, &path, &files) {
                                on_change.call(vec![change]);
                            }
                            picking.set(None);
                        }
                    },
                    on_close: move |_| picking.set(None),
                }
            }
        }
    }
}

/// The value being typed. Enter commits it (the panel's keymap, as the
/// key bubbles out); leaving the field lets the entry go. It holds the
/// keyboard while it's open, so the window's keys stand aside for the
/// typing.
#[component]
fn ValueEntry(address: String, text: String, entry: Signal<Option<(String, String)>>) -> Element {
    let _typing = use_hook(|| Rc::new(keyboard_focus::claim()));
    rsx! {
        input {
            "data-value-entry": "{address}",
            autofocus: true,
            style: "width:110px; background:#14171c; color:#d9dde5; border:1px solid #38bdf8; border-radius:4px; padding:1px 6px;",
            value: "{text}",
            oninput: move |e| entry.set(Some((address.clone(), e.value()))),
            onblur: move |_| entry.set(None),
        }
    }
}

/// Where a host's file pickers find files: the files with any of these
/// extensions. Without one, the Signal home's.
#[derive(Clone)]
pub struct FileSources(pub Arc<Offering>);

/// What finds the files with any of some extensions.
pub type Offering = dyn Fn(&[String]) -> Vec<crate::files::Offered> + Send + Sync;

/// The picker over the panel: the files on offer, narrowed by what's typed,
/// the chosen one lit.
#[component]
fn FilePicker(
    label: String,
    offered: Vec<crate::files::Offered>,
    chosen: Option<String>,
    narrow: Signal<String>,
    on_pick: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let typed = narrow.read().to_lowercase();
    let shown: Vec<crate::files::Offered> = offered
        .iter()
        .filter(|o| typed.is_empty() || o.name.to_lowercase().contains(&typed) || o.path.to_lowercase().contains(&typed))
        .cloned()
        .collect();
    let count = shown.len();
    rsx! {
        div { "data-file-picker": "{label}",
            style: "position:absolute; left:0; top:0; right:0; bottom:0; z-index:20; display:flex; flex-direction:column; background:#121419f2; font-family:Fira Sans, DejaVu Sans, sans-serif; color:#d9dde5;",
            div { style: "display:flex; align-items:center; gap:8px; padding:8px 10px; border-bottom:1px solid #2c313b;",
                span { style: "font-size:12px; color:#38bdf8;", "Choose the {label}" }
                input { "data-file-narrow": "", style: "flex:1; background:#14171c; color:#d9dde5; border:1px solid #2c313b; border-radius:4px; padding:3px 8px; font-size:12px;",
                    placeholder: "Type to narrow", value: "{narrow}", oninput: move |e| narrow.set(e.value()) }
                span { style: "font-size:11px; color:#8b93a3;", "{count} files" }
                button { "data-file-close": "", style: "padding:2px 10px; border-radius:4px; border:1px solid #2c313b; background:#14171c; color:#d9dde5;", onclick: move |_| on_close.call(()), "Cancel" }
            }
            div { style: "flex:1; min-height:0; overflow:auto; padding:6px 10px; display:flex; flex-direction:column; gap:2px;",
                if shown.is_empty() {
                    div { style: "font-size:12px; color:#8b93a3; padding:8px;", "No files here. Put them in the Signal home's library (rig-library)." }
                }
                for file in shown {
                    {
                        let lit = chosen.as_deref() == Some(file.path.as_str());
                        let path = file.path.clone();
                        rsx! {
                            button { key: "{file.path}", "data-file": "{file.path}",
                                style: if lit { "display:flex; justify-content:space-between; gap:12px; text-align:left; padding:5px 8px; border-radius:4px; border:1px solid #38bdf8; background:#38bdf830; color:#d9dde5; font-size:12px;" } else { "display:flex; justify-content:space-between; gap:12px; text-align:left; padding:5px 8px; border-radius:4px; border:1px solid transparent; background:#191c22; color:#d9dde5; font-size:12px;" },
                                onclick: move |_| on_pick.call(path.clone()),
                                span { "{file.name}" }
                                span { style: "color:#5d6574; font-size:10px; overflow:hidden; white-space:nowrap;", "{file.path}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A package as a prop: the same one while it is the same read.
#[derive(Clone)]
struct Shared(Arc<face_library::Package>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Drawn(
    package: Shared,
    held: Held,
    feeds: Vec<(String, Vec<f64>)>,
    #[props(default)] files: effect_face::Files,
    on_heard: EventHandler<Heard>,
) -> Element {
    let Shared(package) = package;
    let started = use_hook(Instant::now);
    let panel: Rc<RefCell<PanelSurface>> = use_hook(|| Rc::new(RefCell::new(PanelSurface::new(Arc::clone(&package)))));
    let heard: Rc<RefCell<Heard>> = use_hook(|| Rc::new(RefCell::new(Heard::default())));
    let update = use_hook(|| {
        let schedule = dioxus::dioxus_vdom::schedule_update();
        Arc::new(move || schedule()) as Arc<dyn Fn() + Send + Sync>
    });
    let mut shown: Signal<Option<Held>> = use_signal(|| None);
    if shown.peek().as_ref() != Some(&held) {
        panel.borrow_mut().show(&held);
        shown.set(Some(held));
    }
    let mut files_shown: Signal<Option<effect_face::Files>> = use_signal(|| None);
    if files_shown.peek().as_ref() != Some(&files) {
        panel.borrow_mut().show_files(&files);
        files_shown.set(Some(files));
    }
    let t = started.elapsed().as_secs_f64() * 1000.0;
    for (feed, values) in &feeds {
        panel.borrow_mut().feed(feed, values, t);
    }
    let attr = use_hook(|| {
        dioxus_native_dom::CustomWidgetAttr::new(Painted {
            panel: Rc::clone(&panel),
            heard: Rc::clone(&heard),
            update: update.clone(),
            started,
            view: Affine::IDENTITY,
            last_press: None,
        })
    });
    let taken = std::mem::take(&mut *heard.borrow_mut());
    if !taken.changes.is_empty() || taken.entry.is_some() || taken.touched.is_some() {
        spawn(async move { on_heard.call(taken) });
    }
    rsx! {
        object { style: "display:block; width:100%; height:100%; touch-action:none;", "data-package": "{package.face.id()}", data: attr }
    }
}

struct Painted {
    panel: Rc<RefCell<PanelSurface>>,
    heard: Rc<RefCell<Heard>>,
    update: Arc<dyn Fn() + Send + Sync>,
    started: Instant,
    /// The package's placement in the element: its scale and offset.
    view: Affine,
    last_press: Option<(Instant, f64, f64)>,
}

impl Painted {
    fn t(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// An element point in the package's designed coordinates.
    fn designed(&self, x: f32, y: f32) -> (f64, f64) {
        let p = self.view.inverse() * kurbo::Point::new(f64::from(x), f64::from(y));
        (p.x, p.y)
    }

    fn hear(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        self.heard.borrow_mut().changes.extend(changes);
        (self.update)();
    }
}

fn mods(m: blitz_traits::events::Modifiers) -> Modifiers {
    Modifiers {
        fine: m.shift(),
        alt: m.ctrl() || m.meta(),
        ..Modifiers::default()
    }
}

impl Widget for Painted {
    fn handle_event(&mut self, event: &UiEvent) {
        let t = self.t();
        match event {
            UiEvent::PointerDown(e) if !matches!(e.id, BlitzPointerId::Finger(n) if n > 0) => {
                let (x, y) = self.designed(e.element.x, e.element.y);
                let now = Instant::now();
                let double = self
                    .last_press
                    .is_some_and(|(at, lx, ly)| now.duration_since(at).as_millis() <= DOUBLE_MS && (x - lx).hypot(y - ly) <= DOUBLE_PX);
                self.last_press = if double { None } else { Some((now, x, y)) };
                let control = self.panel.borrow().control_at(x, y);
                if let Some(address) = &control {
                    self.heard.borrow_mut().touched = Some(address.clone());
                    (self.update)();
                }
                if double && let Some(address) = control {
                    if e.mods.alt() {
                        self.heard.borrow_mut().entry = Some(address);
                        (self.update)();
                    } else {
                        let reset = self.panel.borrow_mut().reset(&address).unwrap_or_default();
                        self.hear(reset);
                    }
                    return;
                }
                let changes = self.panel.borrow_mut().pointer(
                    Pointer::Down {
                        x,
                        y,
                        button: Button::Left,
                        mods: mods(e.mods),
                    },
                    t,
                );
                self.hear(changes);
            }
            UiEvent::PointerMove(e) => {
                let (x, y) = self.designed(e.element.x, e.element.y);
                let changes = self.panel.borrow_mut().pointer(Pointer::Move { x, y }, t);
                self.hear(changes);
            }
            UiEvent::PointerUp(e) => {
                let (x, y) = self.designed(e.element.x, e.element.y);
                let mut changes = self.panel.borrow_mut().pointer(
                    Pointer::Up {
                        x,
                        y,
                        button: Button::Left,
                    },
                    t,
                );
                changes.extend(self.panel.borrow_mut().poll(t));
                self.hear(changes);
            }
            UiEvent::Wheel(e) => {
                let (x, y) = self.designed(e.element.x, e.element.y);
                let notches = match e.delta {
                    BlitzWheelDelta::Lines(_, dy) => -dy,
                    BlitzWheelDelta::Pixels(_, dy) => -dy / 40.0,
                };
                let changes = self.panel.borrow_mut().pointer(
                    Pointer::Wheel {
                        x,
                        y,
                        notches,
                        mods: mods(e.mods),
                    },
                    t,
                );
                self.hear(changes);
            }
            _ => {}
        }
    }

    fn needs_redraw(&self) -> bool {
        self.panel.borrow().needs_draw()
    }

    fn paint(&mut self, _ctx: &mut dyn anyrender::RenderContext, _styles: &ComputedStyles, width: u32, height: u32, scale: f64) -> Scene {
        let mut scene = Scene::new();
        if width < 2 || height < 2 {
            return scene;
        }
        let (w, h) = self.panel.borrow().size();
        let (bw, bh) = (f64::from(width) / scale.max(0.01), f64::from(height) / scale.max(0.01));
        let fit = (bw / w).min(bh / h).max(0.01);
        let offset = ((bw - w * fit) / 2.0, (bh - h * fit) / 2.0);
        self.view = Affine::translate(offset) * Affine::scale(fit);
        let t = self.t();
        let changes = self.panel.borrow_mut().poll(t);
        self.panel
            .borrow_mut()
            .paint(&mut AnyRender(&mut scene), Affine::scale(scale) * self.view, t);
        self.hear(changes);
        scene
    }
}

/// A block's view drawn alone, scaled to its box, with no header: a mixer
/// strip's slot, a rack row. Its gestures are the panel's.
#[component]
pub fn EffectView(
    effect: String,
    held: Held,
    face: Option<String>,
    #[props(default)] feeds: Vec<(String, Vec<f64>)>,
    on_change: EventHandler<Vec<Change>>,
) -> Element {
    let faces = use_context::<Faces>();
    let held = use_held_tempo(held);
    let generation = *faces.generation.read();
    let package = faces
        .library
        .read()
        .ok()
        .and_then(|l| view::shown(&l, &effect, face.as_deref()).cloned());
    let Some(package) = package else { return rsx! {} };
    let key = format!("{}@{generation}", package.face.id());
    let on_heard = move |heard: Heard| {
        if !heard.changes.is_empty() {
            on_change.call(heard.changes);
        }
    };
    rsx! {
        div { "data-effect-view": "{effect}", "data-face": "{package.face.id()}", style: "width:100%; height:100%;",
            for key in [key.clone()] {
                Drawn { key: "{key}", package: Shared(Arc::clone(&package)), held: held.clone(), feeds: feeds.clone(), on_heard }
            }
        }
    }
}

/// One line naming a block's view and the algorithm it runs, and the Pro
/// settings a face keeps: what a narrow place says when it can't draw the
/// view.
#[component]
pub fn ViewLabel(effect: String, held: Held, face: Option<String>) -> Element {
    let faces = use_context::<Faces>();
    let _generation = *faces.generation.read();
    let Some(label) = faces
        .library
        .read()
        .ok()
        .and_then(|l| view::label(&l, &effect, face.as_deref(), &held))
    else {
        return rsx! {};
    };
    let algorithm = label.algorithm.clone().unwrap_or_default();
    let shown = if label.algorithm.is_none() || label.view == algorithm {
        label.view.clone()
    } else if label.view == "Pro" {
        format!("{algorithm} · Pro")
    } else {
        format!("{} · {algorithm}", label.view)
    };
    rsx! {
        div { "data-view-label": "{label.view}", "data-algorithm": "{algorithm}",
            style: "display:flex; align-items:center; gap:4px; height:16px; padding:0 6px; font-size:10px; color:#d9dde5; background:#121419; border-bottom:1px solid #2c313b; font-family:Fira Sans, DejaVu Sans, sans-serif; white-space:nowrap; overflow:hidden;",
            span { "{shown}" }
            if label.pro_settings > 0 {
                span { title: "{label.pro_settings} Pro settings kept", style: "width:6px; height:6px; border-radius:3px; background:#f7b955;" }
            }
        }
    }
}
