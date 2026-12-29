//! The controls under a picture: pages of cells that all have one size, a
//! row to pick the page and one to pick the band.

use dioxus::html::{ScrollLogicalPosition, ScrollToOptions};
use dioxus::prelude::*;
use effect_face::Held;
use effect_face::phone::{Bands, Each, of_band};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::brief::brief;
use super::controls::{Kind, Shown};
use super::knob::{Knob, TALL, caption};
use super::{Seen, Wired};
use crate::window::Shared;

/// The most a knob is across, px.
const LARGEST: f64 = 98.0;
/// Beside the four, px.
const SIDES: f64 = 12.0;

fn knob_size(width: f64) -> f64 {
    ((width - SIDES) / 4.0).clamp(60.0, LARGEST)
}

/// A tab row, two rows of controls, their gap and padding.
pub(super) fn height(width: f64) -> f64 {
    let size = knob_size(width);
    44.0 + 2.0 * (size * TALL + caption(size) * 1.3).ceil() + 10.0 + 18.0
}

/// What of the deck is looked at.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Looked {
    /// The page, by its place among all there can be.
    pub page: Signal<usize>,
    /// Which of the same, on a page that has several
    /// ([`effect_face::phone::Page::each`]).
    pub nth: Signal<[u32; 2]>,
    /// The choice whose list is up, by its control's address.
    pub sheet: Signal<Option<String>>,
    /// The value being typed: its control's address and the text so far.
    pub typing: Signal<Option<(String, String)>>,
}

/// `width`: of the page, px.
#[component]
pub(super) fn Deck(
    package: Shared,
    held: Held,
    files: effect_face::Files,
    seen: Seen,
    wired: Wired,
    looked: Looked,
    width: f64,
) -> Element {
    let tabs: Rc<RefCell<BTreeMap<usize, Rc<MountedData>>>> = use_hook(Rc::default);
    let face = &package.0.face;
    let Some(phone) = face.manifest().phone.clone() else {
        return rsx! {};
    };
    let shown = Shown {
        face,
        held: &held,
        own: &seen.own,
    };
    let Looked { mut page, mut nth, .. } = looked;
    let pages = shown.pages(&phone);
    let Some((at, on)) = pages.iter().find(|(at, _)| *at == page()).or(pages.first()).copied() else {
        return rsx! {};
    };
    let bands = phone.bands_of(on);
    let band = bands.and_then(|bands| shown.band(bands, seen.picked));
    let most = |at: usize| on.each.get(at).map_or(1, |each| each.most);
    let item = [nth()[0].clamp(1, most(0)), nth()[1].clamp(1, most(1))];
    let of = if bands.is_some() { [band.unwrap_or(1), 1] } else { item };
    let light = match bands.zip(band) {
        Some((bands, n)) => shown.tint(bands, n),
        None => phone.light.clone(),
    };
    let names: Vec<(usize, String)> = pages.iter().map(|(at, page)| (*at, page.name.clone())).collect();
    // With no band there is nothing on a band's page.
    let empty = bands.is_some() && band.is_none();
    let cells = if empty { Vec::new() } else { shown.cells(on, of) };
    let size = knob_size(width);
    let chips = bands.map(|bands| {
        let there = shown.bands(bands).into_iter();
        there.map(|n| (n, shown.tint(bands, n))).collect::<Vec<_>>()
    });
    let turns: Vec<Option<effect_face::phone::Set>> = pages.iter().map(|(_, page)| page.sets.clone()).collect();
    rsx! {
        div { class: "pf-tabs", role: "tablist", "data-phone-tabs": "",
            for ((place, name), sets) in names.into_iter().zip(turns) {
                button { key: "{place}", role: "tab", "data-phone-page": "{name}", aria_selected: "{place == at}", class: if place == at { "on" },
                    onmounted: {
                        let tabs = Rc::clone(&tabs);
                        move |event| { tabs.borrow_mut().insert(place, event.data()); }
                    },
                    onclick: {
                        let tabs = Rc::clone(&tabs);
                        let wired = wired.clone();
                        move |_| {
                            if let Some(set) = &sets {
                                wired.set(&set.at, set.to);
                            }
                            if let Some(tab) = tabs.borrow().get(&place).cloned() {
                                spawn(async move {
                                    // Hosts without programmatic scrolling still allow swiping.
                                    let _ = tab.scroll_to_with_options(ScrollToOptions {
                                        behavior: ScrollBehavior::Instant,
                                        vertical: ScrollLogicalPosition::Nearest,
                                        horizontal: ScrollLogicalPosition::Nearest,
                                    }).await;
                                });
                            }
                            page.set(place);
                            nth.set([1, 1]);
                        }
                    },
                    "{name}"
                }
            }
        }
        for (row, each) in on.each.iter().cloned().enumerate() {
            Numbers { key: "{row}", each, light: phone.light.clone(), at: item[row.min(1)], on_pick: move |n| {
                let mut to = item;
                to[row.min(1)] = n;
                nth.set(to);
            } }
        }
        if let Some((bands, chips)) = bands.cloned().zip(chips).filter(|(_, chips)| !chips.is_empty()) {
            BandRow { bands, chips, band, wired: wired.clone() }
        }
        if empty {
            p { class: "pf-none", "Tap the picture for a band" }
        }
        div { class: "pf-cells", style: "grid-template-columns:repeat(4, minmax(0,1fr)); padding:6px {SIDES / 2.0}px 12px;",
            for (address, name) in cells {
                ControlCell {
                    key: "{address}",
                    file: file_of(&package, &address, &files),
                    kind: shown.kind(&address),
                    text: shown.text(&address),
                    address,
                    name,
                    size,
                    light: light.clone(),
                    wired: wired.clone(),
                    looked,
                }
            }
        }
    }
}

