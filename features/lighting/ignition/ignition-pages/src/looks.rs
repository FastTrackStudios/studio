//! Looks, on the shell's Looks page, in three parts: the saved looks (a tap
//! plays one), the colour presets (a tap plays one), and the groups'
//! programmer ([`crate::groups`]). Edit turns a tap into opening one: a
//! look's grid of energy steps by focus, recorded cell by cell from what's
//! live; a preset's colours, in order.

use dioxus::prelude::*;
use ignition_library::Library;
use launcher_model::busk::{BuskPress, Change, Focus};
use launcher_model::console::HOLD_MS;
use launcher_model::desk::{ColourPreset, PhoneDesk};
use launcher_model::library_looks::LibraryLook;
use launcher_model::live_fx::{FxKind, LightAsk};
use launcher_model::looks::{Cell, LookPress, PhoneLook, new_name};
use launcher_model::navigation::Tab;
use launcher_view::{I, Icon, now_ms, use_busk};

use crate::gels::{GelSheet, short};
use crate::groups::{GroupsPage, Hands};
use crate::parts::{Guarded, Seg};
use crate::picture::{LookPicture, is_hold};

/// How long a look or a preset is held on Delete before it goes, ms.
const DELETE_MS: f64 = 800.0;

/// The page's three parts, each a tab of the Launcher's model.
#[component]
pub fn LooksPage(tab: Tab, hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let part = if matches!(tab, Tab::LightColours | Tab::LightMacros) {
        tab
    } else {
        Tab::Looks
    };
    let options = vec![
        (Tab::Looks, "Looks".to_owned()),
        (Tab::LightColours, "Colour".to_owned()),
        (Tab::LightMacros, "Groups".to_owned()),
    ];
    rsx! {
        div { class: "gn-looks",
            div { class: "gn-pad-row", Seg { mark: "looks", options, on: part, pick: move |each| on_light.call(LightAsk::Open(each)) } }
            match part {
                Tab::LightColours => rsx! { Colours { hands, on_light } },
                Tab::LightMacros => rsx! { GroupsPage { hands, on_light } },
                _ => rsx! { Looks { hands, on_light } },
            }
        }
    }
}

/// The saved looks as pictures, the holds apart from them, then the
/// library's.
#[component]
fn Looks(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let mut editing = use_signal(|| false);
    let mut open = use_signal(|| None::<u32>);
    let colours = use_memo(move || hands.desk.read().colours.clone());
    let own = use_hook(|| ReadSignal::from(colours));
    let desk = hands.desk.read();
    if let Some(look) = open().and_then(|id| desk.looks.iter().find(|look| look.id == id)).cloned() {
        return rsx! { LookEditor { key: "{look.id}", hands, look, on_light, on_close: move |()| open.set(None) } };
    }
    let taken = desk.looks.clone();
    let (holds, looks): (Vec<PhoneLook>, Vec<PhoneLook>) = desk.looks.iter().cloned().partition(|look| is_hold(&look.name));
    let library: Vec<_> = desk
        .library_looks
        .iter()
        .filter(|each| desk.look_named(&each.name).is_none())
        .cloned()
        .collect();
    rsx! {
        div { class: "gn-scroll", "data-looks": "{desk.looks.len()}",
            div { class: "gn-looktiles",
                for look in looks {
                    LookTile { key: "{look.id}", look: look.clone(), own, hands, editing: editing(), on_open: move |id| open.set(Some(id)) }
                }
                button { class: "gn-looktile new", "data-look-press": "new", onclick: move |_| on_light.call(LightAsk::Look(LookPress::New(new_name(&taken)))),
                    Icon { name: I::Plus, size: 24 }
                    b { "New look" }
                }
            }
            if !holds.is_empty() {
                div { class: "gn-head", b { "Holds" } }
                div { class: "gn-looktiles",
                    for look in holds {
                        LookTile { key: "{look.id}", look: look.clone(), own, hands, editing: editing(), hold: true, on_open: move |id| open.set(Some(id)) }
                    }
                }
            }
            if !library.is_empty() {
                div { class: "gn-head", b { "Library" } }
                div { class: "gn-looktiles",
                    for each in library {
                        {
                            rsx! { LibraryTile { key: "{each.id}", look: each.clone(), own, on_light } }
                        }
                    }
                }
            }
        }
        div { class: "gn-foot-row",
            button { class: "gn-key wide", "aria-pressed": "{editing()}", "data-look-press": "edit", onclick: move |_| editing.toggle(), Icon { name: I::Pencil, size: 18 } if editing() { "Done" } else { "Edit" } }
            TakeBack { desk: hands.desk, on_light }
        }
    }
}

