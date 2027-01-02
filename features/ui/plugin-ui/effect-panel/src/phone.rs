//! An effect on a phone: a live picture that is played with the fingers,
//! and under it pages of knobs four across. All of it comes from the
//! effect's package: the picture is its drawing for
//! [`Place::Phone`], the pages are its manifest's
//! [`phone`](effect_face::phone::Phone), and what is turned goes through the
//! same face as in a window on a desk, so it is the same control there.
//!
//! - [`PhoneFace`]: the whole effect.
//! - [`PhonePicture`]: the picture alone, for a page with other controls.
//! - [`Knob`]: a knob of a thumb's size.

mod brief;
mod controls;
mod deck;
mod knob;
mod strip;
pub(crate) use strip::StripKnobs;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::html::input_data::keyboard_types::NamedKey;
use dioxus::prelude::*;
use effect_face::phone::{Phone, of_band};
use effect_face::{BYPASS, Held, Place};
use face_library::{Library, Package};

pub use self::brief::brief;
pub use self::controls::{Kind, Shown};
pub use self::knob::Knob;
use crate::fingers::Fingers;
use crate::hand::{Hand, Heard};
use crate::surface::PanelSurface;
use crate::view::{Change, Looks};
use crate::window::{Drawn, Faces, Feeds, Playing, Shared, drawn_key, use_held_tempo, use_let_go, use_looks};
use deck::{Choices, Deck, Looked};

const STYLE: &str = include_str!("phone/phone.css");
/// The picture's height by its width: as it is drawn.
const TALL: f64 = 240.0 / 402.0;
/// The header's height, px.
const HEAD: f64 = 44.0;
/// The phone's width while it isn't known.
const WIDTH: f64 = 402.0;

/// Whether `effect` has a face for a phone.
#[must_use]
pub fn has(library: &Library, effect: &str) -> bool {
    on_a_phone(library, &Looks::default(), effect).is_some()
}

/// [`has`] of the library of this window's panels (none of them, where it has
/// none); `None` while what `effect` is drawn with is being read.
#[must_use]
pub fn use_has(effect: &str) -> Option<bool> {
    has_in(try_use_context::<Faces>().as_ref(), effect)
}

/// [`use_has`] of `faces`, this window's: for a callback, where no hook runs.
#[must_use]
pub fn has_in(faces: Option<&Faces>, effect: &str) -> Option<bool> {
    let Some(faces) = faces else {
        return Some(false);
    };
    let _ = faces.generation.read();
    if effect.is_empty() {
        return Some(false);
    }
    faces.library.want(effect);
    let has = faces.library.read().is_ok_and(|library| has(&library, effect));
    (has || !faces.library.is_loading(effect)).then_some(has)
}

/// The package `effect` is drawn with on a phone: the look chosen for it, or
/// the factory's where that has none for a phone.
fn on_a_phone(library: &Library, looks: &Looks, effect: &str) -> Option<Arc<Package>> {
    let looks = [looks.own(library, effect), library.pro(effect)];
    let package = looks
        .into_iter()
        .flatten()
        .find(|package| package.face.manifest().phone.is_some())?;
    Some(package.at(Some(Place::Phone)))
}

/// Values of the face that no block holds, as the picture has them.
#[derive(Debug, Clone, Default, PartialEq)]
struct Seen {
    own: BTreeMap<String, f64>,
    /// The band picked in the picture.
    picked: Option<u32>,
}

/// What a picture and the controls under it share.
#[derive(Clone, PartialEq)]
struct Wired {
    playing: Playing,
    /// Overlapping touches stay one undo step until the last release.
    holds: Rc<std::cell::Cell<usize>>,
    seen: Signal<Seen>,
    /// The controls in a finger, by address: said at the top of the picture.
    says: Signal<Vec<String>>,
    /// The file that is chosen now, by its key.
    picking: Signal<Option<String>>,
    on_change: EventHandler<Vec<Change>>,
    on_hold: Option<EventHandler<bool>>,
}

