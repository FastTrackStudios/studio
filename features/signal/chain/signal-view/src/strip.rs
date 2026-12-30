//! The same chain in a mixer strip: each FX slot's embedded face is its
//! block's face from the same registry, its moves the same `effects.*`
//! actions: in the strip form (`FormFactor::Lane`) where the slot is wide
//! enough, else as a grid block (its name, its lamp, its first two knobs:
//! what a narrow strip has room for).
//!
//! The mixer's FX stack draws a slot's embedded GUI through its registry of
//! providers (`mixer_view::controls::EmbeddedFxGuis`, keyed by a fragment
//! of the processor id): [`register_strip_faces`] registers [`strip_face`]
//! for Signal's own processors (`fts:`) and hosted ones (`clap:`, `vst3:`).
//! The face finds its chain, registry, catalog and `execute` in a
//! [`StripFaces`] context the host provides.

use dioxus::prelude::*;
use effect_chains::EffectChains;
use face::{FaceProps, ProcessorFace, Registry};
use face_form::FormFactor;
use mixer_view::controls::{EmbeddedFx, EmbeddedFxGuis};
use signal_view_model::{Catalog, SignalEdit, chain_view, edit};

/// What a strip's faces need: the project's chains, the registry, the
/// catalog, and where an edit goes.
#[derive(Clone)]
pub struct StripFaces {
    pub chains: ReadSignal<EffectChains>,
    pub registry: Registry,
    pub catalog: Catalog,
    pub execute: Callback<SignalEdit, Result<(), String>>,
}

/// The narrowest slot the strip form is drawn in, pixels; narrower, a block.
pub const LANE_WIDTH: f32 = 240.0;

/// The form a slot `width` pixels wide draws its face in.
pub fn strip_form(width: f32) -> FormFactor {
    if width >= LANE_WIDTH { FormFactor::Lane } else { FormFactor::Block }
}

/// Register the strip face with the mixer's embedded-GUI registry.
pub fn register_strip_faces(guis: &mut EmbeddedFxGuis) {
    for key in ["fts:", "clap:", "vst3:"] {
        guis.register(key, strip_face);
    }
}

/// A slot's block in the strip form, from [`StripFaces`]; nothing without one.
pub fn strip_face(fx: EmbeddedFx) -> Element {
    rsx! { StripFace { fx } }
}

#[component]
fn StripFace(fx: EmbeddedFx) -> Element {
    let Some(faces) = try_use_context::<StripFaces>() else {
        return rsx! {};
    };
    let chains = faces.chains.read().clone();
    let Some((owner, layer, _)) = chains.block(fx.fx.slot.0) else {
        return rsx! {};
    };
    let layer = layer.to_owned();
    let registry = faces.registry.clone();
    let own_face =
        move |processor: &str, name: &str, form: FormFactor| matches!(registry.face_for(processor, name, form), face::Resolved::Own(_));
    let form = strip_form(fx.width);
    let view = chain_view(
        chains.chain(owner).expect("its owner's chain"),
        owner,
        &own_face,
        &faces.catalog,
        form,
    );
    let Some(block) = view.block(&layer, &fx.fx.guid).cloned() else {
        return rsx! {};
    };
    let execute = faces.execute;
    let holding = try_use_context::<crate::Holding>();
    let on_hold = use_callback(move |holds: bool| {
        if let Some(crate::Holding(hold)) = holding {
            hold.call(holds);
        }
    });
    let (change_layer, change_id, bypass_layer, bypass_id) = (layer.clone(), block.id.clone(), layer.clone(), block.id.clone());
    let on_change = use_callback(move |(parameter, value)| {
        let _ = execute.call(edit::set_parameter(owner, &change_layer, &change_id, &parameter, value));
    });
    let slot = block.id.clone();
    let change_layer_for_panel = layer.clone();
    let apply = use_callback(move |(changes, state)| {
        let _ = execute.call(edit::panel(owner, &layer, &slot, changes, state));
    });
    let on_bypass = use_callback(move |bypass: bool| {
        let _ = execute.call(edit::bypass_block(owner, &bypass_layer, &bypass_id, bypass));
    });
    // Its small picture shows what it does as it plays.
    let (own_feeds, fed) = (try_use_context::<crate::ReadFeeds>(), block.id.clone());
    let live = use_callback(move |()| own_feeds.map(|read| read.now(&fed)).unwrap_or_default());
    // A built-in effect with a Pro: the strip names the view and the
    // algorithm it runs, and a wide slot on a face draws the face itself.
    let looks = effect_panel::window::use_looks();
    let packaged = try_use_context::<effect_panel::window::Faces>().and_then(|faces| {
        let effect = block.processor.strip_prefix("fts:")?.to_string();
        let _ = faces.generation.read();
        faces.library.want(&effect);
        let library = faces.library.read().ok()?;
        let shown = looks.shown(&library, &effect, block.view.as_deref())?;
        let is_face = shown.face.kind() == effect_face::PackageKind::Face;
        let small = shown.sizes.iter().any(|(place, _)| *place == effect_face::Place::Strip);
        drop(library);
        Some((effect, is_face, small))
    });
    if let Some((effect, is_face, small)) = packaged {
        let held = crate::panel_held(&block);
        let (layer, id) = (change_layer_for_panel.clone(), block.id.clone());
        let on_panel = move |changes: Vec<effect_panel::Change>| crate::send_panel_changes(execute, owner, &layer, &id, changes);
        // Its own small picture, where it has one. On a face: the face, at
        // any width (the compact face would offer controls the algorithm
        // ignores). On a Pro: the compact face.
        let wide = is_face || small;
        return rsx! {
            div { "data-strip-face": "{block.id}", style: "width:{fx.width}px; height:{fx.height}px; display:flex; flex-direction:column; overflow:hidden;",
                if !small {
                    effect_panel::window::ViewLabel { effect: effect.clone(), held: held.clone(), face: block.view.clone() }
                }
                div { style: "flex:1; min-height:0; overflow:auto; display:flex; flex-direction:column;",
                    if wide {
                        effect_panel::window::EffectView { strip_controls:small && !is_face,slot:block.id.clone(),effect, held, face: block.view.clone(), live: small.then_some(live), on_change: on_panel, on_hold }
                    } else {
                        ProcessorFace {
                            registry: faces.registry.clone(),
                            processor: block.processor.clone(),
                            face: FaceProps {
                                session: Some(face::PanelSession { slot: block.id.clone(), state: block.state.clone(), apply }),
                                processor: block.processor.clone(),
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
            }
        };
    }
    rsx! {
        div { "data-strip-face": "{block.id}", style: "width:{fx.width}px; height:{fx.height}px; overflow:auto;",
            ProcessorFace {
                registry: faces.registry.clone(),
                processor: block.processor.clone(),
                face: FaceProps {
                session:Some(face::PanelSession{slot:block.id.clone(),state:block.state.clone(),apply}),
                    processor: block.processor.clone(),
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
}
