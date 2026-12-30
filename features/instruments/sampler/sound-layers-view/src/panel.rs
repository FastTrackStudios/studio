//! The drum that is chosen: its level, its layers and their settings.

use dioxus::prelude::*;
use sound_layers::{Action, Articulation, Instrument, Layer, LayerChange, LayerId, Part, PartId, Source};

use crate::{
    colour,
    controls::{DIM, FAINT, Grip, Hands, Knob, Letter, Pill, SOLOED, Sign, Slider, Strengths, TEXT},
    drums::Place,
    edit::{self, CHOSEN, Dial},
    kit::Browsing,
    stage::Letters,
};

/// What the panel shows of a drum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Layers,
    Strength,
}

const NAME: f64 = 190.0;
const LEVEL: f64 = 130.0;
/// The drum's own, beside the open sounds.
const LEVEL_BESIDE: f64 = 84.0;
const STRENGTHS: f64 = 380.0;

/// The panel of `part`, which stands at `place`.
#[component]
pub(crate) fn Panel(kit: Instrument, part: Part, place: Place, tab: Signal<Tab>, browsing: Signal<Browsing>, width: f64) -> Element {
    let hands: Hands = use_context();
    let (id, colour) = (part.id, colour::drum(place.hue));
    let level = f64::from(part.level_db);
    let layer = (*hands.layer.read()).and_then(|layer| part.layers.iter().position(|one| one.id == layer));
    let layer = layer.or(part.layers.len().checked_sub(1));
    let key = edit::key_of(&part);
    let step = {
        let part = part.clone();
        move |by: i16| {
            let to = key.and_then(|key| u8::try_from(i16::from(key) + by).ok());
            if let Some(action) = to.and_then(|to| edit::on_key(&part, to)) {
                hands.edit.call(vec![action]);
            }
        }
    };
    let (lower, higher) = (step.clone(), step);
    let hit = crate::controls::target();
    let wide = width >= 740.;
    let right = if wide { 20 } else { 14 };
    rsx! {
        div { "data-kit-panel": "{part.name}",
            style: "position:relative; flex:1 1 0; min-height:0; overflow-y:auto; box-sizing:border-box; padding:12px {right}px 12px 20px; border-radius:22px 22px 0 0; border-top:1px solid #ffffff22; background:linear-gradient(#232323, #181818 40%, #101010);",
            // The light the drum throws on its panel.
            div { style: "pointer-events:none; position:absolute; left:25%; top:-1px; width:50%; height:2px; background:linear-gradient(90deg, {colour}00, {colour}, {colour}00);" }
            div { style: "display:flex; align-items:center; gap:8px; min-height:32px; {hit} flex-wrap:wrap;",
                div { style: "flex:0 1 auto; min-width:0; overflow:hidden; font-size:19px; font-weight:700; color:#f7f7f7; white-space:nowrap; margin-right:6px;", "{part.name}" }
                Letters { part: part.clone() }
                Slider { grip: Grip::Part(id), value: level, width: if wide { LEVEL } else { LEVEL_BESIDE }, colour: colour.clone() }
                div { style: "flex:0 0 40px; width:40px; font-size:12px; font-weight:600; color:{TEXT};", "{level:.1}" }
                if let Some(key) = key {
                    div { style: "flex:0 0 auto; display:flex; align-items:center; font-size:12px; color:{DIM};",
                        "Note"
                        Sign { id: "note-lower", title: "The key below", onclick: move |()| lower(-1), "‹" }
                        span { "data-kit-note": "{key}", style: "min-width:46px; text-align:center; color:{TEXT};", "{edit::key_name(key)} {key}" }
                        Sign { id: "note-higher", title: "The key above", onclick: move |()| higher(1), "›" }
                    }
                }
                div { style: "flex:1 1 0;" }
                div { style: "flex:0 0 auto; display:flex; gap:2px; padding:2px; border-radius:16px; background:#00000066;",
                    for (each, name) in [(Tab::Layers, "Layers"), (Tab::Strength, "Strength")] {
                        TabButton { key: "{name}", name, on: *tab.read() == each, onclick: move |()| tab.set(each) }
                    }
                }
            }
            div { style: "margin-top:6px;",
                for (at, one) in part.layers.iter().enumerate() {
                    Row {
                        key: "{one.id.0}",
                        layer: one.clone(),
                        colour: colour::layer(place.hue, at),
                        chosen: layer == Some(at),
                        sounds: part.sounds(one),
                        width,
                        strengths: *tab.read() == Tab::Strength,
                    }
                }
                div { style: "display:flex; align-items:center; justify-content:space-between; height:32px; {hit}",
                    button {
                        "data-kit-button": "add-sound",
                        style: "display:flex; align-items:center; gap:10px; height:32px; {hit} padding:0 0 0 16px; border:none; background:#00000000; color:#b5b5b5; font-size:13px; cursor:pointer;",
                        onclick: move |_| browsing.set(Browsing::New(id)),
                        span { style: "font-size:18px;", "+" }
                        "Add a sound"
                    }
                    button {
                        "data-kit-button": "remove-drum", title: "Take {part.name} out of the kit",
                        style: "height:32px; {hit} padding:0 12px; border:none; background:#00000000; color:{DIM}; font-size:12px; cursor:pointer;",
                        onclick: move |_| hands.edit.call(vec![Action::RemovePart { part: id }]),
                        "Remove drum"
                    }
                }
            }
            if let Some(at) = layer {
                Settings { compact: width < 640., layer: part.layers[at].clone(), part: id, colour: colour::layer(place.hue, at), browsing }
            } else {
                div { style: "padding:14px 16px; font-size:12px; color:{DIM};", "This drum has no sound yet." }
            }
        }
    }
}