/// The last edit of the looks or the presets taken back, and done again.
#[component]
fn TakeBack(desk: ReadSignal<PhoneDesk>, on_light: Callback<LightAsk>) -> Element {
    let can = use_memo(move || (desk.read().can_undo, desk.read().can_redo));
    let (undo, redo) = can();
    rsx! {
        button { class: "gn-key", disabled: !undo, title: "Undo the last edit", "data-look-press": "undo", onclick: move |_| if can.peek().0 { on_light.call(LightAsk::Undo) }, Icon { name: I::Undo, size: 20 } }
        button { class: "gn-key", disabled: !redo, title: "Redo it", "data-look-press": "redo", onclick: move |_| if can.peek().1 { on_light.call(LightAsk::Redo) }, Icon { name: I::Redo, size: 20 } }
    }
}

/// A saved look, drawn as it lights the stage. A hold changes the whole
/// room: held to fire, as its key on the busk page is.
#[component]
fn LookTile(
    look: PhoneLook,
    own: ReadSignal<Vec<(String, String)>>,
    hands: Hands,
    editing: bool,
    #[props(default)] hold: bool,
    on_open: EventHandler<u32>,
) -> Element {
    let busk = use_busk();
    let name = look.name.clone();
    let word = use_memo(use_reactive((&name,), |(name,)| name));
    let playing = use_memo(move || busk.read().look.as_deref() == Some(word.read().as_str()));
    let queued = use_memo(move || {
        busk.read()
            .pending
            .look
            .as_ref()
            .is_some_and(|waits| waits.as_deref() == Some(word.read().as_str()))
    });
    let play = use_callback(move |()| {
        hands.send.call(BuskPress::Change {
            change: Change::Look(Some(word.peek().clone())),
            at: now_ms(),
        })
    });
    let drawn = Library::shared().look_named(&name).is_some();
    let inside = rsx! {
        if drawn {
            LookPicture { name: name.clone(), own }
        } else {
            span { class: "gn-pic own", LookMap { look: look.clone() } }
        }
        b { "{name}" }
        if editing { span { class: "gn-looktile-edit", Icon { name: I::Pencil, size: 18 } } }
    };
    if hold && !editing {
        return rsx! {
            Guarded { class: "gn-looktile", ms: HOLD_MS, hint: "Hold to fire", title: "Hold to fire", "aria-pressed": "{playing()}", "data-waits": "{queued()}", "data-look": "{name}", on_fire: play, {inside} }
        };
    }
    rsx! {
        button { class: "gn-looktile", "aria-pressed": "{playing()}", "data-waits": "{queued()}", "data-look": "{name}",
            onclick: move |_| if editing { on_open.call(look.id) } else { play.call(()) },
            {inside}
        }
    }
}

