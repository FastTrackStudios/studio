//! One effect in a window of its own, opened from its row over a mixer
//! strip: its face as large as the window, and what a mix is made by over
//! it: the effect before and after it in the chain, bypass, and two
//! settings to compare (A and B). Each edit is the `effects.*` action the
//! chain editor sends.

use dioxus::prelude::*;
use effect_chains::EffectChains;
use face::Registry;
use face_form::FormFactor;
use signal::Block;
use signal_view_model::{Catalog, SignalEdit, chain_view, edit};

use crate::{BlockFace, Focus};

/// The other of an effect's two settings, kept while its window is open.
#[derive(Debug, Clone, Default, PartialEq)]
struct Compare {
    /// B is heard; A is what's kept.
    on_b: bool,
    /// The one not heard; none till the first press, when B begins as A is.
    other: Option<Block>,
}

/// Block `block` of `chains`, on the track called `track`.
#[component]
pub fn EffectWindow(
    chains: EffectChains,
    block: u64,
    track: String,
    registry: Registry,
    catalog: Catalog,
    execute: Callback<SignalEdit, Result<(), String>>,
    /// An edit made on its face: a knob's may be a ride, which the settings
    /// compared or the bypass over it never are.
    turn: Callback<SignalEdit, Result<(), String>>,
    /// The hand took hold of its face, or let go of it.
    hold: Callback<bool>,
    /// Where envelopes have its parameters now: what its face shows of them.
    played: ReadSignal<mixer_view_model::effect_rides::Played>,
    /// Another block of the chain asked for in this window.
    onshow: EventHandler<u64>,
    tools: Element,
    matched: Option<Callback<(Block, bool), Element>>,
    library: Option<ReadSignal<signal::Presets>>,
) -> Element {
    let focus = use_signal(Focus::default);
    use_context_provider(|| crate::Holding(hold));
    let mut compare = use_signal(Compare::default);
    let mut show_presets = use_signal(|| false);
    let Some((owner, layer, now)) = chains.block(block) else {
        return rsx! { div { "data-effect-gone": "", style: "height:100%; background:#141417;" } };
    };
    let (layer, now) = (layer.to_owned(), now.clone());
    let own_face = {
        let registry = registry.clone();
        move |processor: &str, name: &str, form: FormFactor| matches!(registry.face_for(processor, name, form), face::Resolved::Own(_))
    };
    let chain = chains.chain(owner).expect("its owner's chain");
    let view = chain_view(chain, owner, &own_face, &catalog, FormFactor::Panel);
    let Some(shown) = view.block(&layer, &now.id).cloned() else {
        return rsx! {};
    };
    let order: Vec<u64> = chain
        .lanes
        .iter()
        .flat_map(|layer| &layer.blocks)
        .filter(|block| !block.unloaded && matches!(block.kind, signal::BlockKind::Signal(_)))
        .filter_map(|block| block.id.parse().ok())
        .collect();
    let at = order.iter().position(|each| *each == block).unwrap_or(0);
    let (before, after) = (at.checked_sub(1).and_then(|at| order.get(at)).copied(), order.get(at + 1).copied());
    let bypassed = now.bypass;
    let name = mixer_view_model::inserts::block_name(&now);
    let Compare { on_b, .. } = compare();

    let flip = {
        let (layer, now) = (layer.clone(), now.clone());
        move |_| {
            let was = compare.peek().clone();
            // Another effect in its place since: the first's settings aren't its.
            let other = was.other.filter(|then| then.kind.processor() == now.kind.processor());
            if let Some(then) = &other
                && let Some(back) = edit::restore(owner, &layer, &now, then)
                && execute.call(back).is_err()
            {
                return;
            }
            compare.set(Compare {
                on_b: !was.on_b,
                other: Some(now.clone()),
            });
        }
    };
    let bypass = {
        let (layer, id) = (layer.clone(), now.id.clone());
        move |_| {
            let _ = execute.call(edit::bypass_block(owner, &layer, &id, !bypassed));
        }
    };
    let button = "min-width:32px; height:28px; padding:0 10px; display:flex; align-items:center; justify-content:center; border:none; border-radius:6px; font-size:12px; font-weight:600;";
    let lit = |on: bool| {
        if on {
            "background:#3b82f6; color:#ffffff;"
        } else {
            "background:#27272a; color:#d4d4d8;"
        }
    };
    let step = |to: Option<u64>| if to.is_some() { "opacity:1;" } else { "opacity:0.35;" };

    let (a, b) = if on_b { ("#71717a", "#60a5fa") } else { ("#60a5fa", "#71717a") };
    let shade = if bypassed { 0.55 } else { 1.0 };

    rsx! {
        div { "data-effect-window": "{block}", style: "width:100%; height:100%; min-width:0; display:flex; flex-direction:column; background:#141417; color:#e4e4e7;",
            div { style: "flex:0 0 40px; display:flex; align-items:center; gap:6px; padding:0 8px;",
                button { "data-effect-before": "", title: "The effect before", style: "{button} {lit(false)} {step(before)}", onclick: move |_| if let Some(before) = before { onshow.call(before) }, "‹" }
                button { "data-effect-after": "", title: "The effect after", style: "{button} {lit(false)} {step(after)}", onclick: move |_| if let Some(after) = after { onshow.call(after) }, "›" }
                div { style: "flex:1 1 0; min-width:0; display:flex; gap:8px; overflow:hidden; white-space:nowrap; font-size:13px;",
                    div { style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; font-weight:600;", "{name}" }
                    div { style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; color:#a1a1aa;", "{track}" }
                }
                {tools}
                if let (Some(draw),Some(saved))=(matched,compare.read().other.clone()){ {draw.call((saved,on_b))} }
                if library.is_some(){
                    button{"data-effect-presets":"",style:"{button} {lit(show_presets())}",onclick:move |_|show_presets.toggle(),"Presets"}
                }
                button { "data-effect-compare": "{on_b}", title: "Compare two settings", style: "{button} {lit(false)}", onclick: flip,
                    span { style: "color:{a};", "A" }
                    span { style: "margin:0 4px; color:#52525b;", "/" }
                    span { style: "color:{b};", "B" }
                }
                button { "data-effect-bypass": "{bypassed}", style: "{button} {lit(!bypassed)}", onclick: bypass, if bypassed { "Off" } else { "On" } }
            }
            if show_presets() && let Some(library)=library{
                Presets{whose:owner,layer:layer.clone(),block:now.id.clone(),processor:shown.processor.clone(),library,execute,open:show_presets}
            }
            div { style: "flex:1 1 0; min-height:0; min-width:0; overflow:auto; padding:0 8px 8px; opacity:{shade};",
                // Listed, for its key to be heeded: another effect's face is made anew.
                for processor in [shown.processor.clone()] {
                    MovingFace { key: "{processor}", whose: owner, layer: layer.clone(), block: shown.clone(), registry: registry.clone(), played, focus, execute: turn }
                }
            }
        }
    }
}

/// The effect's face with its knobs where envelopes have them: drawn again
/// as they move, and nothing around it.
#[component]
fn MovingFace(
    whose: effect_chains::Owner,
    layer: String,
    block: signal_view_model::BlockView,
    registry: Registry,
    played: ReadSignal<mixer_view_model::effect_rides::Played>,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    let mut block = block;
    mixer_view_model::effect_rides::show(&block.parameters, &mut block.values, &played.read());
    rsx! {
        BlockFace { floating:true, tapped: false, whose, layer, block, registry, form: FormFactor::Panel, focus, execute }
    }
}

/// Save and recall the same block presets as the chain editor. Read the
/// library only while open, and never load a different type over this slot.
#[component]
fn Presets(
    whose: effect_chains::Owner,
    layer: String,
    block: String,
    processor: String,
    library: ReadSignal<signal::Presets>,
    mut open: Signal<bool>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    let _claim = use_hook(|| std::rc::Rc::new(keyboard_focus::claim()));
    let mut name = use_signal(String::new);
    let mut error = use_signal(String::new);
    let apply = use_callback(move |id: Option<String>| {
        let level = edit::PresetLevel::Block {
            layer: layer.clone(),
            block: block.clone(),
        };
        let action = if let Some(id) = id {
            edit::load_preset(whose, level, &id)
        } else {
            let label = name();
            if label.trim().is_empty() {
                return;
            }
            let id = loop {
                let id = format!("block-{}", crate::fresh());
                if library.peek().level(&signal::PresetId(id.clone())).is_none() {
                    break id;
                }
            };
            edit::save_preset(whose, level, &id, label.trim())
        };
        match execute.call(action) {
            Ok(()) => open.set(false),
            Err(why) => error.set(why),
        }
    });
    let style = "height:28px; border:0; border-radius:5px; padding:0 9px; background:#27272a; color:#eee; font-size:12px;";
    rsx! {
        // A row in the layout. Popovers over a native Frame surface can
        // look correct while sending the press to the canvas underneath.
        div{style:"flex:0 0 auto;display:flex;align-items:center;gap:6px;padding:0 8px 6px;",
                    onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"{open.set(false)}},
                    div{style:"display:flex; gap:4px;",
                        input{"data-preset-name":"",style:"{style} width:170px;",placeholder:"New preset name",value:"{name}",
                            onmounted:move |e|async move{let _=e.set_focus(true).await;},
                            oninput:move |e|name.set(e.value()),
                            onkeydown:move |e|if e.key().to_string()=="Enter"{apply.call(None)}
                        }
                        button{"data-preset-save":"",style,disabled:name.read().trim().is_empty(),onclick:move |_|apply.call(None),"Save"}
                    }
                    if !error.read().is_empty(){div{style:"color:#ffbc71; font-size:12px;","{error}"}}
                    div{style:"display:flex;gap:4px;min-width:0;max-height:100px;flex-wrap:wrap;overflow:auto;",
                        for preset in library.read().blocks.iter().filter(|p|p.block.kind.processor().to_string()==processor){
                            button{key:"{preset.id.0}", "data-effect-recall":"{preset.name}",style:"{style} flex:none;max-width:220px;text-align:left;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;",
                                onclick:{let id=preset.id.0.clone();move |_|apply.call(Some(id.clone()))},"{preset.name}"}
                        }
                    }
        }
    }
}