fn use_wired(on_change: EventHandler<Vec<Change>>, on_hold: Option<EventHandler<bool>>) -> Wired {
    let wired = Wired {
        playing: use_hook(Playing::default),
        holds: use_hook(Rc::default),
        seen: use_signal(Seen::default),
        says: use_signal(Vec::new),
        picking: use_signal(|| None),
        on_change,
        on_hold,
    };
    let heard = wired.clone();
    use_let_go(&wired.playing, move |last| heard.hear(last));
    wired
}

impl Wired {
    /// `act` done to the panel, what it changed handed on.
    fn act(&self, act: impl FnOnce(&mut Hand, &mut PanelSurface, f64) -> Heard) {
        if let Some(heard) = self.playing.act(act) {
            self.hear(heard);
        }
    }

    fn hear(&self, heard: Heard) {
        self.look();
        let (asked, changes): (Vec<Change>, Vec<Change>) =
            (heard.changes.into_iter()).partition(|change| matches!(change, Change::Pick(_) | Change::Ask(_)));
        for asked in asked {
            if let Change::Pick(key) = asked {
                let mut picking = self.picking;
                picking.set(Some(key));
            }
        }
        let hold = |now: bool| {
            if heard.held != Some(now) {
                return;
            }
            let before = self.holds.get();
            let after = if now { before + 1 } else { before.saturating_sub(1) };
            self.holds.set(after);
            if let Some(on_hold) = self.on_hold.filter(|_| (before == 0) != (after == 0)) {
                on_hold.call(now);
            }
        };
        hold(true);
        if !changes.is_empty() {
            self.on_change.call(changes);
        }
        hold(false);
    }

    /// Reads what the face alone knows.
    fn look(&self) {
        let now = self.playing.act(|_, panel, _| Seen {
            own: panel.own_values().clone(),
            picked: panel.picked(),
        });
        let mut seen = self.seen;
        if let Some(now) = now.filter(|now| *seen.peek() != *now) {
            seen.set(now);
        }
    }

    fn set(&self, address: &str, value: f64) {
        self.act(|_, panel, _| Heard {
            changes: panel.set(address, value),
            ..Heard::default()
        });
    }

    /// Control `address` `along` its travel, 0 to 1.
    fn turn(&self, address: &str, along: f64) {
        self.act(|_, panel, _| {
            let to = panel.package().face.at_travel(address, along);
            Heard {
                changes: to.map(|to| panel.set(address, to)).unwrap_or_default(),
                ..Heard::default()
            }
        });
    }

    fn reset(&self, address: &str) {
        self.act(|_, panel, _| Heard {
            changes: panel.reset(address).unwrap_or_default(),
            ..Heard::default()
        });
    }

    fn typed(&self, address: &str, text: &str) {
        self.act(|_, panel, _| Heard {
            changes: panel.typed(address, text).unwrap_or_default(),
            ..Heard::default()
        });
    }

    fn pick(&self, n: u32) {
        self.act(|_, panel, _| {
            panel.pick_item(n);
            Heard::default()
        });
    }

    /// A finger took control `address` of the deck, or let go of what it had.
    fn hold(&self, address: &str, on: bool) {
        let mut says = self.says;
        says.write().retain(|held| held != address);
        if on {
            says.write().push(address.to_owned());
        }
        self.hear(Heard {
            held: Some(on),
            ..Heard::default()
        });
    }
}

/// What is drawn where an effect has no package, or not yet.
fn instead(faces: &Faces, effect: &str) -> Element {
    if faces.library.is_loading(effect) {
        return rsx! { div { "data-panel-loading": "", style: "width:100%; height:100%;" } };
    }
    rsx! { div { style: "color:#8e9097; padding:16px;", "No interface for {effect}." } }
}

/// `effect`'s package for a phone, read if it wasn't.
fn use_package(effect: &str) -> Result<Arc<Package>, Element> {
    let faces = use_context::<Faces>();
    let looks = use_looks();
    let _ = faces.generation.read();
    faces.library.want(effect);
    let package = faces.library.read().ok().and_then(|library| on_a_phone(&library, &looks, effect));
    package.ok_or_else(|| instead(&faces, effect))
}

