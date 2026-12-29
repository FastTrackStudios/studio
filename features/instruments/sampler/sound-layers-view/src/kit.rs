//! The kit's window.

use dioxus::prelude::*;
use face::{DragSurface, FaceProps, hardware::KnobSurface};
use sound_layers::{Action, Instrument, LayerChange, PartId};

use crate::{
    SIZE, colour,
    controls::{DIM, Drag, Hands, Pill, TEXT, dialled, dragged, level_at},
    drums, edit,
    held::{Browsing, Held, use_kit},
    panel::{Panel, Tab},
    sounds::{self, Sounds},
    stage::{Pads, Stage},
};

/// How many points one of the stage's units is, alone and beside the sounds.
const SCALE: [f64; 2] = [3.55, 3.0];
/// What the picture leaves free above it, for the buttons.
const ABOVE: f64 = 14.0;

#[component]
pub(crate) fn KitFace(face: FaceProps) -> Element {
    let session = face.session.clone();
    let state = session.as_ref().and_then(|session| session.state.clone());
    let block = session.as_ref().map(|session| session.slot.clone()).unwrap_or_default();
    let save = use_callback(move |text: String| {
        if let Some(session) = &session {
            session.apply.call((Vec::new(), Some(text)));
        }
    });
    let held = use_kit(block, state, save);
    let Held {
        saved,
        shown,
        hands,
        hold,
        keep,
        trouble,
        browsing,
        find,
        every,
        ..
    } = held;
    let Hands {
        mut drag,
        mut struck,
        edit,
        turn,
        ..
    } = hands;
    let mut pads = use_signal(|| false);
    let mut adding = use_signal(|| false);
    let tab = use_signal(|| Tab::Layers);

    let kit = shown.read().clone();
    let part = held.part.read().clone();
    let layer = *held.layer.read();
    let places = drums::places(&kit);
    let place = part
        .as_ref()
        .and_then(|part| places.0.iter().find(|place| place.part == part.id))
        .copied();
    let open = *browsing.read() != Browsing::No;

    let moved = move |event: MouseEvent| {
        let Some(held) = *drag.peek() else { return };
        let at = dragged(held, event.client_coordinates().x, event.modifiers().shift());
        let action = match held {
            Drag::Slider { grip, .. } => grip.turn(level_at(at)),
            Drag::End { layer, end, .. } => {
                let kit = shown.peek();
                let Some((_, now)) = kit.layer(layer) else { return };
                let change = LayerChange::Strengths(edit::move_end(now.settings.strengths, end, 1.0 + at * 126.0));
                Action::SetLayer { layer, change }
            }
        };
        turn.call(action);
    };
    let released = move |()| {
        if struck.peek().is_some() {
            struck.set(None);
        }
        if drag.write().take().is_some() {
            hold.call(false);
        }
    };
    let scale = SCALE[usize::from(open)];
    let stage = places.1 * SCALE[0] + ABOVE;
    let room = if open { SIZE.0 - sounds::WIDTH } else { SIZE.0 };
    let unread = saved.read().clone().err();
    let empty = kit.parts.is_empty();
    let missing: Vec<&'static drums::Drum> = drums::missing(&kit).collect();
    rsx! {
        DragSurface {
            "data-kit": "{kit.parts.len()}",
            style: "position:relative; width:{SIZE.0}px; min-height:{SIZE.1}px; box-sizing:border-box; overflow:hidden; border-radius:8px; background:#0a0a0a; color:{TEXT}; user-select:none;",
            pressed: move |_| if drag.peek().is_some() { hold.call(true) },
            moved, released,
            KnobSurface {
                grab: hands.dial,
                on_change: move |(id, value)| dialled(hands, layer, id, value),
                style: "display:flex; flex-direction:column; width:{room}px; min-height:{SIZE.1}px;",
                div { style: "position:relative; flex:0 0 auto; width:{room}px; min-height:{stage}px; box-sizing:border-box; padding:{ABOVE}px 0 0; display:flex; flex-direction:column; align-items:center; justify-content:center; background:radial-gradient(ellipse at 50% 0%, #2b2b2b, #151515 55%, #0a0a0a);",
                    if let Some(why) = unread {
                        div { "data-kit-unread": "", style: "padding:20px; font-size:14px; color:{TEXT};", "{why}" }
                        Pill { id: "new-kit", onclick: move |()| keep.call(Instrument::default()), "Start a new kit" }
                    } else if empty {
                        div { style: "margin-bottom:14px; font-size:15px; font-weight:600;", "This kit has no drums yet." }
                        div { style: "display:flex; gap:10px;",
                            Pill { id: "whole-kit", onclick: move |()| edit.call(edit::whole_kit(&shown.peek())), "Start with a whole kit" }
                            Pill { id: "first-drum", onclick: move |()| adding.set(true), "Add a drum" }
                        }
                    } else if pads() {
                        div { style: "height:30px;" }
                        Pads { kit: kit.clone() }
                    } else {
                        Stage { kit: kit.clone(), scale }
                    }
                    if !empty {
                        div { style: "position:absolute; left:14px; top:10px; display:flex; gap:6px;",
                            View { id: "view-stage", title: "The kit on stage", on: !pads(), onclick: move |()| pads.set(false),
                                circle { cx: "8", cy: "4.5", r: "3.2" }
                                circle { cx: "4", cy: "11", r: "3.2" }
                                circle { cx: "12", cy: "11", r: "3.2" }
                            }
                            View { id: "view-pads", title: "The kit as pads", on: pads(), onclick: move |()| pads.set(true),
                                for (x, y) in [("2", "2"), ("9", "2"), ("2", "9"), ("9", "9")] {
                                    rect { key: "{x}{y}", x, y, width: "5", height: "5", rx: "1.4" }
                                }
                            }
                            Pill { id: "add-drum", on: adding(), onclick: move |()| adding.toggle(), "+ Drum" }
                        }
                        if !open {
                            div { style: "position:absolute; right:14px; top:10px;",
                                Pill { id: "sounds", title: "The sounds there are to choose from",
                                    onclick: move |()| held.browse(),
                                    "Sounds"
                                }
                            }
                        }
                    }
                    if adding() {
                        div { "data-kit-adding": "",
                            style: "position:absolute; left:14px; top:46px; right:14px; display:flex; flex-wrap:wrap; gap:6px; padding:10px; border:1px solid #ffffff1c; border-radius:12px; background:#1c1c1c; box-shadow:0 8px 24px #000000cc;",
                            for drum in missing {
                                Pill { key: "{drum.name}", id: "new-drum", title: "Add {drum.name}",
                                    onclick: move |()| {
                                        let part = PartId(shown.peek().next_id);
                                        edit.call(vec![Action::AddPart { at: usize::MAX, part: drum.part() }]);
                                        let mut chosen = hands.part;
                                        chosen.set(Some(part));
                                        adding.set(false);
                                    },
                                    span { style: "width:8px; height:8px; border-radius:50%; background:{colour::drum(drum.hue)};" }
                                    "{drum.name}"
                                }
                            }
                        }
                    }
                    if let Some(why) = trouble.read().clone() {
                        div { "data-kit-trouble": "", style: "position:absolute; left:14px; bottom:8px; right:14px; font-size:12px; color:#f0b27a;", "{why}" }
                    }
                }
                if let (Some(part), Some(place)) = (part.clone(), place) {
                    // Another drum's panel is made anew: a name being typed or a menu isn't its.
                    for id in [part.id.0] {
                        Panel { key: "{id}", kit: kit.clone(), part: part.clone(), place, tab, browsing, wide: !open }
                    }
                } else {
                    div { style: "flex:1 0 auto; padding:18px 20px; font-size:12px; color:{DIM};", "Each drum plays from its note in the track's MIDI, and by a click." }
                }
            }
            if let (Some(part), Some(place), true) = (part, place, open) {
                Sounds { part, colour: colour::drum(place.hue), browsing, find, every }
            }
        }
    }
}

/// A round button with a sign drawn on it, lit while its view is shown.
#[component]
fn View(id: &'static str, title: &'static str, on: bool, onclick: EventHandler<()>, children: Element) -> Element {
    let (ground, line) = if on {
        ("linear-gradient(#454545, #2e2e2e)", "#ffffff")
    } else {
        ("#00000000", DIM)
    };
    rsx! {
        button {
            "data-kit-button": id, title, "aria-pressed": if on { "true" } else { "false" },
            style: "width:34px; height:28px; padding:0; border:none; border-radius:14px; display:flex; align-items:center; justify-content:center; background:{ground}; cursor:pointer;",
            onclick: move |_| onclick.call(()),
            svg { style: "pointer-events:none;", width: "16", height: "16", view_box: "0 0 16 16", fill: "none", stroke: line, stroke_width: "1.4", {children} }
        }
    }
}
