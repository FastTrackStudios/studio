//! The chain editor: one whose's signal chain, drawn from
//! `signal-view-model`, every gesture sent through the one `execute` it's
//! given as the `effects.*` or `presets.*` action it means.
//!
//! - The chain's header: its name and on/off, its macros (each a knob, and
//!   "assign" to the last control touched), "+ layer", the chain's presets.
//! - A lane per layer: its name, the form its faces are drawn in (pressed,
//!   it goes round the forms), mute, where it goes and its sends, its
//!   presets; its blocks in order, grouped by module, each with its face
//!   from the registry in the lane's form (`face::ProcessorFace`: its own or
//!   the generic one), its on/off, remove, its preset; and the lane's meter.
//! - Dragging a block's name onto another block (or a lane's end) moves it
//!   there, in its lane or another.
//! - The browser: every processor, built in then hosted; pressed, one is
//!   added at the end of the selected lane (or replaces the selected block
//!   while "replace" is on).
//! - The selected block's panel-size face, beside.
//!
//! - Live (a host with an engine provides [`LiveTaps`]): a meter between
//!   every two blocks and at each end, each what the engine's tap there
//!   heard; the spectrum of the chain's output; what's coming in and its
//!   monitoring latency. Only what the engine measured is drawn: a chain
//!   the engine runs as one node (more layers, modules) can't be tapped
//!   between its blocks, and says so.
//!
//! Re-renders: a block is a component of its own, so a parameter change
//! re-renders that block's face, and of the generic face only the control
//! that moved (`face::Renders` counts them). Meters are read by a leaf of
//! their own: a meter moving re-renders no face.

pub use bass_channel_view::{BassPreset, Library as BassLibrary};
pub mod builtin;
mod gate_face;
mod master_face;
pub mod strip;
pub mod window;

use std::rc::Rc;

use dioxus::prelude::*;
use effect_chains::{EffectChains, Owner as ChainOwner};
use face::{FaceProps, ProcessorFace, Registry};
use face_form::FormFactor;
use parameters::ParameterId;
use signal_view_model::{BlockView, Catalog, ChainView, LayerView, SignalEdit, chain_view, edit, edit::PresetLevel, next_block_id};

/// A preset the editor can load: its id, its name and its level.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetEntry {
    pub id: String,
    pub name: String,
    /// `block`, `module`, `layer` or `chain`.
    pub level: &'static str,
}

/// Each lane's output level, 0 to 1, by layer name: what the lanes' meters
/// show. Provided as context by a host with meters.
#[derive(Clone, Copy)]
pub struct Meters(pub ReadSignal<Vec<(String, f32)>>);

/// What the engine's live taps heard, for a host with an engine: the
/// level between the blocks (`levels[0]` into the first block, `levels[n]`
/// out of block n, dBFS), the chain's output spectrum (dB per band, low to
/// high), what's playing in and its latency, or why there's nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    pub compressors: Vec<(String, comp::MeterReadings)>,
    pub levels: Vec<f32>,
    pub spectrum: Vec<f32>,
    pub status: String,
    /// Why nothing between the blocks is drawn, when nothing is.
    pub note: Option<String>,
}

/// [`Live`], as context: read by leaves of their own, so a meter moving
/// re-renders no face.
#[derive(Clone, Copy)]
pub struct LiveTaps(pub ReadSignal<Live>);

/// Where in a chain something from the host's browser goes, by the id of the
/// effect there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseAt {
    Before(String),
    After(String),
    Over(String),
    /// A chain with nothing in it.
    Chain(ChainOwner),
}

/// The host's browser, as context, asked for something to go there. Its gaps
/// have a + then, and its blocks a way to try others in their place.
#[derive(Clone, Copy)]
pub struct BrowseInto(pub Callback<BrowseAt>);

/// A + in a gap of the chain.
#[component]
fn Gap(at: BrowseAt) -> Element {
    let Some(browse) = try_use_context::<BrowseInto>() else {
        return rsx! {};
    };
    let named = match &at {
        BrowseAt::Before(id) => format!("before:{id}"),
        BrowseAt::After(id) => format!("after:{id}"),
        BrowseAt::Over(id) => format!("over:{id}"),
        BrowseAt::Chain(_) => "chain".to_owned(),
    };
    rsx! {
        button { "data-gap": "{named}", title: "Add an effect here, from the browser", aria_label: "Add an effect here",
            style: "flex:none; align-self:center; width:22px; height:22px; padding:0; display:flex; align-items:center; justify-content:center; border:1px dashed #555; border-radius:11px; background:transparent; color:#bbb;",
            onclick: move |event| {
                event.stop_propagation();
                browse.0.call(at.clone());
            },
            "+"
        }
    }
}

use effect_panel::window::Feeds;

/// The way to a block's own feeds (its bands' moving gains, its spectra), as
/// context, for a host with an engine. Asked by each panel drawn, for its
/// own block, so an effect nobody's looking at measures nothing.
#[derive(Clone, Copy)]
pub struct ReadFeeds {
    /// A block's feeds now, by its id: `None` for one that has none.
    pub of: Callback<String, Option<Feeds>>,
    /// Moves each time the feeds are worth reading again.
    pub beat: ReadSignal<u64>,
}

impl ReadFeeds {
    /// `block`'s feeds now; whoever asks is run again on the next beat, also
    /// when there are none (its effect may still be being made).
    fn now(&self, block: &str) -> Feeds {
        let _ = self.beat.read();
        self.of.call(block.to_string()).unwrap_or_default()
    }
}