/// A look of Ignition's library the desk hasn't: a tap (a hold: held)
/// plays it.
#[component]
fn LibraryTile(look: LibraryLook, own: ReadSignal<Vec<(String, String)>>, on_light: Callback<LightAsk>) -> Element {
    let id = look.id.clone();
    let play = use_callback(move |()| on_light.call(LightAsk::FromLibrary(id.clone())));
    let inside = rsx! {
        LookPicture { name: look.name.clone(), own }
        b { "{look.name}" }
    };
    if look.hold {
        return rsx! { Guarded { class: "gn-looktile library", ms: HOLD_MS, hint: "Hold to fire", title: "{look.intent}", "data-library-look": "{look.id}", on_fire: play, {inside} } };
    }
    rsx! {
        button { class: "gn-looktile library", title: "{look.intent}", "data-library-look": "{look.id}", onclick: move |_| play.call(()), {inside} }
    }
}

/// A look's recorded cells, small: its steps across, focus down.
#[component]
fn LookMap(look: PhoneLook) -> Element {
    let steps = look.steps.clone();
    rsx! {
        span { class: "gn-map",
            for step in steps {
                span { key: "{step.id}", class: "gn-map-step",
                    for focus in Focus::ALL.into_iter().rev() {
                        span { key: "{focus.name()}", class: match look.cell(step.id, focus) { Cell::Recorded => "rec", Cell::Tweened => "tween", Cell::Empty => "" } }
                    }
                }
            }
        }
    }
}

