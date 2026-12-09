//! Ignition's Colour Presets page (from the main page's colour chip, and
//! More): the presets, each an ordered set of the show's colours (a tap
//! plays one, as GO MODE says; NEXT steps through its colours), and the
//! one being edited: its colours turned in or out, a new preset. Looks
//! that name a scheme slot (primary, secondary, accent) take their colours
//! from the preset playing.

use dioxus::prelude::*;
use launcher_model::busk::{BuskPress, Change};
use launcher_model::desk::{ColourPreset, PhoneDesk};
use launcher_model::live_fx::LightAsk;

use crate::icons::{I, Icon};
use crate::pages::live::{now_ms, use_busk};

/// The presets as the desk would keep them: name and colour names.
fn kept(presets: &[ColourPreset]) -> Vec<(String, Vec<String>)> {
    presets.iter().map(|p| (p.name.clone(), p.colours.iter().map(|(name, _)| name.clone()).collect())).collect()
}

/// The Colour Presets page.
#[component]
pub fn PhoneColours(desk: PhoneDesk, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let mut editing = use_signal(|| None::<usize>);
    let now = busk.read().clone();
    let playing = now.pending.preset.unwrap_or(now.preset);
    let pick = move |n: usize| {
        let mut busk = busk;
        let drives = busk.write().press(BuskPress::Change { change: Change::Preset(n), at: now_ms() });
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    };
    let presets = desk.presets.clone();
    let open = editing().filter(|n| *n < presets.len());
    rsx! {
        div { class: "cp", "data-colour-presets": "{presets.len()}",
            if !desk.own_presets {
                p { class: "cp-note", "Made from the show's colours. Edit one to keep your own." }
            }
            for (n , preset) in presets.iter().enumerate() {
                div { key: "{preset.name}", class: if open == Some(n) { "cp-item open" } else { "cp-item" },
                    button { class: "cp-play", "aria-pressed": if n == playing { "true" } else { "false" }, "data-colour-preset": "{preset.name}", onclick: move |_| pick(n),
                        span { class: "cp-name", "{preset.name}" }
                        span { class: "cp-swatches",
                            for (i , (name , css)) in preset.colours.iter().enumerate() {
                                span { key: "{name}", class: if n == playing && i == now.colour % preset.colours.len().max(1) { "cp-swatch on" } else { "cp-swatch" }, style: "background:{css};" }
                            }
                        }
                    }
                    button { class: "lk-edit", title: "Edit", onclick: move |_| editing.set(if open == Some(n) { None } else { Some(n) }), Icon { name: I::Pencil, size: 16 } }
                }
            }
            button { class: "lk-new", onclick: {
                let presets = presets.clone();
                move |_| {
                    let mut all = kept(&presets);
                    all.push((format!("Preset {}", all.len() + 1), Vec::new()));
                    editing.set(Some(all.len() - 1));
                    on_light.call(LightAsk::Presets(all));
                }
            },
                Icon { name: I::Plus, size: 18 }
                "New preset"
            }
            if let Some(n) = open {
                div { class: "cp-edit", "data-colour-editing": "{presets[n].name}",
                    span { class: "lk-label", "Colours in {presets[n].name}, in order" }
                    div { class: "cp-colours",
                        for (name , css) in desk.colours.clone() {
                            {
                                let inside = presets[n].colours.iter().any(|(each, _)| *each == name);
                                let mut all = kept(&presets);
                                if inside { all[n].1.retain(|each| *each != name) } else { all[n].1.push(name.clone()) }
                                rsx! {
                                    button { key: "{name}", class: if inside { "cp-colour on" } else { "cp-colour" }, onclick: move |_| on_light.call(LightAsk::Presets(all.clone())),
                                        span { class: "cp-swatch", style: "background:{css};" }
                                        span { class: "cp-colour-name", "{name}" }
                                    }
                                }
                            }
                        }
                    }
                    button { class: "lk-btn danger", onclick: {
                        let presets = presets.clone();
                        move |_| {
                            let mut all = kept(&presets);
                            all.remove(n);
                            editing.set(None);
                            on_light.call(LightAsk::Presets(all));
                        }
                    }, Icon { name: I::Trash, size: 16 } "Remove preset" }
                }
            }
        }
    }
}
