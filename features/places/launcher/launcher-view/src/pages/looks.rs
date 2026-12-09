//! Ignition's Looks page: the saved looks (a tap plays one, as GO MODE
//! says), and the one being edited: its grid of energy steps across by the
//! five focus steps down (a cell recorded, tweened over, or empty), Record
//! and Clear on the cell picked, its steps added, renamed, moved and taken
//! away, and the tags it adds to or leaves out of each live FX palette.
//! Set the stage on Macros and FX, come here, pick a cell, Record; or
//! take a look from Ignition's library, seeded onto the desk from what
//! each role does in it.

use dioxus::prelude::*;
use launcher_model::busk::{Change, Focus};
use launcher_model::desk::PhoneDesk;
use launcher_model::live_fx::{FxKind, LightAsk};
use launcher_model::looks::{Cell, LookPress, PhoneLook, new_name};

use crate::icons::{I, Icon};
use crate::pages::live::{now_ms, use_busk};

/// The Looks page.
#[component]
pub fn PhoneLooks(desk: PhoneDesk, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let mut editing = use_signal(|| None::<u32>);
    let cell = use_signal(|| (0u8, Focus::All));
    let naming = use_signal(|| None::<String>);
    let now = busk.read().clone();
    let play = move |name: String| {
        let mut busk = busk;
        let drives = busk.write().press(launcher_model::busk::BuskPress::Change { change: Change::Look(Some(name)), at: now_ms() });
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    };
    let look = |id: u32| desk.looks.iter().find(|each| each.id == id).cloned();
    let open = editing().and_then(look).or_else(|| now.look.as_deref().and_then(|name| desk.look_named(name)).cloned());
    let taken = desk.looks.clone();
    let library = desk.library_looks.clone();
    rsx! {
        div { class: "lk", "data-looks": "{desk.looks.len()}",
            div { class: "lk-list",
                for each in desk.looks.clone() {
                    {
                        let playing = now.look.as_deref() == Some(each.name.as_str());
                        let queued = now.pending.look.as_ref().is_some_and(|q| q.as_deref() == Some(each.name.as_str()));
                        let name = each.name.clone();
                        rsx! {
                            div { key: "{each.id}", class: if open.as_ref().is_some_and(|o| o.id == each.id) { "lk-item open" } else { "lk-item" },
                                button { class: "lk-play", "aria-pressed": if playing { "true" } else { "false" }, "data-queued": if queued { "true" } else { "false" }, "data-look": "{each.name}",
                                    onclick: move |_| play(name.clone()),
                                    span { class: "lk-lamp" }
                                    span { class: "lk-name", "{each.name}" }
                                    span { class: "lk-count", "{each.recorded.len()}" }
                                }
                                button { class: "lk-edit", title: "Edit", onclick: move |_| editing.set(Some(each.id)), Icon { name: I::Pencil, size: 16 } }
                            }
                        }
                    }
                }
                button { class: "lk-new", "data-look-press": "new", onclick: move |_| on_light.call(LightAsk::Look(LookPress::New(new_name(&taken)))),
                    Icon { name: I::Plus, size: 18 }
                    "New look"
                }
                // Ignition's library: a tap puts one on the desk (seeded
                // through the venue's roles) and plays it.
                if library.iter().any(|l| desk.look_named(&l.name).is_none()) {
                    p { class: "lk-none", "From the library" }
                }
                for each in library.iter().filter(|l| desk.look_named(&l.name).is_none()).cloned() {
                    {
                        let id = each.id.clone();
                        rsx! {
                            div { key: "lib-{each.id}", class: "lk-item",
                                button { class: "lk-play", "data-library-look": "{each.id}", title: "{each.intent}",
                                    onclick: move |_| on_light.call(LightAsk::FromLibrary(id.clone())),
                                    span { class: "lk-lamp" }
                                    span { class: "lk-name", "{each.name}" }
                                    span { class: "lk-count", if each.hold { "hold" } else if each.overlay { "talking" } else { "library" } }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(look) = open {
                LookEditor { look, cell, naming, desk: desk.clone(), on_light, energy: now.energy, focus: now.focus }
            } else {
                p { class: "lk-none", "Make a look, set the stage on Macros and FX, then record it here at each energy step and focus." }
            }
        }
    }
}

/// One look, edited.
#[component]
fn LookEditor(look: PhoneLook, cell: Signal<(u8, Focus)>, naming: Signal<Option<String>>, desk: PhoneDesk, on_light: Callback<LightAsk>, energy: f32, focus: f32) -> Element {
    let (step, at) = cell();
    let id = look.id;
    let mut naming = naming;
    let mut cell = cell;
    let mut fx_kind = use_signal(|| FxKind::Hit);
    let candidates = desk.candidates();
    let mut all_tags: Vec<String> = candidates.iter().flat_map(|c| c.tags.clone()).collect();
    all_tags.sort();
    all_tags.dedup();
    let kind = fx_kind();
    let desk_tags = desk.kind_tags(kind);
    let palette = desk.palette(kind, Some(&look.name));
    let chosen: Vec<String> = palette.of(&candidates).into_iter().map(|t| t.item.name().to_owned()).collect();
    let playing_step = look.nearest(energy).map(|s| s.id);
    let playing_focus = Focus::nearest(focus);
    let renaming = look.steps.iter().find(|s| s.id == step).map(|s| s.name.clone()).unwrap_or_default();
    rsx! {
        div { class: "lk-editor", "data-look-editing": "{look.name}",
            div { class: "lk-head",
                if let Some(text) = naming() {
                    input { class: "lk-input", value: "{text}", oninput: move |event| naming.set(Some(event.value())) }
                    button { class: "lk-btn", onclick: move |_| {
                        if let Some(name) = naming().filter(|n| !n.trim().is_empty()) {
                            on_light.call(LightAsk::Look(LookPress::Rename { look: id, name }));
                        }
                        naming.set(None);
                    }, "Done" }
                } else {
                    span { class: "lk-title", "{look.name}" }
                    button { class: "lk-btn", onclick: { let name = look.name.clone(); move |_| naming.set(Some(name.clone())) }, "Rename" }
                    button { class: "lk-btn danger", onclick: move |_| on_light.call(LightAsk::Look(LookPress::Delete { look: id })), Icon { name: I::Trash, size: 16 } }
                }
            }
            // The grid: steps across, focus down (All at the top).
            div { class: "lk-grid", style: "grid-template-columns: 64px repeat({look.steps.len().max(1)}, minmax(0, 1fr));",
                span {}
                for each in look.steps.clone() {
                    button { key: "s{each.id}", class: if each.id == step { "lk-step on" } else { "lk-step" }, onclick: move |_| cell.set((each.id, at)), "{each.name}" }
                }
                for f in Focus::ALL.into_iter().rev() {
                    span { key: "f{f.name()}", class: "lk-focus", "{f.name()}" }
                    for each in look.steps.clone() {
                        {
                            let drawn = look.cell(each.id, f);
                            let class = match drawn { Cell::Recorded => "lk-cell rec", Cell::Tweened => "lk-cell tween", Cell::Empty => "lk-cell" };
                            let picked = each.id == step && f == at;
                            let live = Some(each.id) == playing_step && f == playing_focus;
                            rsx! {
                                button { key: "{each.id}-{f.name()}", class: "{class}", "aria-pressed": if picked { "true" } else { "false" }, "data-live": if live { "true" } else { "false" },
                                    "data-look-cell": "{each.name}/{f.name()}",
                                    onclick: move |_| cell.set((each.id, f)),
                                }
                            }
                        }
                    }
                }
            }
            div { class: "lk-actions",
                button { class: "lk-record", "data-look-press": "record", onclick: move |_| on_light.call(LightAsk::Look(LookPress::Record { look: id, step, focus: at })),
                    span { class: "lk-rec-dot" }
                    "Record"
                }
                button { class: "lk-btn", disabled: !look.is_recorded(step, at), "data-look-press": "clear", onclick: move |_| on_light.call(LightAsk::Look(LookPress::Clear { look: id, step, focus: at })), "Clear" }
            }
            // The steps: the one picked renamed, moved, reordered, removed; one added.
            div { class: "lk-steps",
                span { class: "lk-label", "Step" }
                input { class: "lk-input", value: "{renaming}",
                    onchange: { let look = look.clone(); move |event: FormEvent| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps: look.step_renamed(step, &event.value()) })) },
                }
                button { class: "lk-btn", title: "Earlier", onclick: { let look = look.clone(); move |_| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps: look.step_reordered(step, -1) })) }, Icon { name: I::ChevLeft, size: 16 } }
                button { class: "lk-btn", title: "Later", onclick: { let look = look.clone(); move |_| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps: look.step_reordered(step, 1) })) }, Icon { name: I::ChevRight, size: 16 } }
                button { class: "lk-btn", title: "Remove", disabled: look.steps.len() <= 1, onclick: { let look = look.clone(); move |_| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps: look.step_removed(step) })) }, Icon { name: I::X, size: 16 } }
                button { class: "lk-btn", onclick: { let look = look.clone(); move |_| on_light.call(LightAsk::Look(LookPress::Steps { look: id, steps: look.step_added(&format!("Step {}", look.steps.len() + 1)) })) },
                    Icon { name: I::Plus, size: 16 }
                    "Step"
                }
            }
            // The look's live FX: each kind's tags, the desk's ones on unless
            // the look leaves them out, others added.
            div { class: "lk-fx", "data-look-fx": "{kind.name()}",
                div { class: "dk-seg",
                    for each in FxKind::ALL {
                        button { key: "{each.name()}", class: "dk-seg-btn", "aria-selected": if each == kind { "true" } else { "false" }, onclick: move |_| fx_kind.set(each), "{each.name()}" }
                    }
                }
                div { class: "lk-tags",
                    for tag in all_tags {
                        {
                            let by_desk = desk_tags.contains(&tag);
                            let on = (by_desk || palette.any.contains(&tag)) && !palette.not.contains(&tag);
                            let press = look.toggle(kind, &tag, by_desk);
                            rsx! {
                                button { key: "{tag}", class: if on { "lk-tag on" } else { "lk-tag" }, onclick: move |_| on_light.call(LightAsk::Look(press.clone())), "{tag}" }
                            }
                        }
                    }
                }
                p { class: "lk-chosen", if chosen.is_empty() { "Nothing carries these tags." } else { {chosen.join(" · ")} } }
            }
        }
    }
}
