//! One effect in a window of its own, opened from its row over a mixer
//! strip: its face as large as the window, and what a mix is made by over
//! it: the effect before and after it in the chain, bypass, and two
//! settings to compare (A and B). Each edit is the `effects.*` action the
//! chain editor sends.

use dioxus::prelude::*;
use effect_chains::{EffectChains, Owner};
use effect_face::host::Ask;
use effect_panel::HostBar;
use effect_panel::window::HostHeader;
use face::Registry;
use face_form::FormFactor;
use signal::Block;
use signal_view_model::{Catalog, SignalEdit, chain_view, edit};

use crate::{BlockFace, Focus};

/// Whether an effect's window has its own bars out beside a face with a head
/// of its own. Provided by what shows one effect after another in the same
/// place, where the next is to be as the last was left; without it each
/// begins with them away.
#[derive(Clone, Copy)]
pub struct OwnBars(pub Signal<bool>);

/// The other of an effect's two settings, kept while its window is open.
#[derive(Debug, Clone, Default, PartialEq)]
struct Compare {
    /// B is heard; A is what's kept.
    on_b: bool,
    /// The one not heard; none till the first press, when B begins as A is.
    other: Option<Block>,
}

/// The other of block `now`'s two settings heard in its place.
fn flip(owner: Owner, layer: &str, now: &Block, mut compare: Signal<Compare>, execute: Callback<SignalEdit, Result<(), String>>) {
    let was = compare.peek().clone();
    // Another effect in its place since: the first's settings aren't its.
    let other = was.other.filter(|then| then.kind.processor() == now.kind.processor());
    if let Some(then) = &other
        && let Some(back) = edit::restore(owner, layer, now, then)
        && execute.call(back).is_err()
    {
        return;
    }
    compare.set(Compare {
        on_b: !was.on_b,
        other: Some(now.clone()),
    });
}

/// The presets saved for the effect `now` is, and which of them it is set
/// as.
fn presets_of(library: &signal::Presets, owner: Owner, layer: &str, now: &Block) -> (Vec<(String, String)>, Option<usize>) {
    let same = (library.blocks.iter()).filter(|preset| preset.block.kind.processor() == now.kind.processor());
    let mut set = None;
    let presets = same.enumerate().map(|(i, preset)| {
        // Whatever it is shown through, and whatever its bands are called.
        let block = Block {
            face: now.face.clone(),
            texts: now.texts.clone(),
            ..preset.block.clone()
        };
        if set.is_none() && edit::restore(owner, layer, now, &block).is_none() {
            set = Some(i);
        }
        (preset.id.0.clone(), preset.name.clone())
    });
    (presets.collect(), set)
}

/// The preset `step` on from the one `set`, round and round; from none, the
/// first or the last.
fn preset_beside(count: usize, set: Option<usize>, back: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match (set, back) {
        (None, false) => 0,
        (None, true) => last,
        (Some(at), false) => {
            if at == last {
                0
            } else {
                at + 1
            }
        }
        (Some(at), true) => at.checked_sub(1).unwrap_or(last),
    })
}

