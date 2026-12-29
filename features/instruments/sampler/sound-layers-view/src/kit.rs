//! The whole screen: what is chosen, what is being turned, and where every
//! edit goes.

use std::{collections::BTreeMap, rc::Rc};

use dioxus::prelude::*;
use face::{
    DragSurface, FaceProps,
    hardware::{Hold, KnobSurface},
};
use sound_layers::{Action, Instrument, LayerChange, LayerId, PartId, Source};

use crate::{
    KitHost, SIZE, colour,
    controls::{DIM, Drag, Hands, Pill, TEXT, dialled, dragged, level_at},
    drums,
    edit::{self, CHOSEN},
    panel::{Panel, Tab, shown_layer},
    sounds::{self, Shelf, Sounds},
    stage::{Pads, Stage},
};

/// Whether the sounds are open, and what they're for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Browsing {
    No,
    /// A click adds a layer to this drum.
    New(PartId),
    /// A click changes this layer's sound.
    For(PartId, LayerId),
}

/// How many points one of the stage's units is, alone and beside the sounds.
const SCALE: [f64; 2] = [3.55, 3.0];
/// What the picture leaves free above it, for the buttons.
const ABOVE: f64 = 14.0;

#[component]
pub(crate) fn KitFace(face: FaceProps) -> Element {
    let session = face.session.clone();
    let state = session.as_ref().and_then(|session| session.state.clone());
    let block = use_memo(use_reactive!(|face| face.session.map(|session| session.slot).unwrap_or_default()));
    let saved = use_memo(use_reactive!(|state| edit::read(state.as_deref())));
    // The kit as a hand has it now, while it holds something.
    let mut draft = use_signal(|| None::<Instrument>);
    let shown = use_memo(move || {
        let held = draft.read().clone();
        held.unwrap_or_else(|| saved.read().clone().unwrap_or_default())
    });
    let mut holding = use_signal(|| false);
    let mut trouble = use_signal(|| None::<String>);
    let host = use_hook(try_consume_context::<KitHost>);

    let keys = host.clone();
    let done = use_callback(move |()| {
        if let Some(KitHost(host)) = &keys
            && !keyboard_focus::typing()
        {
            host.give_keys_back();
        }
    });

    // Every edit ends here: the whole kit, one step to undo.
    let keep = use_callback(move |next: Instrument| {
        trouble.set(None);
        draft.set(None);
        if let Some(session) = &session {
            session.apply.call((Vec::new(), Some(edit::write(&next))));
        }
        done.call(());
    });
    let edit = use_callback(move |actions: Vec<Action>| match edit::all(&shown.peek(), &actions) {
        Ok(next) => keep.call(next),
        Err(why) => trouble.set(Some(format!("That can't be done: {why}."))),
    });
    let hearing = host.clone();
    let turn = use_callback(move |action: Action| {
        let Ok(next) = shown.peek().apply(&action) else { return };
        if !*holding.peek() {
            keep.call(next);
        } else if next != *shown.peek() {
            if let Some(KitHost(host)) = &hearing {
                host.hear(&block.peek(), edit::write(&next));
            }
            draft.set(Some(next));
        }
    });
    let hold = use_callback(move |holds: bool| {
        holding.set(holds);
        if holds {
            return;
        }
        // Taken before it is kept, which writes here too.
        let held = draft.write().take();
        if let Some(next) = held {
            keep.call(next);
        }
    });
    use_context_provider(|| Hold(hold));

    let mut drag = use_signal(|| None::<Drag>);
    let mut struck = use_signal(|| None);
    let striking = host.clone();
    let strike = use_callback(move |(part, velocity): (PartId, u8)| {
        let key = shown.peek().part(part).and_then(edit::key_of);
        if let (Some(KitHost(host)), Some(key)) = (&striking, key) {
            host.strike(&block.peek(), key, velocity);
        }
    });
    let hands = use_context_provider(|| Hands {
        drag,
        dial: Signal::new(None),
        part: Signal::new(None),
        layer: Signal::new(None),
        edit,
        turn,
        strike,
        struck,
    });

    let mut browsing = use_signal(|| Browsing::No);
    let mut was_open = use_signal(|| false);
    use_effect(move || {
        let open = *browsing.read() != Browsing::No;
        if *was_open.peek() != open {
            was_open.set(open);
            done.call(());
        }
    });
    let find = use_signal(String::new);
    let every = use_signal(|| false);
    let shelf = use_shelf(host, shown, hands, browsing, find, every, trouble);
    use_context_provider(|| shelf);

    let mut pads = use_signal(|| false);
    let mut adding = use_signal(|| false);
    let tab = use_signal(|| Tab::Layers);

    let kit = shown.read().clone();
    let part = (*hands.part.read()).and_then(|part| kit.part(part)).or(kit.parts.first()).cloned();
    let layer = part.as_ref().and_then(|part| shown_layer(part, *hands.layer.read()));
    let places = drums::places(&kit);
    let place = part
        .as_ref()
        .and_then(|part| places.0.iter().find(|place| place.part == part.id))
        .copied();
    // The sounds follow the drum and the layer that are chosen.
    let open = *browsing.read() != Browsing::No;
    let chosen = part.as_ref().map(|part| part.id);
    use_effect(use_reactive!(|(chosen, layer)| {
        let follows = match (*browsing.peek(), chosen) {
            (Browsing::No, _) => Browsing::No,
            (_, None) => Browsing::No,
            (Browsing::New(on), Some(part)) if on == part => Browsing::New(on),
            (_, Some(part)) => layer.map_or(Browsing::New(part), |layer| Browsing::For(part, layer)),
        };
        if *browsing.peek() != follows {
            browsing.set(follows);
        }
    }));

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
                        if let Some(part) = part.clone().filter(|_| !open) {
                            div { style: "position:absolute; right:14px; top:10px;",
                                Pill { id: "sounds", title: "The sounds on this computer",
                                    onclick: move |()| browsing.set(layer.map_or(Browsing::New(part.id), |layer| Browsing::For(part.id, layer))),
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

/// The sounds there are, looked for once when they're first wanted, and what
/// choosing one does.
fn use_shelf(
    host: Option<KitHost>,
    shown: Memo<Instrument>,
    hands: Hands,
    browsing: Signal<Browsing>,
    find: Signal<String>,
    every: Signal<bool>,
    mut trouble: Signal<Option<String>>,
) -> Shelf {
    let mut sounds = use_signal(|| None);
    let mut known = use_signal(BTreeMap::new);
    let mut browsing = browsing;
    let mut looked = use_signal(|| false);
    let looking = host.clone();
    let look = use_callback(move |()| {
        if std::mem::replace(&mut *looked.write(), true) {
            return;
        }
        let Some(KitHost(host)) = looking.clone() else {
            sounds.set(Some(Rc::new(Vec::new())));
            return;
        };
        spawn(async move { sounds.set(Some(Rc::new(host.sounds().await))) });
    });
    use_effect(move || {
        if *browsing.read() != Browsing::No {
            look.call(());
        }
    });
    let learning = host.clone();
    let learn = use_callback(move |pack: String| {
        let Some(KitHost(host)) = learning.clone() else { return };
        if known.peek().contains_key(&pack) {
            return;
        }
        spawn(async move {
            // One that can't be read says so when it's chosen.
            if let Ok(found) = host.articulations(pack.clone()).await {
                known.write().insert(pack, Rc::new(found));
            }
        });
    });
    // Which choice was the last: a slow drive may answer an older one later.
    let mut asked = use_signal(|| 0_u32);
    let choose = use_callback(move |(part, on, pack): (PartId, Option<LayerId>, String)| {
        let Some(KitHost(host)) = host.clone() else { return };
        *asked.write() += 1;
        let turn = *asked.peek();
        spawn(async move {
            let there = known.peek().get(&pack).cloned();
            let articulations = match there {
                Some(there) => there,
                None => match host.articulations(pack.clone()).await {
                    Ok(found) => {
                        let found = Rc::new(found);
                        known.write().insert(pack.clone(), Rc::clone(&found));
                        found
                    }
                    Err(why) => {
                        trouble.set(Some(why));
                        return;
                    }
                },
            };
            if turn != *asked.peek() {
                return;
            }
            let kit = shown.peek().clone();
            let Some(whose) = kit.part(part) else { return };
            let source = Source::in_part(whose, &pack, &articulations);
            let (action, layer) = edit::put(&kit, part, on, source);
            hands.edit.call(vec![action]);
            let mut chosen = hands.layer;
            chosen.set(Some(layer));
            if matches!(*browsing.peek(), Browsing::New(_)) {
                browsing.set(Browsing::For(part, layer));
            }
            hands.strike.call((part, CHOSEN));
        });
    });
    // The arrows work with the list closed too: it's looked for then.
    let mut waiting = use_signal(|| None::<(PartId, LayerId, bool)>);
    let step_now = use_callback(move |(part, layer, back): (PartId, LayerId, bool)| {
        let kit = shown.peek().clone();
        let (Some(whose), Some((_, now))) = (kit.part(part), kit.layer(layer)) else {
            return;
        };
        let Some(all) = sounds.peek().clone() else { return };
        let kinds = drums::kinds_of(whose);
        let only = (!*every.peek() && !kinds.is_empty()).then_some(kinds);
        let listed = edit::listed(&all, only, &find.peek());
        if let Some(next) = edit::beside(&listed, &now.source.pack, back) {
            choose.call((part, Some(layer), next.pack.clone()));
        }
    });
    let step = use_callback(move |asked| {
        if sounds.peek().is_some() {
            step_now.call(asked);
        } else {
            waiting.set(Some(asked));
            look.call(());
        }
    });
    use_effect(move || {
        if sounds.read().is_none() {
            return;
        }
        let asked = waiting.write().take();
        if let Some(asked) = asked {
            step_now.call(asked);
        }
    });
    Shelf {
        sounds,
        known,
        learn,
        choose,
        step,
    }
}