/// Every chain gesture there is, and its binding; one the editor can't do
/// yet says so and why (the page lists them all, so a gap is seen).
pub const GESTURES: &[(&str, &str)] = &[
    ("turn a knob", "drag it up or down"),
    ("a switch", "press it: the next choice"),
    ("bypass a block", "its footswitch (a pedal), its lamp, or On/Off on the block"),
    ("add a block", "a processor in the browser: at the end of the lane picked"),
    ("move a block", "drag its name onto another block, or a lane's end"),
    ("add a block in a gap", "the + between two blocks, then a row of the browser"),
    ("try others in a block's place", "Browse on the block, then the browser's rows"),
    ("remove a block", "× on the block"),
    ("replace a block", "replace mode, then a processor in the browser"),
    ("a lane's form", "the lane's form button: pedal, amp head, rack, strip, block, mini"),
    ("save a block preset", "Save on the block"),
    ("save a layer or chain preset", "Save layer, Save chain"),
    (
        "load a preset",
        "press it: a block's into the block picked, a layer's into the lane picked, a chain's into the chain",
    ),
    ("group blocks into a module", "Group on a block"),
    ("a macro", "touch a control, then assign on the macro"),
    (
        "the chain played live",
        "an armed track monitoring its input: filmed in the signal script, where the engine plays",
    ),
    (
        "the same face in the mixer's insert",
        "an FX slot pressed in the mixer: the block's face in the strip, a block where it's narrow",
    ),
    (
        "save a module preset",
        "not yet: no button for it (the action is there, presets.save_module_preset)",
    ),
    (
        "parallel layers drawn as branches",
        "not yet: a send is shown as its text beside the lane",
    ),
];

/// What the editor names, for scripts (`showcase_kit::point`).
pub const POINTING: &[(&str, &str)] = &[
    ("the chain", "[data-chain]"),
    ("the lane {name}", "[data-layer={name}]"),
    ("the block {name}", "[data-block-named={name}]"),
    ("the name of block {name}", "[data-block-named={name}] [data-block-name]"),
    ("the {knob} knob of block {name}", "[data-block-named={name}] [data-knob={knob}]"),
    (
        "the {switch} switch of block {name}",
        "[data-block-named={name}] [data-switch={switch}]",
    ),
    ("the footswitch of block {name}", "[data-block-named={name}] [data-footswitch]"),
    ("the bypass of block {name}", "[data-block-named={name}] [data-block-bypass]"),
    ("the remove button of block {name}", "[data-block-named={name}] [data-remove-block]"),
    ("the save button of block {name}", "[data-block-named={name}] [data-save-block]"),
    ("the {processor} in the browser", "[data-pick={processor}]"),
    ("the end of lane {name}", "[data-lane-end={name}]"),
    ("the form button of lane {name}", "[data-lane-form={name}]"),
    ("the save chain button", "[data-save-chain]"),
    ("the preset {name}", "[data-preset-named={name}]"),
    ("the presets", "[data-presets]"),
    ("the meter after block {n}", "[data-tap-meter={n}]"),
    ("the spectrum", "[data-spectrum]"),
    ("the live line", "[data-live]"),
    ("the strip face of block {id}", "[data-strip-face={id}]"),
    (
        "the {knob} knob of the strip face of block {id}",
        "[data-strip-face={id}] [data-knob={knob}]",
    ),
];

/// The forms a lane's form button goes round.
pub const LANE_FORMS: [FormFactor; 6] = [
    FormFactor::Pedal,
    FormFactor::AmpHead,
    FormFactor::Rack { units: 2 },
    FormFactor::Lane,
    FormFactor::Block,
    FormFactor::Mini,
];

/// Where a person is: the selected lane and block, the last control
/// touched (for "assign"), a block being dragged, and replace mode.
#[derive(Debug, Clone, Default, PartialEq)]
struct Focus {
    layer: Option<String>,
    block: Option<(String, String)>,
    touched: Option<(String, String, ParameterId, f64, f64)>,
    dragging: Option<(String, String)>,
    replace: bool,
}