#[component]
fn TabButton(name: &'static str, on: bool, onclick: EventHandler<()>) -> Element {
    let hit = crate::controls::target();
    let look = if on {
        format!("background:linear-gradient(#454545, #323232); color:{TEXT};")
    } else {
        format!("background:#00000000; color:{DIM};")
    };
    rsx! {
        button {
            "data-kit-tab": name, "aria-pressed": if on { "true" } else { "false" },
            style: "height:26px; {hit} padding:0 10px; border:none; border-radius:13px; font-size:12px; font-weight:600; cursor:pointer; {look}",
            onclick: move |_| onclick.call(()),
            "{name}"
        }
    }
}

/// One layer in the list: on or off, its name, level and solo; or which
/// strengths it answers.
#[component]
fn Row(layer: Layer, colour: String, chosen: bool, sounds: bool, strengths: bool, width: f64) -> Element {
    let hands: Hands = use_context();
    let mut choice = hands.layer;
    let (id, on, soloed) = (layer.id, layer.settings.on, layer.settings.soloed);
    let level = Dial::Level.of_layer(&layer);
    let set = move |change| hands.edit.call(vec![Action::SetLayer { layer: id, change }]);
    let (ground, weight) = if chosen {
        (format!("linear-gradient(90deg, {colour}40, {colour}00 90%)"), 600)
    } else {
        ("none".to_owned(), 500)
    };
    let (shade, lamp) = if on {
        (if sounds { 1.0 } else { 0.5 }, colour.clone())
    } else {
        (0.4, "#00000000".to_owned())
    };
    let name = edit::sound_name(&layer.source);
    // Reserve the end labels, range readout, lamp and gaps before sizing the drag target.
    let hit = crate::controls::target();
    let name_width = if width < 620. {
        (width - 296.).clamp(44., 110.)
    } else {
        (width * 0.25).min(NAME)
    };
    let range = (width - name_width - 270.).clamp(72., STRENGTHS);
    let level_width = (width - name_width - 230.).clamp(60., LEVEL);
    let [low, high] = edit::ends(layer.settings.strengths);
    rsx! {
        div {
            "data-layer": "{id.0}", "data-chosen": "{chosen}",
            style: "display:flex; align-items:center; gap:10px; height:34px; {hit} padding:0 12px; border-radius:10px; background:{ground}; opacity:{shade}; cursor:pointer;",
            onpointerdown: move |_| if *choice.peek() != Some(id) { choice.set(Some(id)) },
            button {
                "data-layer-on": "{on}", title: if on { "Switch it off" } else { "Switch it on" },
                style: "{hit} flex:0 0 14px; display:flex; align-items:center; justify-content:center; background:transparent; padding:0; border:none; cursor:pointer;",
                onclick: move |_| set(LayerChange::On(!on)),
                span { style: "pointer-events:none; flex:0 0 14px; width:14px; height:14px; padding:0; box-sizing:border-box; border:2px solid {colour}; border-radius:50%; background:{lamp}; cursor:pointer;" }
            }
            div { "data-layer-name": "", style: "flex:0 0 {name_width}px; width:{name_width}px; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; font-size:13px; font-weight:{weight}; color:{TEXT};", "{name}" }
            if strengths {
                span { style: "font-size:11px; color:{FAINT};", "soft" }
                Strengths { layer: id, span: layer.settings.strengths, width: range, colour: colour.clone() }
                span { style: "font-size:11px; color:{FAINT};", "hard" }
                div { style: "width:62px; text-align:right; font-size:12px; color:#b5b5b5;", "{low} to {high}" }
            } else {
                Slider { grip: Grip::Layer(id), value: level, width: level_width, colour: colour.clone() }
                div { style: "width:42px; text-align:right; font-size:12px; color:#b5b5b5;", "{level:.1}" }
                Letter { letter: "S", title: "Hear only this layer of the drum", on: soloed, lit: SOLOED, onclick: move |()| set(LayerChange::Soloed(!soloed)) }
            }
        }
    }
}

