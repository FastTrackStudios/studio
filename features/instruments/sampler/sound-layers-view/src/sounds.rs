//! The sounds on this computer, beside the kit: a click puts one on the
//! drum, and it is heard.

use std::{collections::BTreeMap, rc::Rc};

use dioxus::prelude::*;
use sound_layers::{Articulation, LayerId, Part, PartId, Sound};

use crate::{
    controls::{DIM, Pill, Sign, TEXT},
    drums, edit,
    kit::Browsing,
};

/// The sounds there are to choose from, and what is done with one.
#[derive(Clone, Copy)]
pub(crate) struct Shelf {
    /// None: still looking.
    pub sounds: Signal<Option<Rc<Vec<Sound>>>>,
    /// What the packs asked about so far can play.
    pub known: Signal<BTreeMap<String, Rc<Vec<Articulation>>>>,
    /// Find out what this pack can play.
    pub learn: Callback<String>,
    /// Put this pack on a layer of the part, or on a new one.
    pub choose: Callback<(PartId, Option<LayerId>, String)>,
    /// The sound after the layer's in the list, or with true before it.
    pub step: Callback<(PartId, LayerId, bool)>,
}

pub(crate) const WIDTH: f64 = 262.0;

#[component]
pub(crate) fn Sounds(
    part: Part,
    colour: String,
    browsing: Signal<Browsing>,
    find: Signal<String>,
    every: Signal<bool>,
    below: bool,
) -> Element {
    let shelf: Shelf = use_context();
    let on = match *browsing.read() {
        Browsing::For(_, layer) => Some(layer),
        _ => None,
    };
    let playing = on.and_then(|on| part.layers.iter().find(|layer| layer.id == on));
    let playing = playing.map(|layer| layer.source.pack.clone()).unwrap_or_default();
    let kinds = drums::kinds_of(&part);
    let all = shelf.sounds.read().clone();
    let only = (!every() && !kinds.is_empty()).then_some(kinds);
    let listed: Vec<Sound> = all
        .as_deref()
        .map_or_else(Vec::new, |all| edit::listed(all, only, &find.read()).into_iter().cloned().collect());
    let (id, count) = (part.id, listed.len());
    let what = match on.and_then(|on| part.layers.iter().position(|layer| layer.id == on)) {
        Some(at) => format!("{}, layer {} of {}", part.name, at + 1, part.layers.len()),
        None => format!("{}, a new layer", part.name),
    };
    let touch = use_context::<Memo<bool>>()();
    let line = if touch { 44 } else { 28 };
    let says = match (&all, count) {
        (None, _) => "Looking for sounds…".to_owned(),
        (Some(all), _) if all.is_empty() && touch => "No drum sounds here. Open the song on a computer with a drum library.".to_owned(),
        (Some(all), _) if all.is_empty() => "There are no drum sounds on this computer.".to_owned(),
        (_, count) => crate::counted(count, "sound"),
    };
    let area = if below {
        "position:relative; flex:1 1 0; min-height:0; width:100%;".to_owned()
    } else {
        format!("position:absolute; right:0; top:0; bottom:0; width:{WIDTH}px;")
    };
    let typing = use_hook(|| Rc::new(std::cell::RefCell::new(None)));
    let (holds, lets_go) = (typing.clone(), typing);
    rsx! {
        div { "data-kit-sounds": "{count}",
            style: "{area} box-sizing:border-box; padding:12px 0 0 12px; display:flex; flex-direction:column; border-left:1px solid #ffffff18; background:linear-gradient(#202020, #141414);",
            div { style: "display:flex; align-items:center; gap:8px; height:{line}px;",
                span { style: "font-size:16px; font-weight:700; color:#f7f7f7;", "Sounds" }
                span { style: "flex:0 0 8px; width:8px; height:8px; border-radius:50%; background:{colour};" }
                span { style: "flex:1 1 0; min-width:0; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; font-size:12px; color:#b5b5b5;", "{what}" }
                Sign { id: "close-sounds", title: "Close", onclick: move |()| browsing.set(Browsing::No), "×" }
            }
            div { style: "display:flex; align-items:center; gap:6px; margin:8px 12px 0 0;",
                input {
                    "data-kit-find": "", r#type: "text", placeholder: "Find", value: "{find}",
                    style: "flex:1 1 0; min-width:0; height:{line}px; box-sizing:border-box; padding:0 12px; border:1px solid #ffffff1c; border-radius:14px; background:#0d0d0d; color:{TEXT}; font-size:12px; outline:none;",
                    onfocus: move |_| *holds.borrow_mut() = Some(keyboard_focus::claim()),
                    onblur: move |_| *lets_go.borrow_mut() = None,
                    onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                    oninput: move |event| find.set(event.value()),
                }
                if !kinds.is_empty() {
                    Pill { id: "every-sound", on: every(), title: "Every sound, or only this drum's kind", onclick: move |()| every.toggle(), "All" }
                }
            }
            div { style: "margin:10px 0 4px; font-size:11px; color:{DIM};", "{says}" }
            div { style: "flex:1 1 0; min-height:0; overflow-y:auto; padding:0 8px 8px 0;",
                for sound in listed {
                    Entry { key: "{sound.pack}", playing: sound.pack == playing, colour: colour.clone(), onclick: { let pack = sound.pack.clone(); move |()| shelf.choose.call((id, on, pack.clone())) }, sound }
                }
            }
            if let Some(layer) = on {
                div { style: "flex:0 0 42px; display:flex; align-items:center; gap:6px; border-top:1px solid #ffffff14;",
                    Pill { id: "list-before", title: "The sound before", onclick: move |()| shelf.step.call((id, layer, true)), "Before" }
                    Pill { id: "list-after", title: "The next sound", onclick: move |()| shelf.step.call((id, layer, false)), "Next" }
                }
            }
        }
    }
}

#[component]
fn Entry(sound: Sound, playing: bool, colour: String, onclick: EventHandler<()>) -> Element {
    let line = if use_context::<Memo<bool>>()() { 44 } else { 40 };
    let ground = if playing {
        format!("linear-gradient(90deg, {colour}50, {colour}18)")
    } else {
        "none".to_owned()
    };
    let edge = if playing { format!("{colour}90") } else { "#00000000".to_owned() };
    rsx! {
        div {
            "data-sound": "{sound.pack}", "data-playing": "{playing}",
            style: "height:{line}px; box-sizing:border-box; padding:4px 10px; border:1px solid {edge}; border-radius:10px; background:{ground}; cursor:pointer; overflow:hidden; white-space:nowrap;",
            onclick: move |_| onclick.call(()),
            div { style: "font-size:13px; line-height:16px; font-weight:500; color:{TEXT}; overflow:hidden; text-overflow:ellipsis;", "{sound.name}" }
            div { style: "font-size:10px; line-height:13px; color:{DIM}; overflow:hidden; text-overflow:ellipsis;", "{sound.library}, {sound.kind}" }
        }
    }
}