/// The name of the file cell `address` chooses, if it is a file's.
fn file_of(package: &Shared, address: &str, files: &effect_face::Files) -> Option<String> {
    let face = &package.0.face;
    let is_one = face.files().any(|(key, _)| key == address);
    is_one.then(|| {
        face.file(address, files)
            .map_or_else(|| "Choose".into(), |path| crate::view::file_name(&path))
    })
}

fn chip(colour: &str, on: bool) -> String {
    if on { format!("color:{colour};") } else { String::new() }
}

/// Which one of the same the page is about.
#[component]
fn Numbers(each: Each, light: String, at: u32, on_pick: EventHandler<u32>) -> Element {
    rsx! {
        div { class: "pf-bands",
            span { "{each.name}" }
            for n in 1..=each.most {
                button { key: "{n}", "data-phone-item": "{n}", aria_label: "{each.name} {n}", aria_pressed: "{n == at}", style: chip(&light, n == at), onclick: move |_| on_pick.call(n), "{n}" }
            }
        }
    }
}

/// The bands there are, in their colours, and the picked one taken away.
#[component]
fn BandRow(bands: Bands, chips: Vec<(u32, String)>, band: Option<u32>, wired: Wired) -> Element {
    let Bands { name, used, picked, .. } = bands;
    let used = used.zip(band);
    rsx! {
        div { class: "pf-bands",
            for (n, colour) in chips {
                button { key: "{n}", "data-phone-band": "{n}", aria_label: "{name} {n}", aria_pressed: "{band == Some(n)}", style: chip(&colour, band == Some(n)),
                    onclick: {
                        let (wired, picked) = (wired.clone(), picked.clone());
                        move |_| match &picked {
                            Some(address) => wired.set(address, f64::from(n) - 1.0),
                            None => wired.pick(n),
                        }
                    },
                    "{n}"
                }
            }
            if let Some((used, n)) = used {
                button { class: "away", "data-phone-band-away": "{n}", aria_label: "Take {name} {n} away", onclick: move |_| wired.set(&of_band(&used, n), 0.0),
                    svg { width: "18", height: "18", view_box: "0 0 18 18", path { d: "M4 4L14 14M14 4L4 14", stroke: "#ffffff", stroke_opacity: "0.42", stroke_width: "2", stroke_linecap: "round", fill: "none" } }
                }
            }
        }
    }
}