/// One look, edited: its grid, Record and Clear on the cell picked, its
/// steps, and the tags its live effects are picked by.
#[component]
fn LookEditor(hands: Hands, look: PhoneLook, on_light: Callback<LightAsk>, on_close: EventHandler<()>) -> Element {
    let busk = use_busk();
    let id = look.id;
    // The cell playing now, first: what Record would store.
    let mut cell = use_signal(|| {
        let busk = busk.peek();
        (look.nearest(busk.energy).map_or(0, |step| step.id), Focus::nearest(busk.focus))
    });
    let mut naming = use_signal(|| None::<String>);
    let mut kind = use_signal(|| FxKind::Hit);
    let (step, focus) = cell();
    let desk = hands.desk.read();
    let playing = look.nearest(busk.read().energy).map(|step| step.id);
    let playing_focus = Focus::nearest(busk.read().focus);
    let ask = move |press: LookPress| on_light.call(LightAsk::Look(press));
    let rename = use_callback(move |()| {
        if let Some(name) = naming.take().filter(|name| !name.trim().is_empty()) {
            on_light.call(LightAsk::Look(LookPress::Rename { look: id, name }));
        }
    });
    let recorded = look.is_recorded(step, focus);
    let steps = look.steps.len().max(1);
    rsx! {
        div { class: "gn-scroll", "data-look-editing": "{look.name}",
            div { class: "gn-edit-head",
                button { class: "gn-key", title: "Back to the looks", "data-look-press": "close", onclick: move |_| on_close.call(()), Icon { name: I::ChevLeft, size: 20 } }
                if let Some(words) = naming() {
                    input { class: "gn-type", autofocus: true, value: "{words}", oninput: move |event| naming.set(Some(event.value())),
                        onkeydown: move |event: KeyboardEvent| {
                            event.stop_propagation();
                            if event.key().to_string() == "Enter" {
                                rename.call(());
                            }
                        },
                        onblur: move |_| rename.call(()),
                    }
                } else {
                    button { class: "gn-edit-name", title: "Rename", "data-look-press": "rename", onclick: { let name = look.name.clone(); move |_| naming.set(Some(name.clone())) }, b { "{look.name}" } }
                }
                Guarded { class: "gn-key danger", ms: DELETE_MS, hint: "Hold to delete the look", title: "Hold to delete", "data-look-press": "delete",
                    on_fire: move |()| { ask(LookPress::Delete { look: id }); on_close.call(()); },
                    Icon { name: I::Trash, size: 18 }
                }
            }
            div { class: "gn-grid", style: "grid-template-columns:84px repeat({steps}, minmax(0, 1fr));",
                span {}
                for each in look.steps.clone() {
                    button { key: "s{each.id}", class: if each.id == step { "gn-grid-step on" } else { "gn-grid-step" }, onclick: move |_| cell.set((each.id, focus)), "{each.name}" }
                }
                for down in Focus::ALL.into_iter().rev() {
                    span { key: "f{down.name()}", class: "gn-grid-focus", "{down.name()}" }
                    for each in look.steps.clone() {
                        {
                            let class = match look.cell(each.id, down) { Cell::Recorded => "gn-grid-cell rec", Cell::Tweened => "gn-grid-cell tween", Cell::Empty => "gn-grid-cell" };
                            let live = Some(each.id) == playing && down == playing_focus;
                            rsx! {
                                button { key: "{each.id}-{down.name()}", class, "aria-pressed": "{each.id == step && down == focus}", "data-now": "{live}", "data-look-cell": "{each.name}/{down.name()}", onclick: move |_| cell.set((each.id, down)),
                                    if live { span { class: "gn-lamp on" } }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "gn-pad-row",
                button { class: "gn-key record", "data-look-press": "record", onclick: move |_| ask(LookPress::Record { look: id, step, focus }), span { class: "gn-lamp on", style: "--c:#ff5a5f;" } "Record" }
                button { class: "gn-key", disabled: !recorded, "data-look-press": "clear", onclick: move |_| if recorded { ask(LookPress::Clear { look: id, step, focus }) }, "Clear" }
            }
            StepKeys { look: look.clone(), step, on_light }
            div { class: "gn-head", b { "Effects" } }
            div { class: "gn-pad-row", Seg { mark: "look-fx", class: "small", options: FxKind::ALL.iter().map(|each| (*each, each.name().to_owned())).collect::<Vec<_>>(), on: kind(), pick: move |each| kind.set(each) } }
            Tags { desk: desk.clone(), look: look.clone(), kind: kind(), on_light }
        }
        div { class: "gn-foot-row gn-end", TakeBack { desk: hands.desk, on_light } }
    }
}

/// The step picked: renamed, moved, taken away; one added.
#[component]
fn StepKeys(look: PhoneLook, step: u8, on_light: Callback<LightAsk>) -> Element {
    let id = look.id;
    let mut naming = use_signal(|| None::<String>);
    let look = use_memo(use_reactive((&look,), |(look,)| look));
    let commit = use_callback(move |()| {
        if let Some(name) = naming.take().filter(|name| !name.trim().is_empty()) {
            let steps = look.peek().step_renamed(step, &name);
            on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps }));
        }
    });
    let put = move |steps| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps }));
    let name = look
        .read()
        .steps
        .iter()
        .find(|each| each.id == step)
        .map(|each| each.name.clone())
        .unwrap_or_default();
    rsx! {
        div { class: "gn-pad-row",
            input { class: "gn-type", "data-look-press": "step-name", value: naming().unwrap_or(name), oninput: move |event| naming.set(Some(event.value())),
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    if event.key().to_string() == "Enter" {
                        commit.call(());
                    }
                },
                onblur: move |_| commit.call(()),
            }
            button { class: "gn-key", title: "The step earlier", "data-look-press": "step-earlier", onclick: move |_| put(look.peek().step_reordered(step, -1)), Icon { name: I::ChevLeft, size: 18 } }
            button { class: "gn-key", title: "The step later", "data-look-press": "step-later", onclick: move |_| put(look.peek().step_reordered(step, 1)), Icon { name: I::ChevRight, size: 18 } }
            button { class: "gn-key", title: "Take the step away", "data-look-press": "step-remove", disabled: look.read().steps.len() <= 1, onclick: move |_| if look.peek().steps.len() > 1 { put(look.peek().step_removed(step)) }, Icon { name: I::Trash, size: 18 } }
            button { class: "gn-key", title: "Add a step", "data-look-press": "step-add", onclick: move |_| { let look = look.peek(); put(look.step_added(&format!("Step {}", look.steps.len() + 1))) }, Icon { name: I::Plus, size: 18 } }
        }
    }
}