/// The chosen layer: which sound it is, and how it is played.
#[component]
fn Settings(compact: bool, layer: Layer, part: PartId, colour: String, browsing: Signal<Browsing>) -> Element {
    let hands: Hands = use_context();
    let shelf: crate::sounds::Shelf = use_context();
    let id = layer.id;
    let name = edit::sound_name(&layer.source);
    let mut choice = hands.layer;
    let hit = crate::controls::target();
    let chooser = if compact { "100%" } else { "250px" };
    let removing = move |()| {
        choice.set(None);
        hands.edit.call(vec![Action::RemoveLayer { layer: id }]);
    };
    rsx! {
        div { "data-kit-settings": "{id.0}",
            style: "display:flex; align-items:flex-start; flex-wrap:wrap; gap:18px; margin-top:8px; padding:12px 0 0; border-top:1px solid #ffffff14;",
            div { style: "flex:0 0 {chooser}; width:{chooser};",
                div { style: "display:flex; align-items:center; gap:2px;",
                    Sign { id: "sound-before", title: "The sound before", onclick: move |()| shelf.step.call((part, id, true)), "‹" }
                    button {
                        "data-kit-button": "sound", title: "Choose another sound",
                        style: "flex:1 1 0; min-width:0; height:34px; {hit} padding:0 12px; box-sizing:border-box; border:1px solid {colour}90; border-radius:17px; background:linear-gradient(#333333, #1f1f1f); box-shadow:0 0 10px {colour}40; color:#f7f7f7; font-size:13px; font-weight:600; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; cursor:pointer;",
                        onclick: move |_| browsing.set(Browsing::For(part, id)),
                        "{name}"
                    }
                    Sign { id: "sound-after", title: "The next sound", onclick: move |()| shelf.step.call((part, id, false)), "›" }
                }
                div { style: "display:flex; align-items:center; justify-content:space-between; gap:6px; margin-top:8px; padding:0 26px;",
                    Plays { layer: layer.clone(), part }
                    Pill { id: "remove-layer", title: "Take this sound off the drum", onclick: removing, "Remove" }
                }
            }
            for dial in Dial::OF_A_LAYER {
                Knob { key: "{dial:?}", layer: id, dial, value: dial.of_layer(&layer), colour: colour.clone() }
            }
        }
    }
}

/// Which of its pack's sounds a layer plays, where the pack has several: by
/// the key that's struck, or always one of them. A click goes to the next.
#[component]
fn Plays(layer: Layer, part: PartId) -> Element {
    let hit = crate::controls::target();
    let hands: Hands = use_context();
    let shelf: crate::sounds::Shelf = use_context();
    let pack = layer.source.pack.clone();
    // Read when it isn't known yet; drawn again when it is.
    use_effect(use_reactive!(|pack| shelf.learn.call(pack)));
    let known = shelf.known.read();
    let Some(articulations) = known.get(&layer.source.pack).filter(|all| all.len() > 1) else {
        return rsx! { div {} };
    };
    let says = plays(&layer.source, articulations);
    let next = next_of(&layer.source, articulations);
    let id = layer.id;
    rsx! {
        button {
            "data-kit-button": "plays", title: "What of this sound is played: click for the next",
            style: "min-width:0; height:28px; {hit} padding:0; border:none; background:#00000000; color:#c6c6c6; font-size:12px; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; cursor:pointer;",
            onclick: move |_| {
                hands.edit.call(vec![Action::SwapSource { layer: id, source: next.clone() }]);
                hands.strike.call((part, CHOSEN));
            },
            "{says} ▸"
        }
    }
}

/// What `source` plays of its pack, in words.
pub(crate) fn plays(source: &Source, articulations: &[Articulation]) -> String {
    let Some(at) = playing(source, articulations) else {
        return "By key".to_owned();
    };
    let one = &articulations[at];
    if one.name.is_empty() {
        edit::key_name(one.low_key)
    } else {
        one.name.clone()
    }
}

/// The one articulation `source` always plays; none: by the key struck.
fn playing(source: &Source, articulations: &[Articulation]) -> Option<usize> {
    let key = source.key?;
    let named = |one: &Articulation| source.articulation.as_ref().is_none_or(|name| *name == one.name);
    articulations.iter().position(|one| one.under(key) && named(one))
}

/// The next of what the pack has after what `source` plays, round and round;
/// "by key" is one of them where the pack is laid out by keys.
pub(crate) fn next_of(source: &Source, articulations: &[Articulation]) -> Source {
    let next = playing(source, articulations).map_or(0, |at| at + 1);
    let first = articulations.first().filter(|_| !Articulation::by_key(articulations));
    match articulations.get(next).or(first) {
        Some(one) => Source::playing(&source.pack, one),
        None => Source {
            pack: source.pack.clone(),
            ..Source::default()
        },
    }
}

/// The layer shown of `part`: the chosen one, else its last.
pub(crate) fn shown_layer(part: &Part, chosen: Option<LayerId>) -> Option<LayerId> {
    let there = chosen.filter(|chosen| part.layers.iter().any(|layer| layer.id == *chosen));
    there.or_else(|| part.layers.last().map(|layer| layer.id))
}