/// The editor for `whose` chain in `chains`.
#[component]
pub fn ChainEditor(
    chains: EffectChains,
    whose: ChainOwner,
    registry: Registry,
    catalog: Catalog,
    /// The form a lane without one of its own is drawn in.
    form: FormFactor,
    execute: Callback<SignalEdit, Result<(), String>>,
    #[props(default)] presets: Vec<PresetEntry>,
    /// The number an effect added here gets (`ProjectState::next_block`:
    /// past those a kept mix still has); none, past `chains`' own.
    #[props(default)]
    next_block: Option<u64>,
    /// Show the selected block's panel beside (off in a mixer strip).
    #[props(default = true)]
    panel: bool,
) -> Element {
    let mut focus = use_signal(Focus::default);
    let next = next_block.map_or_else(|| next_block_id(&chains), |id| id.to_string());
    let registry_for_view = registry.clone();
    let own_face = move |processor: &str, name: &str, form: FormFactor| {
        matches!(registry_for_view.face_for(processor, name, form), face::Resolved::Own(_))
    };
    let Some(chain) = chains.chain(whose) else {
        return rsx! {
            div { "data-chain": "none", class: "chain chain-empty", style: "display:flex; gap:12px; align-items:flex-start; padding:12px; color:#aaa; font-family:Fira Sans, DejaVu Sans, sans-serif; font-size:11px;",
                div { style: "flex:1 1 auto; display:flex; flex-direction:column; gap:8px;",
                    span { style: "font-size:13px;", "No effects yet: add one from the browser, or load a chain preset." }
                    Gap { at: BrowseAt::Chain(whose) }
                    LiveLine { tapped: true }
                }
                div { style: "display:flex; flex-direction:column; gap:8px; width:220px; flex:0 0 220px;",
                    // A chain preset loads into an empty chain too.
                    PresetList { presets: presets.iter().filter(|preset| preset.level == "chain").cloned().collect::<Vec<_>>(), whose, focus, execute }
                    Browser { catalog: catalog.clone(), on_pick: move |id: String| {
                        if let Some(processor) = catalog.get(&id) && let Some(edit) = edit::add_block(next.clone(), whose, "Main", processor, None) {
                            let _ = execute.call(edit);
                        }
                    } }
                }
            }
        };
    };
    let view = chain_view(chain, whose, &own_face, &catalog, form);
    let selected_layer = focus
        .read()
        .layer
        .clone()
        .or_else(|| view.layers.first().map(|layer| layer.name.clone()));
    let send = move |edit: SignalEdit| {
        let _ = execute.call(edit);
    };
    let (pick_catalog, pick_layer) = (catalog.clone(), selected_layer.clone());
    let pick = move |id: String| {
        let Some(processor) = pick_catalog.get(&id) else { return };
        let focused = focus.peek().clone();
        let edit = match (&focused.block, focused.replace) {
            (Some((layer, block)), true) => edit::replace_block(whose, layer, block, processor),
            _ => edit::add_block(next.clone(), whose, pick_layer.as_deref().unwrap_or("Main"), processor, None),
        };
        if let Some(edit) = edit {
            send(edit);
        }
    };
    let selected = focus
        .read()
        .block
        .clone()
        .and_then(|(layer, block)| view.block(&layer, &block).cloned().map(|view| (layer, view)));
    // Tapped between its blocks: a chain the engine runs block by block
    // (one layer, no modules: `project_graph::effects`' plain chain).
    let tapped = view.layers.len() == 1 && view.layers[0].groups.iter().all(|group| group.module.is_none());
    rsx! {
        div { "data-chain": "{view.name}", class: "chain", style: "display:flex; flex-wrap:wrap; gap:12px; align-items:flex-start; color:#ddd; font-family:Fira Sans, DejaVu Sans, sans-serif; font-size:11px;",
            // The lanes take what the browser and an open panel leave; with
            // less than this left, the panel goes under them.
            div { style: "display:flex; flex-direction:column; gap:8px; min-width:0; flex:1 1 480px;",
                ChainHeader { view: view.clone(), focus, execute }
                LiveLine { tapped }
                for layer in view.layers.clone() {
                    Lane { key: "{layer.name}", whose, layer: layer.clone(), registry: registry.clone(), focus, execute, selected: selected_layer.as_deref() == Some(layer.name.as_str()), tapped }
                }
            }
            div { style: "display:flex; flex-direction:column; gap:8px; width:220px; flex:0 0 220px;",
                PresetList { presets: presets.clone(), whose, focus, execute }
                button {
                    "data-replace": if focus.read().replace { "on" } else { "off" },
                    onclick: move |_| focus.with_mut(|focus| focus.replace = !focus.replace),
                    if focus.read().replace { "Replacing the selected block" } else { "Adding to the selected lane" }
                }
                Browser { catalog: catalog.clone(), on_pick: pick }
            }
            if panel && let Some((layer, block)) = selected {
                div { "data-selected": "{block.id}", "data-signal-selected": "{block.name}", style: "flex:0 1 auto; min-width:0; max-width:100%; box-sizing:border-box; border-left:1px solid #333; padding-left:12px;",
                    // Keyed by processor: another processor's face is mounted
                    // afresh, not diffed into the last one's.
                    BlockFace { key: "{block.processor}:{block.index}:{tapped}", tapped, whose, layer, block: block.clone(), registry: registry.clone(), form: FormFactor::Panel, focus, execute }
                }
            }
        }
    }
}

#[component]
fn ChainHeader(view: ChainView, focus: Signal<Focus>, execute: Callback<SignalEdit, Result<(), String>>) -> Element {
    let whose = view.owner;
    let send = move |edit: SignalEdit| {
        let _ = execute.call(edit);
    };
    let bypass = view.bypass;
    let layers = view.layers.len();
    rsx! {
        div { "data-chain-header": "{view.name}", style: "display:flex; gap:8px; align-items:center; flex-wrap:wrap;",
            span { style: "font-size:13px; font-weight:600;", "{view.name}" }
            button { "data-chain-bypass": if bypass { "off" } else { "on" },
                onclick: move |_| send(SignalEdit::Effects(effect_chains::EffectsAction { owner: whose, action: signal::ChainAction::BypassChain { bypass: !bypass } })),
                if bypass { "Off" } else { "On" }
            }
            for each in view.macros.clone() {
                MacroKnob { whose, name: each.name.clone(), value: each.value, targets: each.targets, focus, execute }
            }
            button { "data-add-macro": "", onclick: move |_| send(edit::add_macro(whose, &format!("Macro {}", view.macros.len() + 1))), "+ macro" }
            button { "data-add-layer": "", onclick: move |_| send(edit::add_layer(whose, &format!("Layer {}", layers + 1))), "+ layer" }
            button { "data-save-chain": "", onclick: move |_| send(edit::save_preset(whose, PresetLevel::Chain, &format!("chain-{}", fresh()), "Chain")), "Save chain" }
        }
    }
}