/// The tags a look's effects of one kind are picked by, and what they pick.
#[component]
fn Tags(desk: PhoneDesk, look: PhoneLook, kind: FxKind, on_light: Callback<LightAsk>) -> Element {
    let candidates = desk.candidates();
    let mut tags: Vec<String> = candidates.iter().flat_map(|each| each.tags.clone()).collect();
    tags.sort();
    tags.dedup();
    let by_desk = desk.kind_tags(kind);
    let palette = desk.palette(kind, Some(&look.name));
    let picks: Vec<String> = palette
        .of(&candidates)
        .into_iter()
        .map(|each| each.item.name().to_owned())
        .collect();
    rsx! {
        div { class: "gn-tags", "data-look-fx": "{kind.name()}",
            for tag in tags {
                {
                    let desks = by_desk.contains(&tag);
                    let on = (desks || palette.any.contains(&tag)) && !palette.not.contains(&tag);
                    let press = look.toggle(kind, &tag, desks);
                    rsx! { button { key: "{tag}", class: "gn-chip", "aria-pressed": "{on}", "data-look-tag": "{tag}", onclick: move |_| on_light.call(LightAsk::Look(press.clone())), "{tag}" } }
                }
            }
        }
        div { class: "gn-picks", if picks.is_empty() { "No effects" } else { {picks.join("  ·  ")} } }
    }
}

/// The presets as the desk keeps them: name and colour names.
fn kept(presets: &[ColourPreset]) -> Vec<(String, Vec<String>)> {
    presets
        .iter()
        .map(|preset| (preset.name.clone(), preset.colours.iter().map(|(name, _)| name.clone()).collect()))
        .collect()
}

/// The colour presets, each as wide as the page in its own colours.
#[component]
fn Colours(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let mut editing = use_signal(|| false);
    let mut open = use_signal(|| None::<usize>);
    let desk = hands.desk.read();
    let now = busk.read();
    let playing = now.pending.preset.unwrap_or(now.preset);
    let waits = now.pending.preset.is_some();
    let presets = desk.presets.clone();
    if let Some(n) = open().filter(|n| *n < presets.len()) {
        return rsx! { PresetEditor { desk: hands.desk, presets, n, colours: desk.colours.clone(), on_light, on_close: move |()| open.set(None) } };
    }
    let added = presets.clone();
    rsx! {
        div { class: "gn-scroll", "data-colour-presets": "{added.len()}",
            if added.is_empty() {
                div { class: "gn-empty small", b { "No colours" } }
            }
            for (n , preset) in presets.into_iter().enumerate() {
                button { key: "{n}", class: "gn-preset", "aria-pressed": "{n == playing}", "data-waits": "{waits && n == playing}", "data-colour-preset": "{preset.name}",
                    onclick: move |_| if editing() {
                        open.set(Some(n));
                    } else {
                        hands.send.call(BuskPress::Change { change: Change::Preset(n), at: now_ms() });
                    },
                    span { class: "gn-preset-colours",
                        for (i , (name , css)) in preset.colours.iter().enumerate() {
                            span { key: "{i}-{name}", class: if n == playing && i == now.colour % preset.colours.len().max(1) { "on" } else { "" }, style: "background:{css};" }
                        }
                    }
                    span { class: "gn-preset-name",
                        b { "{preset.name}" }
                        if editing() { Icon { name: I::Pencil, size: 18 } }
                    }
                }
            }
        }
        div { class: "gn-foot-row",
            button { class: "gn-key wide", "aria-pressed": "{editing()}", "data-colour-press": "edit", onclick: move |_| editing.toggle(), Icon { name: I::Pencil, size: 18 } if editing() { "Done" } else { "Edit" } }
            button { class: "gn-key wide", "data-colour-press": "new",
                onclick: move |_| {
                    let mut all = kept(&added);
                    all.push((format!("Preset {}", all.len() + 1), Vec::new()));
                    open.set(Some(all.len() - 1));
                    on_light.call(LightAsk::Presets(all));
                },
                Icon { name: I::Plus, size: 18 }
                "New"
            }
            TakeBack { desk: hands.desk, on_light }
        }
    }
}