/// `effect`'s live picture alone, as wide as its box and from its top, which
/// is right for one 0.56 to 0.63 as high as wide: a finger takes the nearest
/// handle, a tap on empty ground adds a band where there can be one, two
/// fingers spread it. What is held is said at its top. `only`: the band
/// meant, from 1. `on_press`: a press without a slide, which then adds no
/// band; `on_take`: the parameters a finger took hold of.
#[component]
pub fn PhonePicture(
    #[props(default)] fill_graph: bool,
    effect: String,
    held: Held,
    #[props(default)] files: effect_face::Files,
    live: Option<Callback<(), Feeds>>,
    only: Option<u32>,
    on_change: EventHandler<Vec<Change>>,
    on_hold: Option<EventHandler<bool>>,
    on_press: Option<EventHandler<()>>,
    on_take: Option<EventHandler<Vec<String>>>,
) -> Element {
    let held = use_held_tempo(held);
    let wired = use_wired(on_change, on_hold);
    let picks = wired.clone();
    let package = use_package(&effect);
    let bands = package
        .as_ref()
        .ok()
        .and_then(|package| package.face.manifest().phone.as_ref()?.bands.first().cloned());
    use_effect(use_reactive!(|(only, bands)| {
        let (Some(n), Some(bands)) = (only, bands) else { return };
        match &bands.picked {
            Some(address) => picks.set(address, f64::from(n) - 1.0),
            None => picks.pick(n),
        }
    }));
    let package = match package {
        Ok(package) => package,
        Err(instead) => return instead,
    };
    rsx! {
        style { {STYLE} }
        div { class: "pf", "data-phone-picture-of": "{effect}",
            // The picture has already distinguished a press from a drag.
            onclick: move |event| event.stop_propagation(),
            Picture { fill_graph, package: Shared(package), held, files, live, wired, on_press, on_take }
        }
    }
}