/// A preset id no other has: the clock's nanoseconds where there's a
/// clock, a counter where there isn't (a test's).
fn fresh() -> u64 {
    // layout:allow(static) one counter of ids handed out, so two saves in a frame differ
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[component]
fn MacroKnob(
    whose: ChainOwner,
    name: String,
    value: f64,
    targets: usize,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    let (set_name, assign_name) = (name.clone(), name.clone());
    let percent = (value * 100.0).round();
    rsx! {
        div { "data-macro": "{name}", style: "display:flex; gap:4px; align-items:center; padding:2px 6px; border:1px solid #444; border-radius:10px;",
            span { "{name} {percent}%" }
            button { onclick: move |_| { let _ = execute.call(edit::set_macro(whose, &set_name, (value + 0.1).min(1.0))); }, "+" }
            button { "data-assign": "{name}",
                onclick: move |_| {
                    if let Some((layer, block, parameter, min, max)) = focus.peek().touched.clone() {
                        let _ = execute.call(edit::assign_macro(whose, &assign_name, &layer, &block, &parameter, (min, max)));
                    }
                },
                "assign"
            }
            span { style: "color:#888;", "{targets}" }
        }
    }
}

#[component]
fn Lane(
    whose: ChainOwner,
    layer: LayerView,
    registry: Registry,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
    selected: bool,
    #[props(default)] tapped: bool,
) -> Element {
    let send = move |edit: SignalEdit| {
        let _ = execute.call(edit);
    };
    let name = layer.name.clone();
    let next_form = LANE_FORMS
        .iter()
        .position(|form| *form == layer.form)
        .map_or(LANE_FORMS[0], |at| LANE_FORMS[(at + 1) % LANE_FORMS.len()]);
    let mute = layer.mute;
    let count = layer.blocks().count() as u32;
    let (select_name, form_name, mute_name, save_name, drop_name, remove_name) =
        (name.clone(), name.clone(), name.clone(), name.clone(), name.clone(), name.clone());
    let border = if selected { "#7aa2f7" } else { "#333" };
    rsx! {
        div { "data-layer": "{name}", "data-form": "{layer.form.id()}",
            style: "border:1px solid {border}; border-radius:6px; padding:6px; display:flex; flex-direction:column; gap:6px;",
            onclick: move |_| focus.with_mut(|focus| focus.layer = Some(select_name.clone())),
            div { style: "display:flex; flex-wrap:wrap; gap:6px; align-items:center;",
                span { style: "font-weight:600;", "{name}" }
                button { "data-lane-form": "{name}", onclick: move |_| send(edit::set_layer_form(whose, &form_name, Some(next_form))), "{layer.form.id()}" }
                button { "data-lane-mute": "{name}", onclick: move |_| send(SignalEdit::Effects(effect_chains::EffectsAction { owner: whose, action: signal::ChainAction::MuteLayer { layer: mute_name.clone(), mute: !mute } })),
                    if mute { "Muted" } else { "Mute" }
                }
                if let Some(to) = &layer.to { span { "→ {to}" } }
                for send_to in layer.sends.clone() { span { "data-send": "{send_to.to}", "→ {send_to.to} {send_to.gain_db} dB" } }
                LaneMeter { layer: name.clone() }
                button { "data-save-layer": "{name}", onclick: move |_| send(edit::save_preset(whose, PresetLevel::Layer { layer: save_name.clone() }, &format!("layer-{}", fresh()), &save_name)), "Save layer" }
                button { "data-remove-layer": "{name}", onclick: move |_| send(edit::remove_layer(whose, &remove_name)), "×" }
            }
            // Blocks in order, left to right, then on down: a rack of wide
            // units wraps rather than scrolling out of sight.
            div { style: "display:flex; flex-wrap:wrap; gap:8px; align-items:center;",
                for group in layer.groups.clone() {
                    div { "data-module": group.module.as_ref().map_or(String::new(), |module| module.id.clone()),
                        style: if group.module.is_some() { "display:flex; flex-wrap:wrap; gap:8px; padding:4px; border:1px dashed #555; border-radius:6px;" } else { "display:flex; flex-wrap:wrap; gap:8px;" },
                        if let Some(module) = group.module.clone() {
                            div { style: "display:flex; flex-direction:column; gap:4px; color:#aaa;",
                                span { "{module.name}" }
                                button { "data-ungroup": "{module.id}", onclick: { let layer = name.clone(); move |_| send(edit::remove_module(whose, &layer, &module.id)) }, "Ungroup" }
                            }
                        }
                        for block in group.blocks.clone() {
                            // Keyed by what it is too: a block that becomes another
                            // processor (a replace, a preset loaded) is mounted
                            // afresh. Diffed in place, Blitz kept a removed text
                            // node in its parent's layout and panicked laying out.
                            // What's heard out of it (and into the first) stays
                            // beside it where the lane goes on below.
                            div { key: "{block.id}:{block.processor}:{block.name}", style: "display:flex; gap:8px; align-items:flex-start;",
                                if tapped && block.index == 0 { TapMeter { place: 0 } }
                                Gap { at: BrowseAt::Before(block.id.clone()) }
                                Block { tapped, whose, layer: name.clone(), block: block.clone(), registry: registry.clone(), focus, execute }
                                if tapped { TapMeter { place: block.index + 1 } }
                            }
                        }
                    }
                }
                if let Some(last) = layer.blocks().last() {
                    Gap { at: BrowseAt::After(last.id.clone()) }
                }
                // The lane's end: a block dropped here goes last.
                div { "data-lane-end": "{name}", style: "width:40px; min-height:40px; border:1px dashed #444; border-radius:6px;",
                    onmouseup: move |_| {
                        if let Some((from_layer, block)) = focus.peek().dragging.clone() {
                            let at = if from_layer == drop_name { count.saturating_sub(1) } else { count };
                            send(edit::move_block(whose, &from_layer, &block, &drop_name, at));
                        }
                        focus.with_mut(|focus| focus.dragging = None);
                    }
                }
            }
        }
    }
}

/// The level the engine's tap heard at `place` (0: into the first block,
/// n: out of block n), as a vertical bar from -60 dBFS: a leaf of its own.
/// Its box is the same whatever it says, so a level moving moves nothing.
#[component]
fn TapMeter(place: u32) -> Element {
    let level = try_use_context::<LiveTaps>().and_then(|live| live.0.read().levels.get(place as usize).copied());
    // Wide enough for the longest it says.
    let column = "width:28px; display:flex; flex-direction:column; align-items:center; gap:2px; flex:0 0 auto;";
    let label = "height:11px; line-height:11px; font-size:9px; white-space:nowrap; color:#888;";
    let Some(db) = level else {
        return rsx! {
            div { "data-tap-meter": "{place}", "data-db": "", style: "{column}",
                div { style: "width:6px; height:72px; background:#1a1a1e; border-radius:3px;" }
                span { style: "{label}" }
            }
        };
    };
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0) * 72.0;
    let colour = if db > -6.0 {
        "#f7768e"
    } else if db > -18.0 {
        "#e0af68"
    } else {
        "#9ece6a"
    };
    let shown = if db <= -120.0 { "silent".to_owned() } else { format!("{db:.0}") };
    rsx! {
        div { "data-tap-meter": "{place}", "data-db": "{db:.1}", title: "{shown} dBFS", style: "{column}",
            div { style: "width:6px; height:72px; background:#1a1a1e; border-radius:3px; position:relative; overflow:hidden;",
                div { style: "position:absolute; left:0; bottom:0; width:6px; height:{fill:.0}px; background:{colour};" }
            }
            span { style: "{label}", "{shown}" }
        }
    }
}

