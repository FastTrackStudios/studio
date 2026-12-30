//! The kit, as it stands on stage or as pads. A press strikes a drum and
//! chooses it.

use dioxus::prelude::*;
use sound_layers::{Action, Instrument, Part, PartChange, PartId};

use crate::{
    colour,
    controls::{DIM, Drag, Grip, Hands, Letter, MUTED, SOLOED, Slider, TEXT, arc, dot},
    drums::{Look, Place, WIDTH, places},
    edit::{Dial, strength},
};

/// A press on a drum: chosen, and struck as hard as it was low.
fn press(hands: Hands, part: PartId, down: f64) {
    let (mut chosen, mut struck) = (hands.part, hands.struck);
    if *chosen.peek() != Some(part) {
        chosen.set(Some(part));
    }
    if hands.drag.peek().is_some() {
        // A slider on it was taken hold of.
        return;
    }
    let velocity = strength(down);
    struck.set(Some((part, velocity)));
    hands.strike.call((part, velocity));
}

/// The kit from above, one of the stage's units `scale` points.
#[component]
pub(crate) fn Stage(kit: Instrument, scale: f64) -> Element {
    let hands: Hands = use_context();
    let (places, height) = places(&kit);
    let (chosen, struck) = (*hands.part.read(), *hands.struck.read());
    rsx! {
        div { "data-kit-stage": "",
            style: "position:relative; flex:0 0 auto; width:{WIDTH * scale}px; height:{height * scale}px;",
            for place in places {
                if let Some(part) = kit.part(place.part) {
                    Drum {
                        key: "{place.part.0}",
                        part: part.clone(), place, scale,
                        chosen: chosen == Some(place.part),
                        heard: kit.heard(part),
                        struck: struck.filter(|(part, _)| *part == place.part).map(|(_, velocity)| velocity),
                    }
                }
            }
        }
    }
}

/// The dots of a drum's layers: how many sounds it has, and which are on.
#[component]
fn Layers(part: Part, hue: f64) -> Element {
    let dots = part.layers.iter().enumerate().take(8);
    let dots = dots.map(|(at, layer)| (layer.id.0, colour::layer(hue, at), if part.sounds(layer) { 1.0 } else { 0.3 }));
    rsx! {
        div { style: "display:flex; justify-content:center; gap:4px; height:5px; margin-top:4px;",
            for (id, colour, shade) in dots {
                div { key: "{id}", style: "width:5px; height:5px; border-radius:50%; background:{colour}; opacity:{shade};" }
            }
        }
    }
}