/// All of `effect`, called `name` and on `track`, in the whole of its box.
/// `before` stands first in its header; `on_macros`: it has a way to the
/// macros.
#[component]
pub fn PhoneFace(
    effect: String,
    name: String,
    #[props(default)] track: String,
    #[props(default)] before: Option<Element>,
    held: Held,
    #[props(default)] files: effect_face::Files,
    live: Option<Callback<(), Feeds>>,
    on_change: EventHandler<Vec<Change>>,
    on_hold: Option<EventHandler<bool>>,
    on_macros: Option<Callback<()>>,
) -> Element {
    let held = use_held_tempo(held);
    let wired = use_wired(on_change, on_hold);
    let looked = Looked {
        page: use_signal(|| 0),
        nth: use_signal(|| [1, 1]),
        sheet: use_signal(|| None),
        typing: use_signal(|| None),
    };
    let mut narrow = use_signal(String::new);
    let mut size = use_signal(|| (0.0_f64, 0.0_f64));
    let mut was = use_signal(|| None::<(String, u32)>);
    let sources = try_use_context::<crate::window::FileSources>();
    let package = match use_package(&effect) {
        Ok(package) => package,
        Err(instead) => return instead,
    };
    let Some(phone) = package.face.manifest().phone.clone() else {
        return rsx! {};
    };
    let seen = wired.seen.read().clone();
    let shown = Shown {
        face: &package.face,
        held: &held,
        own: &seen.own,
    };
    let Looked {
        mut page,
        mut sheet,
        typing,
        ..
    } = looked;
    // The picture turned to something else, or another band picked in it: the
    // page of that.
    let pages = shown.pages(&phone);
    let open = pages.iter().find(|(at, _)| *at == *page.peek()).map(|(_, page)| *page);
    if open.is_some_and(|open| !shown.is_turned_to(open)) {
        let there = pages.iter().find(|(_, page)| page.sets.is_some() && shown.is_turned_to(page));
        page.set(there.map_or(0, |(at, _)| *at));
    }
    let band = (shown.in_hand(&phone)).and_then(|bands| Some((bands.name.clone(), shown.band(bands, seen.picked)?)));
    if *was.peek() != band {
        let same_group = was.peek().as_ref().zip(band.as_ref()).is_some_and(|(old, new)| old.0 == new.0);
        let its = |page: &effect_face::phone::Page| page.of.is_some() && page.of.as_ref() == band.as_ref().map(|(name, _)| name);
        let on_it = open.is_some_and(its);
        if let Some((at, _)) = pages.iter().find(|(_, page)| its(page)).filter(|_| !on_it && same_group) {
            page.set(*at);
        }
        was.set(band);
    }
    let on = shown.is_on();
    let (wide, tall) = size();
    let width = if wide > 0.0 { wide } else { WIDTH };
    // On its side a phone has the picture beside the controls.
    let beside = wide > tall && tall > 0.0;
    let across = if beside { (wide * 0.5).min((tall - HEAD) / TALL) } else { width };
    let height = if beside || tall <= 0.0 {
        across * TALL
    } else {
        (tall - HEAD - deck::height(width)).clamp(width * 0.44, width * TALL)
    };
    let typed = typing.read().clone().map(|(address, text)| {
        let (name, _) = shown.called(&phone, &address);
        (name, shown.text(&address), address, text)
    });
    let picker = wired.picking.read().clone().and_then(|key| {
        let (_, spec) = package.face.files().find(|(k, _)| *k == key)?;
        Some((key, spec.label.clone(), spec.accepts.clone()))
    });
    rsx! {
        style { {STYLE} }
        div { class: "pf", class: if beside { "beside" }, "data-phone-face": "{effect}", "data-on": "{on}",
            onresize: move |event| if let Ok(now) = event.get_content_box_size() && size() != (now.width, now.height) {
                size.set((now.width, now.height));
            },
            div { class: "pf-head",
                {before}
                button { class: "pf-power", "data-phone-power": "{on}", aria_label: if on { "Switch {name} off" } else { "Switch {name} on" }, aria_pressed: "{on}",
                    onclick: move |_| on_change.call(vec![Change::Bypass(on)]),
                    svg { width: "20", height: "20", view_box: "0 0 20 20",
                        path { d: "M10 2.5V9.5M5.9 5A7 7 0 1 0 14.1 5", fill: "none", stroke: if on { phone.light.clone() } else { "#6c6e75".to_owned() }, stroke_width: "2", stroke_linecap: "round" }
                    }
                }
                b { "{name}" }
                span { class: "of", "{track}" }
                if let Some(on_macros) = on_macros {
                    button { class: "pf-macros", "data-phone-macros": "", onclick: move |_| on_macros.call(()), "Macros" }
                }
            }
            div { class: "pf-body", class: if !on { "off" },
                div { class: "pf-picture", style: "width:{across}px; height:{height}px;",
                    Picture { package: Shared(Arc::clone(&package)), held: held.clone(), files: files.clone(), live, wired: wired.clone() }
                }
                div { class: "pf-deck",
                    Deck { package: Shared(Arc::clone(&package)), held: held.clone(), files: files.clone(), seen: seen.clone(), wired: wired.clone(), looked, width: if beside { wide - across } else { width } }
                }
            }
            if let Some(address) = sheet.read().clone() {
                Choices { package: Shared(Arc::clone(&package)), address, held: held.clone(), seen: seen.clone(), light: phone.light.clone(), wired: wired.clone(), on_close: move |()| sheet.set(None) }
            }
            if let Some((name, now, address, text)) = typed {
                Typing { name, now, address, text, typing, wired: wired.clone() }
            }
            if let Some((key, label, accepts)) = picker {
                crate::picker::FilePicker {
                    label,
                    offered: sources.as_ref().map_or_else(|| crate::files::in_signal_home(&accepts), |s| (s.0)(&accepts)),
                    chosen: package.face.file(&key, &files),
                    narrow,
                    on_pick: {
                        let (package, files, mut picking) = (Arc::clone(&package), files.clone(), wired.picking);
                        move |path: Option<String>| {
                            if let Some(change) = crate::view::choose_file(&package.face, &key, path.as_deref(), &files) {
                                on_change.call(vec![change]);
                            }
                            narrow.set(String::new());
                            picking.set(None);
                        }
                    },
                    on_close: {
                        let mut picking = wired.picking;
                        move |()| picking.set(None)
                    },
                }
            }
        }
    }
}