/// What's coming in, the latency it's heard with, and the spectrum of the
/// chain's output, from the engine's taps; or why nothing is measured.
#[component]
fn LiveLine(tapped: bool) -> Element {
    let Some(live) = try_use_context::<LiveTaps>() else {
        return rsx! {};
    };
    let live = live.0.read().clone();
    let note = live.note.clone().or_else(|| {
        (!tapped).then(|| "A chain with more layers or modules plays as one node: the engine can't tap between its blocks yet.".to_owned())
    });
    let (width, height) = (240.0, 40.0);
    let bars = spectrum_bars(&live.spectrum, width, height);
    rsx! {
        div { "data-live": "{live.status}", style: "display:flex; flex-wrap:wrap; gap:4px 12px; align-items:center; color:#aaa;",
            span { "{live.status}" }
            if let Some(note) = note { span { "data-live-note": "", style: "color:#e0af68;", "{note}" } }
            if !live.spectrum.is_empty() {
                svg { "data-spectrum": "", width: "{width}", height: "{height}", view_box: "0 0 {width} {height}", style: "flex:0 0 auto;",
                    rect { x: "0", y: "0", width: "{width}", height: "{height}", fill: "#101013" }
                    path { d: "{bars}", fill: "#7aa2f7" }
                }
            }
        }
    }
}

/// The spectrum's bars as one path, from -90 dB up: a band with nothing in it
/// has none (a `rect` without a height is refused, with a warning each time
/// it's drawn).
fn spectrum_bars(spectrum: &[f32], width: f64, height: f64) -> String {
    let each = width / spectrum.len().max(1) as f64;
    let wide = (each - 2.0).max(1.0);
    spectrum
        .iter()
        .enumerate()
        .map(|(n, db)| (n as f64 * each + 1.0, (f64::from(*db) + 90.0).clamp(0.0, 90.0) / 90.0 * height))
        .filter(|(_, tall)| *tall > 0.0)
        .map(|(x, tall)| format!("M{x} {height}v{}h{wide}v{tall}z", -tall))
        .collect()
}

/// A lane's level: a leaf of its own, so a meter moving re-renders nothing else.
#[component]
fn LaneMeter(layer: String) -> Element {
    let level = try_use_context::<Meters>()
        .and_then(|meters| meters.0.read().iter().find(|(name, _)| *name == layer).map(|(_, level)| *level))
        .unwrap_or(0.0);
    let width = (level.clamp(0.0, 1.0) * 60.0).round();
    rsx! {
        div { "data-meter": "{layer}", style: "width:60px; height:6px; background:#222; border-radius:3px; position:relative;",
            div { style: "position:absolute; left:0; top:0; height:6px; width:{width}px; background:#9ece6a; border-radius:3px;" }
        }
    }
}