/// Block `block` of `chains`, on the track called `track`.
#[component]
pub fn EffectWindow(
    chains: EffectChains,
    block: u64,
    track: String,
    /// The folders the track is in, from the inside out.
    #[props(default)]
    folders: Vec<String>,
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
    /// Undo, or with `true` redo.
    undo: Option<Callback<bool>>,
    /// It isn't running: what it plays with isn't on this computer.
    #[props(default)]
    missing: bool,
) -> Element {
    let focus = use_signal(Focus::default);
    use_context_provider(|| crate::Holding(hold));
    let mut names = use_signal(Vec::new);
    use_context_provider(|| crate::TrackNames(names.into()));
    let called: Vec<String> = std::iter::once(track.clone()).chain(folders).collect();
    if *names.peek() != called {
        names.set(called);
    }
    let compare = use_signal(Compare::default);
    let mut show_presets = use_signal(|| false);
    // For a face with a header of its own: the window's things in it, and
    // the window's own bar out of the way until it's asked for.
    let mut bar = use_signal(HostBar::default);
    let away = use_signal(|| false);
    let mut more = try_use_context::<OwnBars>().map_or(away, |bars| bars.0);
    let (before, after) = chains
        .block(block)
        .and_then(|(owner, ..)| chains.chain(owner))
        .map(|chain| {
            let mut order = chain
                .lanes
                .iter()
                .flat_map(|layer| &layer.blocks)
                .filter(|block| !block.unloaded && matches!(block.kind, signal::BlockKind::Signal(_)))
                .filter_map(|block| block.id.parse::<u64>().ok());
            let mut previous = None;
            while let Some(id) = order.next() {
                if id == block {
                    return (previous, order.next());
                }
                previous = Some(id);
            }
            (None, None)
        })
        .unwrap_or_default();
    let ask = use_callback({
        let chains = chains.clone();
        move |ask: Ask| {
            let Some((owner, layer, now)) = chains.block(block) else { return };
            match ask {
                Ask::Undo | Ask::Redo => {
                    if let Some(undo) = undo {
                        undo.call(ask == Ask::Redo);
                    }
                }
                Ask::EffectBefore | Ask::EffectAfter => {
                    if let Some(next) = if ask == Ask::EffectBefore { before } else { after } {
                        onshow.call(next);
                    }
                }
                Ask::Presets => show_presets.toggle(),
                Ask::More => more.toggle(),
                Ask::CompareA | Ask::CompareB => {
                    if compare.peek().on_b != (ask == Ask::CompareB) {
                        flip(owner, layer, now, compare, execute);
                    }
                }
                Ask::PresetBefore | Ask::PresetAfter => {
                    let Some(library) = library else { return };
                    let (presets, set) = presets_of(&library.peek(), owner, layer, now);
                    let Some(at) = preset_beside(presets.len(), set, ask == Ask::PresetBefore) else {
                        // None saved yet: the place to save one.
                        show_presets.set(true);
                        return;
                    };
                    let level = edit::PresetLevel::Block {
                        layer: layer.to_owned(),
                        block: now.id.clone(),
                    };
                    let _ = execute.call(edit::load_preset(owner, level, &presets[at].0));
                }
            }
        }
    });
    let drawn = use_signal(|| false);
    let header = use_context_provider(|| HostHeader {
        bar: bar.into(),
        ask,
        drawn,
        more,
    });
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
    let bypassed = now.bypass;
    let name = mixer_view_model::inserts::block_name(&now);
    let Compare { on_b, .. } = compare();

    let preset = library.and_then(|library| {
        let (presets, set) = presets_of(&library.read(), owner, &layer, &now);
        Some(presets.get(set?)?.1.clone())
    });
    let says = HostBar {
        has_before: before.is_some(),
        has_after: after.is_some(),
        track: track.clone(),
        preset: preset.unwrap_or_else(|| "Presets".to_owned()),
        on_b,
        missing,
    };
    if *bar.peek() != says {
        bar.set(says);
    }
    let own_bar = !header.stands_in();

    let flip = {
        let (layer, now) = (layer.clone(), now.clone());
        move |_| flip(owner, &layer, &now, compare, execute)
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
    // A face with a header of its own shows by itself that it's off.
    let heads = *header.drawn.read();
    let shade = if bypassed && !heads { 0.55 } else { 1.0 };
    let ground = if heads { "#04060b" } else { "#141417" };
    let around = if own_bar { "0 8px 8px" } else { "0" };

    rsx! {
        div { "data-effect-window": "{block}", style: "width:100%; height:100%; min-width:0; display:flex; flex-direction:column; background:{ground}; color:#e4e4e7;",
            if own_bar {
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
            }
            if show_presets() && let Some(library)=library{
                Presets{whose:owner,layer:layer.clone(),block:now.id.clone(),processor:shown.processor.clone(),library,execute,open:show_presets}
            }
            div { style: "flex:1 1 0; min-height:0; min-width:0; overflow:auto; padding:{around}; opacity:{shade};",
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
        div{style:"flex:0 0 auto;display:flex;align-items:center;gap:6px;padding:6px 8px;",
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

#[cfg(test)]
mod tests {
    use super::preset_beside;

    #[test]
    fn presets_go_round_from_the_one_that_is_set() {
        assert_eq!(preset_beside(0, None, false), None);
        assert_eq!(preset_beside(3, None, false), Some(0));
        assert_eq!(preset_beside(3, None, true), Some(2));
        assert_eq!(preset_beside(3, Some(2), false), Some(0));
        assert_eq!(preset_beside(3, Some(0), true), Some(2));
        assert_eq!(preset_beside(3, Some(1), false), Some(2));
    }
}