/// The picture with the fingers on it, and at its top what they hold.
#[component]
fn Picture(
    #[props(default)] fill_graph: bool,
    package: Shared,
    held: Held,
    files: effect_face::Files,
    live: Option<Callback<(), Feeds>>,
    wired: Wired,
    on_press: Option<EventHandler<()>>,
    on_take: Option<EventHandler<Vec<String>>>,
) -> Element {
    let fingers = use_hook(|| {
        let fingers = if on_press.is_some() {
            Fingers::for_presses()
        } else {
            Fingers::default()
        };
        Rc::new(RefCell::new(fingers))
    });
    let touched = Rc::clone(&fingers);
    let seen = wired.seen.read().clone();
    let face = &package.0.face;
    let Some(phone) = face.manifest().phone.as_ref() else {
        return rsx! {};
    };
    let shown = Shown {
        face,
        held: &held,
        own: &seen.own,
    };
    let spread = shown.in_hand(phone).and_then(|bands| {
        let address = of_band(bands.spread.as_ref()?, shown.band(bands, seen.picked)?);
        let value = shown.value(&address);
        Some((address, value))
    });
    let said = said(&wired.says.read(), shown, phone);
    // What a finger does, and then what it holds.
    type Gesture<'a> = dyn FnMut(&mut Fingers, (&mut Hand, &mut PanelSurface), f64) -> Heard + 'a;
    let touch = {
        let wired = wired.clone();
        move |act: &mut Gesture<'_>| {
            let mut fingers = fingers.borrow_mut();
            wired.act(|hand, panel, t| act(&mut fingers, (hand, panel), t));
            let holds = match fingers.spreads() {
                Some(address) => vec![address.to_owned()],
                None if fingers.hold() => wired.playing.act(|_, panel, _| panel.touched()).unwrap_or_default(),
                None => Vec::new(),
            };
            let mut says = wired.says;
            if *says.peek() != holds {
                if let Some(on_take) = on_take.filter(|_| !holds.is_empty()) {
                    let parameters = wired.playing.act(|_, panel, _| written(panel, &holds));
                    on_take.call(parameters.unwrap_or_default());
                }
                says.set(holds);
            }
        }
    };
    let (down, moved, up, cancel) = (touch.clone(), touch.clone(), touch.clone(), touch);
    let (from, to) = (wired.playing.clone(), wired.playing.clone());
    let heard = wired.clone();
    rsx! {
        div { class: "pf-drawn",
            div { class: "pf-fades", div { class: "pf-scene", style: "padding-bottom:{TALL * 100.0}%;", div { class: "pf-whole",
                for key in [drawn_key(&package.0)] {
                    Drawn { key: "{key}", fill_graph, package: package.clone(), held: held.clone(), live, files: files.clone(), playing: wired.playing.clone(), by_fingers: true, on_heard: {
                    let heard = heard.clone();
                    move |last| heard.hear(last)
                } }
                }
            } } }
            div { class: "pf-fingers", "data-phone-picture": "", "data-pointer-capture": "",
                onpointerdown: move |event: PointerEvent| {
                    if !fill_graph { event.prevent_default(); }
                    event.stop_propagation();
                    let at = event.element_coordinates();
                    let finger = (event.pointer_id(), from.designed(at.x, at.y));
                    down(&mut |fingers, played, t| fingers.down(played, finger, spread.clone(), t));
                },
                onpointermove: move |event: PointerEvent| {
                    let at = event.element_coordinates();
                    let finger = (event.pointer_id(), to.designed(at.x, at.y));
                    moved(&mut |fingers, played, t| fingers.moved(played, finger, t));
                },
                onpointerup: move |event: PointerEvent| {
                    up(&mut |fingers, played, t| fingers.up(played, event.pointer_id(), t));
                    let pressed = touched.borrow().was_a_press();
                    if let Some(on_press) = on_press.filter(|_| pressed) {
                        on_press.call(());
                    }
                },
                onpointercancel: move |_| cancel(&mut |fingers, played, t| fingers.cancel(played, t)),
            }
            if let Some(Said { band, values }) = said {
                div { class: "pf-says", "data-phone-says": "",
                    if let Some((n, colour)) = band {
                        i { style: "color:{colour};", "{n}" }
                    }
                    for (name, value) in values {
                        span { key: "{name}", "{name}" b { "{value}" } }
                    }
                }
            }
        }
    }
}