#[component]
fn Block(
    tapped: bool,
    whose: ChainOwner,
    layer: String,
    block: BlockView,
    registry: Registry,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    let send = move |edit: SignalEdit| {
        let _ = execute.call(edit);
    };
    let (id, bypass) = (block.id.clone(), block.bypass);
    let browse = try_use_context::<BrowseInto>();
    let (
        grab_layer,
        grab_id,
        drop_layer,
        drop_id,
        select_layer,
        select_id,
        remove_layer,
        remove_id,
        save_layer,
        save_id,
        bypass_layer,
        bypass_id,
    ) = (
        layer.clone(),
        id.clone(),
        layer.clone(),
        id.clone(),
        layer.clone(),
        id.clone(),
        layer.clone(),
        id.clone(),
        layer.clone(),
        id.clone(),
        layer.clone(),
        id.clone(),
    );
    let index = block.index;
    let save_name = block.name.clone();
    let selected = focus
        .read()
        .block
        .as_ref()
        .is_some_and(|(at, chosen)| *at == layer && *chosen == id);
    let border = if selected { "#7aa2f7" } else { "#444" };
    rsx! {
        div { "data-block": "{id}", "data-block-named": "{block.name}", "data-processor": "{block.processor}",
            "data-face": if block.face == signal_view_model::FaceChoice::Own { "own" } else { "generic" },
            style: "display:flex; flex-direction:column; gap:4px; border:1px solid {border}; border-radius:6px; padding:4px; background:#1b1b1f;",
            onmouseup: move |_| {
                if let Some((from_layer, moving)) = focus.peek().dragging.clone()
                    && moving != drop_id
                {
                    send(edit::move_block(whose, &from_layer, &moving, &drop_layer, index));
                }
                focus.with_mut(|focus| focus.dragging = None);
            },
            div { style: "display:flex; gap:4px; align-items:center;",
                span { "data-block-name": "{id}", style: "cursor:grab; font-weight:600;",
                    onmousedown: move |_| focus.with_mut(|focus| focus.dragging = Some((grab_layer.clone(), grab_id.clone()))),
                    onclick: move |_| focus.with_mut(|focus| {
                        focus.block = Some((select_layer.clone(), select_id.clone()));
                        focus.layer = Some(select_layer.clone());
                    }),
                    "{block.name}"
                }
                button { "data-block-bypass": "{id}", onclick: move |_| send(edit::bypass_block(whose, &bypass_layer, &bypass_id, !bypass)), if bypass { "Off" } else { "On" } }
                if let Some(open) = edit::open_editor(&block) {
                    button { "data-open-editor": "{id}", title: "Open the plug-in's own window", onclick: move |_| send(open.clone()), "Edit" }
                }
                if let Some(browse) = browse {
                    button { "data-browse-over": "{id}", title: "Try others in its place, from the browser", onclick: { let id = id.clone(); move |_| browse.0.call(BrowseAt::Over(id.clone())) }, "Browse" }
                }
                if block.module.is_none() {
                    button { "data-group": "{id}", onclick: { let (layer, id) = (layer.clone(), id.clone()); move |_| send(edit::add_module(whose, &layer, &format!("m{id}"), "Module", &[id.as_str()])) }, "Group" }
                }
                button { "data-save-block": "{id}", onclick: move |_| send(edit::save_preset(whose, PresetLevel::Block { layer: save_layer.clone(), block: save_id.clone() }, &format!("block-{}", fresh()), &save_name)), "Save" }
                button { "data-remove-block": "{id}", onclick: move |_| send(edit::remove_block(whose, &remove_layer, &remove_id)), "×" }
            }
            BlockFace { key: "{block.processor}:{block.index}:{tapped}", tapped, whose, layer: layer.clone(), block: block.clone(), registry, form: block.form, focus, execute }
        }
    }
}

/// Told when the hand takes hold of an effect's face, and when it lets go:
/// what an effect's own window gives its face.
#[derive(Clone, Copy)]
pub struct Holding(pub Callback<bool>);

/// What the track of a window's effects is called, then the folders it is in,
/// from the inside out: an equaliser takes its instrument from it. Without
/// one, the layer's name stands for it.
#[derive(Clone, Copy)]
pub struct TrackNames(pub ReadSignal<Vec<String>>);

/// The effects a window draws with controls of its own instead of the
/// panel of the faces library: what the window gives its faces.
#[derive(Clone, Copy)]
pub struct OwnControls(pub &'static [&'static str]);