#[component]
fn Drum(part: Part, place: Place, scale: f64, chosen: bool, heard: bool, struck: Option<u8>) -> Element {
    let hands: Hands = use_context();
    let Place {
        x, y, radius, hue, look, ..
    } = place;
    let size = radius * 2.0 * scale;
    let extra = ((44. - size) / 2.).max(0.);
    let (left, top) = ((x - radius) * scale, (y - radius) * scale);
    let (id, colour) = (part.id, colour::drum(hue));
    let level = Dial::Level.parameter().normalize(part.level_db.into()).get();
    let lit = chosen || struck.is_some();
    let corner = if look == Look::Pad { "28%" } else { "50%" };
    let ground = match (lit, look) {
        (true, _) => format!("radial-gradient(circle at 50% 50%, {colour}70, #1c1c1c 78%)"),
        (false, Look::Metal) => "radial-gradient(circle at 50% 50%, #2e2e2e, #1b1b1b 45%, #141414)".to_owned(),
        (false, _) => "radial-gradient(circle at 42% 26%, #303030, #1a1a1a 58%, #101010)".to_owned(),
    };
    let glow = if lit {
        format!("0 0 {}px {colour}80", (size * 0.2).round())
    } else {
        "0 4px 12px #000000aa".to_owned()
    };
    let shade = if heard { 1.0 } else { 0.42 };
    let (track, ring) = (arc(0.0, 1.0, 48.0), arc(0.0, level, 48.0));
    let (dot_x, dot_y) = dot(level, 48.0);
    // A name fits its drum: a small one has a small one.
    let letters = (size * 0.13).clamp(9.0, 15.0);
    let name_top = if look == Look::Metal && size > 70.0 {
        size * 0.62
    } else {
        size * 0.5 - letters
    };
    let weight = if chosen { 700 } else { 500 };
    rsx! {
        div {
            "data-drum": "{part.name}", "data-chosen": "{chosen}",
            title: "Click to hear it: harder further down",
            style: "position:absolute; left:{left-extra}px; top:{top-extra}px; width:{size+extra*2.}px; height:{size+extra*2.}px; cursor:pointer; opacity:{shade};",
            onpointerdown: move |event: PointerEvent| press(hands, id, event.element_coordinates().y / (size+extra*2.)),
            div { style: "position:absolute; pointer-events:none; left:{extra}px; top:{extra}px; width:{size}px; height:{size}px;",
            div { style: "pointer-events:none; position:absolute; left:4%; top:4%; width:92%; height:92%; box-sizing:border-box; border-radius:{corner}; border:1px solid #ffffff14; background:{ground}; box-shadow:{glow};" }
            svg { style: "pointer-events:none; position:absolute; left:0; top:0;", width: "{size}", height: "{size}", view_box: "0 0 100 100",
                match look {
                    Look::Metal => rsx! {
                        for ring in [40.0, 34.0, 28.0, 22.0] {
                            circle { key: "{ring}", cx: "50", cy: "50", r: "{ring}", fill: "none", stroke: "#ffffff", stroke_opacity: "0.06", stroke_width: "0.8" }
                        }
                        circle { cx: "50", cy: "50", r: "10", fill: "#262626", stroke: "#ffffff", stroke_opacity: "0.12", stroke_width: "0.8" }
                        circle { cx: "50", cy: "50", r: "1.8", fill: "#050505" }
                    },
                    Look::Skin => rsx! {
                        circle { cx: "50", cy: "50", r: "41", fill: "none", stroke: "#000000", stroke_opacity: "0.55", stroke_width: "1.6" }
                        circle { cx: "50", cy: "50", r: "26", fill: "none", stroke: "#ffffff", stroke_opacity: "0.05", stroke_width: "0.8" }
                    },
                    Look::Pad => rsx! {},
                }
                if look == Look::Pad {
                    rect { x: "3", y: "3", width: "94", height: "94", rx: "26", fill: "none", stroke: "{colour}", stroke_opacity: if lit { "0.95" } else { "0.45" }, stroke_width: "2.4" }
                } else {
                    path { d: "{track}", stroke: "#ffffff", stroke_opacity: "0.06", stroke_width: "2", fill: "none", stroke_linecap: "round" }
                    path { d: "{ring}", stroke: "{colour}", stroke_opacity: if lit { "1" } else { "0.75" }, stroke_width: if lit { "2.8" } else { "2" }, fill: "none", stroke_linecap: "round" }
                    circle { cx: "{dot_x:.2}", cy: "{dot_y:.2}", r: "2.4", fill: "#ffffff" }
                }
            }
            div { style: "pointer-events:none; position:absolute; left:-25%; top:{name_top}px; width:150%; text-align:center;",
                div { style: "font-size:{letters}px; line-height:{letters * 1.25}px; font-weight:{weight}; color:{TEXT}; white-space:nowrap;", "{part.name}" }
                if let Some(velocity) = struck {
                    div { style: "font-size:{letters}px; line-height:{letters * 1.25}px; font-weight:600; color:{colour};", "{velocity}" }
                } else {
                    Layers { part: part.clone(), hue }
                }
            }
            }
        }
    }
}

/// The kit as pads, all of a size, each with its level.
#[component]
pub(crate) fn Pads(kit: Instrument, compact: bool) -> Element {
    let hands: Hands = use_context();
    let (places, _) = places(&kit);
    let layout = if compact {
        "display:grid; grid-template-columns:repeat(5,minmax(0,1fr)); gap:4px;"
    } else {
        "display:flex; flex-wrap:wrap; gap:9px;"
    };
    let (chosen, struck) = (*hands.part.read(), *hands.struck.read());
    rsx! {
        div { "data-kit-pads": "", style: "{layout} align-content:flex-start; width:100%; padding:0 14px; box-sizing:border-box;",
            // As the kit has them, not as the stage draws them.
            for part in kit.parts.iter().cloned() {
                if let Some(place) = places.iter().find(|place| place.part == part.id).copied() {
                    Pad {
                        key: "{part.id.0}",
                        heard: kit.heard(&part), place, compact,
                        chosen: chosen == Some(part.id),
                        struck: struck.filter(|(struck, _)| *struck == part.id).map(|(_, velocity)| velocity),
                        part,
                    }
                }
            }
        }
    }
}