/// The parameters that the controls `addresses` write.
fn written(panel: &PanelSurface, addresses: &[String]) -> Vec<String> {
    let controls = addresses.iter().filter_map(|address| panel.package().face.control(address));
    controls
        .flat_map(|control| control.writes.iter().map(|(id, _)| id.clone()))
        .collect()
}

/// What is said of what a finger holds.
#[derive(Debug, Clone, PartialEq)]
struct Said {
    /// Its band and the band's colour.
    band: Option<(u32, String)>,
    /// Each control's name and value.
    values: Vec<(String, String)>,
}

fn said(holds: &[String], shown: Shown<'_>, phone: &Phone) -> Option<Said> {
    let mut band = None;
    let values: Vec<(String, String)> = (holds.iter())
        .map(|address| {
            let (name, of) = shown.called(phone, address);
            band = band.take().or(of.map(|(bands, n)| (n, shown.tint(bands, n))));
            (name, shown.text(address))
        })
        .filter(|(name, _)| !name.is_empty())
        .collect();
    (!values.is_empty()).then_some(Said { band, values })
}

/// A value typed: at the top of the page, where a keyboard doesn't cover it.
#[component]
fn Typing(name: String, now: String, address: String, text: String, mut typing: Signal<Option<(String, String)>>, wired: Wired) -> Element {
    let _keyboard = use_hook(|| Rc::new(keyboard_focus::claim()));
    let enter = {
        let (wired, address) = (wired.clone(), address.clone());
        move || {
            let text = typing.write().take().map(|(_, text)| text).unwrap_or_default();
            if !text.trim().is_empty() {
                wired.typed(&address, &text);
            }
        }
    };
    let mut entered = enter.clone();
    let mut enter = enter;
    let back = address.clone();
    rsx! {
        div { class: "pf-scrim", "data-phone-away": "", onclick: move |_| typing.set(None) }
        div { class: "pf-typing", role: "dialog", aria_label: "{name}", "data-phone-typing": "{address}",
            div { class: "row", b { "{name}" }
                button { "data-phone-typed": "reset", onclick: move |_| {
                    typing.set(None);
                    wired.reset(&back);
                }, "Reset" }
            }
            div { class: "row",
                input { autofocus: true, value: "{text}", placeholder: "{now}",
                    oninput: move |event| typing.set(Some((address.clone(), event.value()))),
                    onkeydown: move |event: KeyboardEvent| match event.key() {
                        Key::Named(NamedKey::Enter) => entered(),
                        Key::Named(NamedKey::Escape) => typing.set(None),
                        _ => {}
                    },
                }
                button { class: "main", "data-phone-typed": "set", onclick: move |_| enter(), "Set" }
            }
        }
    }
}

/// The controls of a block's on/off, for a host that shows it itself.
#[must_use]
pub fn is_on(held: &Held) -> bool {
    held.get(BYPASS).is_none_or(|on| *on >= 0.5)
}