/// One preset's colours, in the order they were picked.
#[component]
fn PresetEditor(
    desk: ReadSignal<PhoneDesk>,
    presets: Vec<ColourPreset>,
    n: usize,
    colours: Vec<(String, String)>,
    on_light: Callback<LightAsk>,
    on_close: EventHandler<()>,
) -> Element {
    let own = use_memo(use_reactive((&presets,), |(presets,)| kept(&presets)));
    let mut naming = use_signal(|| None::<String>);
    let rename = use_callback(move |()| {
        if let Some(name) = naming.take().filter(|name| !name.trim().is_empty()) {
            let mut all = own();
            all[n].0 = name;
            on_light.call(LightAsk::Presets(all));
        }
    });
    let mut gels = use_signal(|| false);
    let add = use_callback(move |(name, swatch): crate::gels::Picked| {
        let mut all = own();
        if all.get(n).is_some_and(|preset| !preset.1.contains(&name)) {
            on_light.call(LightAsk::Gel {
                name: name.clone(),
                css: swatch.first().cloned().unwrap_or_default(),
                columns: Vec::new(),
            });
            all[n].1.push(name);
            on_light.call(LightAsk::Presets(all));
        }
    });
    let preset = presets[n].clone();
    if gels() {
        return rsx! { GelSheet { on: preset.colours.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(), on_pick: add, on_close: move |()| gels.set(false) } };
    }
    rsx! {
        div { class: "gn-scroll", "data-colour-editing": "{preset.name}",
            div { class: "gn-edit-head",
                button { class: "gn-key", title: "Back to the presets", "data-colour-press": "close", onclick: move |_| on_close.call(()), Icon { name: I::ChevLeft, size: 20 } }
                if let Some(words) = naming() {
                    input { class: "gn-type", autofocus: true, value: "{words}", oninput: move |event| naming.set(Some(event.value())),
                        onkeydown: move |event: KeyboardEvent| {
                            event.stop_propagation();
                            if event.key().to_string() == "Enter" {
                                rename.call(());
                            }
                        },
                        onblur: move |_| rename.call(()),
                    }
                } else {
                    button { class: "gn-edit-name", title: "Rename", "data-colour-press": "rename", onclick: { let name = preset.name.clone(); move |_| naming.set(Some(name.clone())) }, b { "{preset.name}" } }
                }
                Guarded { class: "gn-key danger", ms: DELETE_MS, hint: "Hold to delete the preset", title: "Hold to delete", "data-colour-press": "delete",
                    on_fire: move |()| {
                        let mut all = own();
                        all.remove(n);
                        on_close.call(());
                        on_light.call(LightAsk::Presets(all));
                    },
                    Icon { name: I::Trash, size: 18 }
                }
            }
            div { class: "gn-palettes k-colour",
                for (name , css) in colours {
                    {
                        let place = preset.colours.iter().position(|(each, _)| *each == name);
                        let word = name.clone();
                        rsx! {
                            button { key: "{name}", class: "gn-palette", "aria-pressed": "{place.is_some()}", "data-colour-pick": "{name}",
                                onclick: move |_| {
                                    let mut all = own();
                                    match all[n].1.iter().position(|each| *each == word) {
                                        Some(at) => { all[n].1.remove(at); }
                                        None => all[n].1.push(word.clone()),
                                    }
                                    on_light.call(LightAsk::Presets(all));
                                },
                                span { class: "gn-chipcolour", style: "background:{css};", if let Some(place) = place { em { "{place + 1}" } } }
                                b { {short(&name)} }
                            }
                        }
                    }
                }
            }
        }
        div { class: "gn-foot-row",
            button { class: "gn-key wide", "data-gels": "open", onclick: move |_| gels.set(true), span { class: "gn-wheel" } "Gels" }
            TakeBack { desk, on_light }
        }
    }
}