/// A block's face in `form`: a control moved sends the parameter by its
/// id, and is remembered as the last touched (for a macro's "assign").
#[component]
fn BlockFace(
    #[props(default)] floating: bool,
    tapped: bool,
    whose: ChainOwner,
    layer: String,
    block: BlockView,
    registry: Registry,
    form: FormFactor,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    let taps = try_use_context::<LiveTaps>();
    let own_feeds = try_use_context::<ReadFeeds>();
    let holding = try_use_context::<Holding>();
    let named = try_use_context::<TrackNames>();
    let on_hold = use_callback(move |holds: bool| {
        if let Some(Holding(hold)) = holding {
            hold.call(holds);
        }
    });
    use_context_provider(|| face::hardware::Hold(on_hold));
    let selected = (form == FormFactor::Panel && matches!(block.processor.as_str(), "fts:comp" | "fts:de-esser")).then(|| block.id.clone());
    let meters = use_memo(use_reactive!(|selected| {
        let id = selected.as_ref()?;
        let live = taps?;
        live.0
            .read()
            .compressors
            .iter()
            .find(|(slot, _)| slot == id)
            .map(|(_, data)| data.clone())
    }));
    let show_spectrum = form == FormFactor::Panel && matches!(block.processor.as_str(), "fts:de-esser" | "fts:bass-channel");
    let spectrum = use_memo(use_reactive!(|show_spectrum| {
        taps.filter(|_| show_spectrum)
            .map(|live| live.0.read().spectrum.clone())
            .unwrap_or_default()
    }));
    let bass = (form == FormFactor::Panel && block.processor == "fts:bass-channel").then(|| block.id.clone());
    let readings = use_memo(use_reactive!(|bass| {
        let read = own_feeds?;
        let id = bass.as_ref()?;
        let _ = read.beat.read();
        read.of
            .call(id.clone())?
            .into_iter()
            .find(|(name, _)| name == "bass")?
            .1
            .try_into()
            .ok()
    }));
    let (save_layer, save_block) = (layer.clone(), block.id.clone());
    let save = use_callback(move |name: String| {
        // Disk presets survive restarts. A process-local counter alone
        // would reuse the first id after reopening the same project.
        #[cfg(not(target_arch = "wasm32"))]
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        #[cfg(target_arch = "wasm32")]
        let stamp = 0;
        execute.call(edit::save_preset(
            whose,
            PresetLevel::Block {
                layer: save_layer.clone(),
                block: save_block.clone(),
            },
            &format!("bass-{}-{stamp}-{}", save_block, fresh()),
            &name,
        ))
    });
    use_context_provider(|| bass_channel_view::Save(save));
    use_context_provider(|| bass_channel_view::Hand(on_hold));
    use_context_provider(|| bass_channel_view::Live(spectrum.into(), readings.into()));
    use_context_provider(|| deesser_view::Live {
        meters: meters.into(),
        spectrum: spectrum.into(),
    });
    use_context_provider(|| dynamics_view::pro_c_panel::LiveMeters(meters.into()));
    use_context_provider(|| gate_face::Tap(tapped.then_some(block.index as usize)));
    let (change_layer, change_id, bypass_layer, bypass_id) = (layer.clone(), block.id.clone(), layer.clone(), block.id.clone());
    let parameters = block.parameters.clone();
    let on_change = use_callback(move |(parameter, value): (ParameterId, f64)| {
        let range = parameters
            .iter()
            .find(|each| each.id == parameter)
            .map_or((0.0, 1.0), |each| (each.min, each.max));
        focus.with_mut(|focus| focus.touched = Some((change_layer.clone(), change_id.clone(), parameter.clone(), range.0, range.1)));
        let _ = execute.call(edit::set_parameter(whose, &change_layer, &change_id, &parameter, value));
    });
    let slot = block.id.clone();
    let panel_layer = layer.clone();
    let apply = use_callback(move |(changes, state)| {
        let _ = execute.call(edit::panel(whose, &panel_layer, &slot, changes, state));
    });
    let on_bypass = use_callback(move |bypass: bool| {
        let _ = execute.call(edit::bypass_block(whose, &bypass_layer, &bypass_id, bypass));
    });
    let (fed, processor, at) = (block.id.clone(), block.processor.clone(), block.index as usize);
    let live = use_callback(move |()| {
        let readings = meters.read();
        let mut feeds = readings.as_ref().map(panel_feeds).unwrap_or_default();
        if processor == "fts:de-esser"
            && let Some(readings) = readings.as_ref()
        {
            feeds.push(("spectrum".into(), readings.spectrum_db.iter().copied().map(f64::from).collect()));
        }
        if let Some(read) = own_feeds {
            for (name, values) in read.now(&fed) {
                // The compressor's own readings say its levels already.
                if !feeds.iter().any(|(fed, _)| *fed == name) {
                    feeds.push((name, values));
                }
            }
        }
        // The chain's taps either side of the block: its levels in and out,
        // for any effect (the compressor's own readings say them already).
        if !feeds.iter().any(|(name, _)| name == "input")
            && let Some(live) = taps
        {
            let live = live.0.read();
            if let (Some(into), Some(out)) = (live.levels.get(at), live.levels.get(at + 1)) {
                feeds.push(("input".into(), vec![f64::from(*into); 2]));
                feeds.push(("output".into(), vec![f64::from(*out); 2]));
            }
        }
        feeds
    });
    // A built-in effect with a Pro in the faces library: its panel is the
    // Pro or the face the block chose, drawn by frame.
    let faces = try_use_context::<effect_panel::window::Faces>();
    let own = try_use_context::<OwnControls>().map_or(&[][..], |own| own.0);
    let effect = block.processor.strip_prefix("fts:").filter(|effect| !own.contains(effect));
    let effect = effect.map(str::to_string);
    // Drawn again once the library is read: the first panel starts that.
    let _ = faces.as_ref().map(|faces| *faces.generation.read());
    if form == FormFactor::Panel
        && let Some((faces, effect)) = faces.as_ref().zip(effect.as_ref())
    {
        faces.library.want(effect);
    }
    let packaged = form == FormFactor::Panel
        && faces
            .as_ref()
            .zip(effect.as_ref())
            .is_some_and(|(faces, effect)| faces.library.read().is_ok_and(|l| l.pro(effect).is_some()));
    if packaged && let Some(effect) = effect {
        let held = panel_held(&block);
        let tracks = named.map_or_else(|| vec![layer.clone()], |named| named.0.read().clone());
        let (layer, id) = (layer.clone(), block.id.clone());
        let on_change = move |changes: Vec<effect_panel::Change>| send_panel_changes(execute, whose, &layer, &id, changes);
        return rsx! {
            div { style: if floating { "width:100%; height:100%; min-width:0; min-height:0;" } else { "width:900px; max-width:100%; height:620px;" },
                effect_panel::window::EffectPanel { slot:block.id.clone(),effect, held, face: block.view.clone(), live, files: effect_face::Files { asset: block.asset.clone(), state: block.state.clone() }, words: block.texts.clone(), tracks, on_change, on_hold }
            }
        };
    }
    // Not the generic panel for a moment, then the effect's own.
    if form == FormFactor::Panel && faces.zip(effect).is_some_and(|(faces, effect)| faces.library.is_loading(&effect)) {
        return rsx! { div { "data-panel-loading": "", style: "width:100%; height:100%; background:#121419;" } };
    }
    rsx! {
        ProcessorFace {
            registry,
            processor: block.processor.clone(),
            face: FaceProps {
                session:Some(face::PanelSession{slot:block.id.clone(),state:block.state.clone(),apply}),
                processor: String::new(),
                parameters: block.parameters.clone(),
                values: block.values.clone(),
                form,
                name: block.name.clone(),
                bypassed: block.bypass,
                on_change,
                on_bypass: Some(on_bypass),
            },
        }
    }
}

/// A panel's changes, run: a refusal is said on the window's line.
pub(crate) fn send_panel_changes(
    execute: Callback<SignalEdit, Result<(), String>>,
    whose: ChainOwner,
    layer: &str,
    id: &str,
    changes: Vec<effect_panel::Change>,
) {
    if let Some(edit) = panel_edit(whose, layer, id, changes) {
        let _ = execute.call(edit); // A refusal is said on the window's line.
    }
}