/// How high a pad is.
const PAD: f64 = 86.0;

#[component]
fn Pad(compact: bool, part: Part, place: Place, chosen: bool, heard: bool, struck: Option<u8>) -> Element {
    let hands: Hands = use_context();
    let (id, colour) = (part.id, colour::drum(place.hue));
    let edge = if chosen { colour.clone() } else { format!("{colour}60") };
    let ground = if struck.is_some() {
        format!("linear-gradient({colour}66, {colour}30)")
    } else {
        "linear-gradient(#292929, #171717)".to_owned()
    };
    let glow = if chosen {
        format!("0 0 14px {colour}66")
    } else {
        "none".to_owned()
    };
    let level = f64::from(part.level_db);
    let shade = if heard { 1.0 } else { 0.5 };
    let mut drag = hands.drag;
    let layer = crate::panel::shown_layer(&part, *hands.layer.read())
        .and_then(|id| part.layers.iter().position(|l| l.id == id))
        .unwrap_or(0);
    if compact {
        return rsx! {
            div {
                "data-pad": "{part.name}", "data-chosen": "{chosen}",
                style: "display:flex; flex-direction:column; justify-content:center; align-items:center; gap:4px; touch-action:none; width:100%; height:64px; min-width:0; box-sizing:border-box; border:1.5px solid {edge}; border-radius:10px; background:{ground}; box-shadow:{glow}; cursor:pointer; opacity:{shade};",
                "data-pointer-capture": "",
                onpointerdown: move |event: PointerEvent| {
                    press(hands,id,event.element_coordinates().y / 64.);
                    let at = event.client_coordinates();
                    drag.set(Some(Drag::Pad{ part:id,x:at.x,y:at.y,from:level,layer }));
                },
                ondoubleclick: move |_| hands.turn.call(Grip::Part(id).turn(0.)),
                span { style: "pointer-events:none; font-size:11px; font-weight:600; color:{TEXT};", "{part.name}" }
                span { style: "pointer-events:none; font-size:11px; color:{colour};", "{level:.1} dB" }
            }
        };
    }
    rsx! {
        div {
            "data-pad": "{part.name}", "data-chosen": "{chosen}",
            style: "width:134px; height:{PAD}px; box-sizing:border-box; padding:9px 11px 6px; border:1.5px solid {edge}; border-radius:14px; background:{ground}; box-shadow:{glow}; cursor:pointer; opacity:{shade};",
            onmousedown: move |event| press(hands, id, event.element_coordinates().y / PAD),
            div { style: "pointer-events:none; display:flex; justify-content:space-between; font-size:13px; line-height:16px;",
                span { style: "font-weight:600; color:{TEXT};", "{part.name}" }
                match struck {
                    Some(velocity) => rsx! { span { style: "font-weight:700; color:{colour};", "{velocity}" } },
                    None => rsx! { span { style: "color:{DIM};", "{level:.1}" } },
                }
            }
            div { style: "pointer-events:none; height:16px; display:flex; justify-content:flex-start;", Layers { part: part.clone(), hue: place.hue } }
            div { style: "display:flex; align-items:center; gap:2px; height:28px; margin-top:4px;",
                Letters { part: part.clone() }
                Slider { grip: Grip::Part(id), value: level, width: 60.0, colour }
            }
        }
    }
}

/// A drum's M and S.
#[component]
pub(crate) fn Letters(part: Part) -> Element {
    let hands: Hands = use_context();
    let (id, muted, soloed) = (part.id, part.muted, part.soloed);
    let set = move |change| hands.edit.call(vec![Action::SetPart { part: id, change }]);
    rsx! {
        Letter { letter: "M", title: "Mute", on: muted, lit: MUTED, onclick: move |()| set(PartChange::Muted(!muted)) }
        Letter { letter: "S", title: "Solo", on: soloed, lit: SOLOED, onclick: move |()| set(PartChange::Soloed(!soloed)) }
    }
}
