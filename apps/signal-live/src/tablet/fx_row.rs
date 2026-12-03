//! The FX row. Old Studio's Perform drew the selected block in it as its
//! face from the rig-faces set (`rig_faces`), which didn't come over:
//! here the row (its box, `FX_H`, kept) holds the block's parameters as
//! plain cards in the tablet's tokens.

use dioxus::prelude::*;
use parameters::Parameter;

use super::tokens::*;
use crate::{adapter::Rig, rig};

/// The FX row's height, pt (old `fx_row::FX_H`): what the switches' rows
/// are cut from, so the dock never moves when the two swap.
pub const FX_H: f64 = 254.0;

/// The selected block's controls, in the switches' place: its name and
/// bypass, then a card for each parameter.
#[component]
pub fn FxRow() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let blocks = rig::blocks(&profile);
    let wanted = rig.selected.read().clone();
    // Nothing picked: the drive board's first pedal (the Kilt), else the
    // amp, else the first block — the preset bar's block too.
    let Some(block) = wanted
        .and_then(|id| blocks.iter().find(|block| block.id == id).cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "kilt").cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "hammer").cloned())
        .or_else(|| blocks.first().cloned())
    else {
        return rsx! {
            div { style: "flex-shrink: 0; height: {FX_H}px; display: flex; align-items: center; justify-content: center; border-top: 1px solid {WELL}; background: {SHEET}; color: {INK_3}; font-size: 15px;", "This patch has no blocks." }
        };
    };
    let on = !block.bypass;
    let name = rig::block_name(&block);
    let kind = rig::block_kind(&block);
    let parameters = studio_engine::rig::parameters_of(&block).unwrap_or_default();
    let flip = rig.clone();
    let id = block.id.clone();
    rsx! {
        div { style: "flex-shrink: 0; height: {FX_H}px; box-sizing: border-box; border-top: 1px solid {WELL}; background: {SHEET}; display: flex; align-items: stretch;",
            div { style: "width: 220px; flex-shrink: 0; display: flex; flex-direction: column; gap: 10px; padding: 16px; border-right: 1px solid {RULE}; box-sizing: border-box;",
                span { style: "font-size: 12px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3};", "{kind}" }
                span { style: "font-size: 22px; font-weight: 750; white-space: nowrap; overflow: hidden;", "{name}" }
                span { style: "flex: 1;" }
                button {
                    "aria-pressed": "{on}",
                    style: "height: 64px; display: flex; align-items: center; justify-content: center; border: none; border-radius: {R_MD}; background: {pick(on, LIVE, FILL_ON)}; color: {pick(on, ON_LIVE, INK_2)}; font-size: 18px; font-weight: 800; letter-spacing: 0.06em; font-family: {FONT}; cursor: pointer;",
                    onclick: move |_| flip.set_bypass(&id, None),
                    if on { "ON" } else { "BYPASSED" }
                }
            }
            if parameters.is_empty() {
                div { style: "flex: 1; display: flex; align-items: center; justify-content: center; color: {INK_3}; font-size: 15px;", "No controls for this block." }
            } else {
                div { style: "flex: 1; min-width: 0; display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 1px; background: {RULE};",
                    for parameter in parameters {
                        ParameterCard { key: "{parameter.name}", block: block.id.clone(), value: block.params.get(&signal::parameter_key(&parameter.id)).copied().unwrap_or(parameter.default), parameter }
                    }
                }
            }
        }
    }
}

/// One parameter: its name, its value with its unit, a bar for where it
/// sits, and steps either way (coarse and fine; a stepped one ‹ ›).
/// A double tap on the name puts it back to its default.
#[component]
fn ParameterCard(block: String, parameter: Parameter, value: f64) -> Element {
    let rig = use_context::<Rig>();
    let text = parameter.text(value);
    let fill = (parameter.normalize(value).get() * 100.0).clamp(0.0, 100.0);
    let steps: Vec<(&'static str, f64)> = match parameter.step_count() {
        Some(_) => vec![("‹", -1.0), ("›", 1.0)],
        None => vec![("−", -0.01), ("+", 0.01), ("−−", -0.05), ("++", 0.05)],
    };
    let reset = {
        let (rig, block, key, default) = (rig.clone(), block.clone(), signal::parameter_key(&parameter.id), parameter.default);
        move |_| rig.set_parameter(&block, &key, default)
    };
    rsx! {
        div { style: "min-width: 0; display: flex; flex-direction: column; gap: 10px; padding: 16px 10px 12px; background: {SHEET};",
            span { style: "font-size: 13px; font-weight: 700; letter-spacing: 0.04em; color: {INK_2}; white-space: nowrap; overflow: hidden; cursor: pointer;", ondoubleclick: reset, "{parameter.name}" }
            span { style: "font-size: 22px; font-weight: 750; color: {INK}; white-space: nowrap; overflow: hidden; font-variant-numeric: tabular-nums;", "{text}" }
            span { style: "position: relative; height: 6px; border-radius: 3px; overflow: hidden; background: {WELL};",
                span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: {fill}%; background: {INK_2};" }
            }
            span { style: "flex: 1;" }
            div { style: "display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px;",
                for (label, delta) in steps {
                    {
                        let (rig, block, parameter) = (rig.clone(), block.clone(), parameter.clone());
                        rsx! {
                            button { key: "{label}",
                                style: "height: {HIT}px; min-width: 0; display: flex; align-items: center; justify-content: center; border: none; border-radius: {R}; background: {FILL_ON}; color: {INK}; font-size: 18px; font-weight: 750; font-family: {FONT}; cursor: pointer;",
                                onclick: move |_| rig.nudge(&block, &parameter, delta),
                                "{label}"
                            }
                        }
                    }
                }
            }
        }
    }
}