/// One gesture's changes as one edit, so one undo takes all of it back: a
/// view chosen with the algorithm it shows is the two together. `None` when
/// nothing changed the block.
fn panel_edit(whose: ChainOwner, layer: &str, id: &str, changes: Vec<effect_panel::Change>) -> Option<SignalEdit> {
    let mut writes = Vec::new();
    let mut edits = Vec::new();
    for change in changes {
        edits.push(match change {
            effect_panel::Change::Parameter { id: parameter, value } => {
                writes.push((ParameterId::name(parameter), value));
                continue;
            }
            effect_panel::Change::Bypass(bypass) => edit::bypass_block(whose, layer, id, bypass),
            effect_panel::Change::Face(face) => edit::set_face(whose, layer, id, face),
            effect_panel::Change::Asset(path) => edit::set_asset(whose, layer, id, path),
            effect_panel::Change::State(state) => edit::set_state(whose, layer, id, state),
            effect_panel::Change::Word { key, text } => edit::set_text(whose, layer, id, key, text),
            // The panel's own questions, and the window's: they change no block.
            effect_panel::Change::Pick(_) | effect_panel::Change::Ask(_) | effect_panel::Change::Regions(_) => continue,
        });
    }
    if !writes.is_empty() {
        edits.push(edit::panel(whose, layer, id, writes, None));
    }
    if edits.len() < 2 {
        return edits.pop();
    }
    let actions = edits
        .into_iter()
        .flat_map(|edit| match edit {
            SignalEdit::Effects(action) => vec![action],
            SignalEdit::Together(actions) => actions,
            SignalEdit::Presets(_) | SignalEdit::Plugin(_) => unreachable!("a panel's changes are all edits of its block"),
        })
        .collect();
    Some(SignalEdit::Together(actions))
}

/// A block's values as a panel reads them: by parameter id, its on/off too.
pub(crate) fn panel_held(block: &BlockView) -> effect_face::Held {
    let mut held: effect_face::Held = block
        .parameters
        .iter()
        .zip(&block.values)
        .filter_map(|(parameter, value)| match &parameter.id {
            ParameterId::Name(name) => Some((name.clone(), *value)),
            ParameterId::Number(_) => None,
        })
        .collect();
    held.insert(effect_face::BYPASS.into(), if block.bypass { 0.0 } else { 1.0 });
    held
}

/// The compressor's live readings as the panel's feeds.
fn panel_feeds(readings: &comp::MeterReadings) -> Vec<(String, Vec<f64>)> {
    let pair = |v: [f32; 2]| vec![f64::from(v[0]), f64::from(v[1])];
    vec![
        ("input".into(), pair(readings.input_peak_db)),
        ("output".into(), pair(readings.output_peak_db)),
        ("gain_reduction".into(), vec![-f64::from(readings.gr_db.max(0.0))]),
        (
            "input_history".into(),
            readings.history.iter().map(|p| f64::from(p.input_db)).collect(),
        ),
        (
            "output_history".into(),
            readings.history.iter().map(|p| f64::from(p.output_db)).collect(),
        ),
        (
            "gain_reduction_history".into(),
            readings.history.iter().map(|p| -f64::from(p.gr_db.max(0.0))).collect(),
        ),
    ]
}

#[component]
fn Browser(catalog: Catalog, on_pick: EventHandler<String>) -> Element {
    let chip = "padding:1px 6px; border:1px solid #3a3a42; border-radius:9px; font-size:11px;";
    rsx! {
        div { "data-browser": "", style: "display:flex; flex-direction:column; gap:4px; border:1px solid #333; border-radius:6px; padding:6px;",
            div { style: "color:#888;", "Built in" }
            div { style: "display:flex; flex-wrap:wrap; gap:3px;",
                for processor in catalog.built_in().cloned().collect::<Vec<_>>() {
                    button { key: "{processor.id}", "data-pick": "{processor.id}", style: "{chip}", onclick: move |_| on_pick.call(processor.id.clone()), "+ {processor.name}" }
                }
            }
            div { style: "color:#888; margin-top:4px;", "Hosted" }
            div { style: "display:flex; flex-wrap:wrap; gap:3px;",
                for processor in catalog.hosted().cloned().collect::<Vec<_>>() {
                    button { "data-pick": "{processor.id}", style: "{chip}", onclick: move |_| on_pick.call(processor.id.clone()), "+ {processor.name}" }
                }
            }
        }
    }
}

#[component]
fn PresetList(
    presets: Vec<PresetEntry>,
    whose: ChainOwner,
    focus: Signal<Focus>,
    execute: Callback<SignalEdit, Result<(), String>>,
) -> Element {
    rsx! {
        div { "data-presets": "", style: "display:flex; flex-direction:column; gap:2px; border:1px solid #333; border-radius:6px; padding:6px;",
            div { style: "color:#888;", "Presets" }
            if presets.is_empty() { div { style: "color:#666;", "None saved yet" } }
            for preset in presets {
                button { key: "{preset.id}", "data-load-preset": "{preset.id}", "data-preset-named": "{preset.name}",
                    onclick: move |_| {
                        let focused = focus.peek().clone();
                        let level = match (preset.level, focused.block, focused.layer) {
                            ("block", Some((layer, block)), _) => Some(PresetLevel::Block { layer, block }),
                            ("layer", _, Some(layer)) => Some(PresetLevel::Layer { layer }),
                            ("chain", _, _) => Some(PresetLevel::Chain),
                            _ => None,
                        };
                        if let Some(level) = level {
                            let _ = execute.call(edit::load_preset(whose, level, &preset.id));
                        }
                    },
                    "{preset.name} ({preset.level})"
                }
            }
        }
    }
}

/// Every view in this crate counts its renders through `face::Renders`;
/// a host reads them from there. (Re-exported nowhere: layout's rule.)
pub type FaceRenders = Rc<face::Renders>;

#[cfg(test)]
mod tests;