/// One control: a knob, a switch, or what opens the list of its choices.
#[component]
fn ControlCell(
    address: String,
    name: String,
    kind: Option<Kind>,
    text: String,
    file: Option<String>,
    size: f64,
    light: String,
    wired: Wired,
    looked: Looked,
) -> Element {
    let Looked { mut sheet, mut typing, .. } = looked;
    if let Some(file) = file {
        let mut picking = wired.picking;
        return rsx! {
            Key { address: address.clone(), name, text: file, opens: true, size, light, on_press: move |()| picking.set(Some(address.clone())) }
        };
    }
    match kind {
        Some(Kind::Knob { at, from, signed }) => {
            let text = brief(&text, signed);
            let (turned, reset, typed, held) = (address.clone(), address.clone(), address.clone(), address.clone());
            let (turn, back, hold) = (wired.clone(), wired.clone(), wired);
            rsx! {
                Knob {
                    id: address, name, text, at, from, size, light,
                    on_turn: move |at: f64| turn.turn(&turned, at),
                    on_hold: move |on: bool| hold.hold(&held, on),
                    on_reset: move |()| back.reset(&reset),
                    on_type: move |()| typing.set(Some((typed.clone(), String::new()))),
                }
            }
        }
        Some(Kind::Switch { on }) => {
            let to = if on { 0.0 } else { 1.0 };
            let id = address.clone();
            rsx! { Key { address: id, name, text, on: Some(on), size, light, on_press: move |()| wired.set(&address, to) } }
        }
        Some(Kind::Choice { at, names }) => {
            let id = address.clone();
            // One of two is the other when it's pressed.
            let two = names.len() == 2;
            rsx! {
                Key { address: id, name, text, opens: !two, size, light,
                    on_press: move |()| if two { wired.set(&address, 1.0 - at as f64) } else { sheet.set(Some(address.clone())) },
                }
            }
        }
        None => rsx! {},
    }
}

/// A cell that is pressed: what it is at, in plain words as high as a finger.
#[component]
fn Key(
    address: String,
    name: String,
    text: String,
    /// A switch, and how it is.
    on: Option<bool>,
    /// It opens a list.
    #[props(default)]
    opens: bool,
    size: f64,
    light: String,
    on_press: EventHandler<()>,
) -> Element {
    let colour = match on {
        Some(true) => format!("color:{light};"),
        Some(false) => "color:#ffffff6b;".to_owned(),
        None => String::new(),
    };
    let letters = match text.chars().count() {
        0..=9 => 0.155,
        _ => 0.13,
    } * size;
    rsx! {
        button { class: "pf-key", "data-phone-key": "{address}", "data-phone-value": "{text}", aria_label: "{name}: {text}", onclick: move |_| on_press.call(()),
            div { class: "pf-dial", style: "width:100%; height:{size * TALL}px;",
                div { class: "pf-press", style: "font-size:{letters:.1}px; {colour}", span { "{text}" }
                    if opens {
                        svg { width: "10", height: "6", view_box: "0 0 10 6", path { d: "M1 1L5 5L9 1", stroke: "#ffffff", stroke_opacity: "0.42", stroke_width: "1.6", fill: "none", stroke_linecap: "round" } }
                    }
                }
            }
            span { class: "pf-name", style: "font-size:{caption(size)}px;", "{name}" }
        }
    }
}

/// The list of control `address`'s choices, up from below.
#[component]
pub(super) fn Choices(
    package: Shared,
    address: String,
    held: Held,
    seen: Seen,
    light: String,
    wired: Wired,
    on_close: EventHandler<()>,
) -> Element {
    let face = &package.0.face;
    let shown = Shown {
        face,
        held: &held,
        own: &seen.own,
    };
    let Some(Kind::Choice { at, names }) = shown.kind(&address) else {
        return rsx! {};
    };
    let name = face
        .manifest()
        .phone
        .as_ref()
        .map(|phone| shown.called(phone, &address).0)
        .unwrap_or_default();
    let columns = if names.len() > 7 { 2 } else { 1 };
    rsx! {
        div { class: "pf-scrim", "data-phone-away": "", onclick: move |_| on_close.call(()) }
        div { class: "pf-sheet", role: "dialog", aria_label: "{name}", "data-phone-sheet": "{address}",
            div { class: "pf-sheet-name", "{name}" }
            div { class: "pf-list", style: "grid-template-columns:repeat({columns}, minmax(0,1fr));",
                for (n, choice) in names.into_iter().enumerate() {
                    button { key: "{n}", "data-phone-choice": "{choice}", aria_pressed: "{n == at}", class: if n == at { "on" }, style: if n == at { "color:{light};" },
                        onclick: {
                            let (wired, address) = (wired.clone(), address.clone());
                            move |_| {
                                wired.set(&address, n as f64);
                                on_close.call(());
                            }
                        },
                        "{choice}"
                    }
                }
            }
        }
    }
}
