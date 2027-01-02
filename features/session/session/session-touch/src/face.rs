//! An effect of the song in its own look (`effect_panel::phone`), found by
//! its block: over [`Touch`], so its edits, the drag they are one step of
//! and what it measures are the page's.

use dioxus::prelude::*;
use effect_chains::{BlockId, Owner};
use effect_face::{BYPASS, Files, Held};
use effect_panel::Change;
use effect_panel::phone::{PhoneFace, PhonePicture};
use effect_panel::window::Faces;
use mixer_view_model::inserts;
use parameters::ParameterId;
use project::ProjectAction;
use signal::{AssetRef, ChainAction};

use crate::Touch;
use crate::effect::Shown;

/// The effect's name in the faces library: ours, without the maker.
fn ours(processor: &str) -> Option<String> {
    processor.strip_prefix("fts:").map(str::to_owned)
}

/// What block `id`'s effect has here to be drawn with: `Some(true)` a face
/// of its own, `None` while that is read.
pub(crate) fn use_has_face(shown: Option<&Shown>) -> Option<bool> {
    has_face(try_use_context().as_ref(), shown)
}

/// [`use_has_face`] of `faces`, this window's: for a callback, where no hook runs.
pub(crate) fn has_face(faces: Option<&Faces>, shown: Option<&Shown>) -> Option<bool> {
    let effect = shown.and_then(|shown| ours(&shown.block.kind.processor().to_string()));
    let has = effect_panel::phone::has_in(faces, effect.as_deref().unwrap_or_default());
    if effect.is_some() { has } else { Some(false) }
}

impl Shown {
    /// Everything the block holds, as a face reads it.
    pub(crate) fn held(&self) -> Held {
        let mut held: Held = self.block.params.iter().map(|(key, value)| (key.clone(), *value)).collect();
        for parameter in &self.parameters {
            if let ParameterId::Name(name) = &parameter.id {
                held.insert(name.clone(), self.value(name, parameter.default));
            }
        }
        held.insert(BYPASS.into(), if self.block.bypass { 0.0 } else { 1.0 });
        held
    }

    fn files(&self) -> Files {
        Files {
            asset: self.block.asset.as_ref().map(|asset| asset.path.clone()),
            state: self.block.state.clone(),
        }
    }

    /// What a hand on its face changes of the block: what it turned
    /// together, and each other thing.
    fn changed(&self, changes: Vec<Change>) -> Vec<ProjectAction> {
        let (layer, block) = (self.layer.clone(), self.block.id.clone());
        let mut turned = Vec::new();
        let mut actions = Vec::new();
        for change in changes {
            let (layer, block) = (layer.clone(), block.clone());
            actions.push(match change {
                Change::Parameter { id, value } => {
                    turned.push((id, value));
                    continue;
                }
                Change::Bypass(bypass) => ChainAction::BypassBlock { layer, block, bypass },
                Change::Face(face) => ChainAction::SetBlockFace { layer, block, face },
                Change::Asset(path) => ChainAction::SetBlockAsset {
                    layer,
                    block,
                    asset: path.map(AssetRef::path),
                },
                Change::State(state) => ChainAction::SetBlockState { layer, block, state },
                Change::Word { key, text } => ChainAction::SetBlockText { layer, block, key, text },
                // The page's own questions.
                Change::Pick(_) | Change::Ask(_) | Change::Regions(_) => continue,
            });
        }
        if !turned.is_empty() {
            actions.push(ChainAction::EditBlock {
                layer,
                block,
                changes: turned,
                editor: None,
            });
        }
        actions.into_iter().map(|action| self.act(action)).collect()
    }
}

/// An effect's block, looked up in the song each time that changes, and
/// what a hand on it does.
#[derive(Clone, Copy)]
struct Wired {
    shown: Memo<Option<Shown>>,
    live: Callback<(), effect_panel::window::Feeds>,
    on_change: Callback<Vec<Change>>,
    on_hold: Callback<bool>,
}

fn use_block(id: BlockId) -> Wired {
    let touch = use_context::<Touch>();
    let shown = use_memo(use_reactive!(|id| Shown::of(&touch.project.read(), id, touch.effects.parameters)));
    let in_view = try_use_context::<crate::stack::InView>();
    let live = use_callback(move |()| {
        if in_view.is_some_and(|seen| !(seen.0)()) {
            return Vec::new();
        }
        let Some(live) = touch.live else { return Vec::new() };
        live.beat.read();
        live.of.call(id).unwrap_or_default()
    });
    let on_change = use_callback(move |changes: Vec<Change>| {
        let actions = shown.peek().as_ref().map(|shown| shown.changed(changes)).unwrap_or_default();
        // More than one is one step back all the same.
        let several = actions.len() > 1;
        if several {
            touch.held.call(true);
        }
        for action in actions {
            touch.run.call(action.into());
        }
        if several {
            touch.held.call(false);
        }
    });
    Wired {
        shown,
        live,
        on_change,
        on_hold: use_callback(move |on: bool| touch.held.call(on)),
    }
}

/// All of block `id`'s effect, filling its box. `before` stands first in its
/// header (a way back), and `on_macros` gives it a way to the macros.
#[component]
pub fn BlockFace(id: BlockId, #[props(default)] before: Option<Element>, on_macros: Option<Callback<()>>) -> Element {
    let touch = use_context::<Touch>();
    let Wired {
        shown,
        live,
        on_change,
        on_hold,
    } = use_block(id);
    let named = use_memo(use_reactive!(|id| {
        let project = touch.project.read();
        let (owner, _, block) = project.effects.block(id.0)?;
        let track = match owner {
            Owner::Track(track) | Owner::Input(track) => project.tracks.get(track)?.name.clone(),
            Owner::Master => "Master".to_owned(),
            _ => String::new(),
        };
        Some((inserts::block_name(block), track))
    }));
    let Some((shown, (name, track))) = shown().zip(named()) else {
        return rsx! {};
    };
    let Some(effect) = ours(&shown.block.kind.processor().to_string()) else {
        return rsx! {};
    };
    rsx! {
        PhoneFace { effect, name, track, before, held: shown.held(), files: shown.files(), live, on_change, on_hold, on_macros }
    }
}

/// The live picture of block `id`'s effect alone, to play with a finger, as
/// wide as its box and 0.56 to 0.63 as high. `only`: the band it is about,
/// from 1. `on_press`: a press without a slide. `on_take`: a finger took hold
/// of these parameters of the block.
#[component]
pub fn BlockPicture(
    #[props(default)] fill_graph: bool,
    id: BlockId,
    only: Option<u32>,
    on_press: Option<Callback<()>>,
    on_take: Option<Callback<(BlockId, Vec<String>)>>,
) -> Element {
    let Wired {
        shown,
        live,
        on_change,
        on_hold,
    } = use_block(id);
    let took = use_callback(move |of: Vec<String>| {
        if let Some(on_take) = on_take {
            on_take.call((id, of));
        }
    });
    let Some(shown) = shown() else {
        return rsx! {};
    };
    let Some(effect) = ours(&shown.block.kind.processor().to_string()) else {
        return rsx! {};
    };
    rsx! {
        PhonePicture {
            fill_graph,
            effect,
            held: shown.held(),
            files: shown.files(),
            live,
            only,
            on_change,
            on_hold,
            on_press,
            on_take: on_take.map(|_| took),
        }
    }
}

/// The same strip face the console embeds. Its package selects the compact drawing.
#[component]
pub(crate) fn StripPicture(id: BlockId, mut selected: Signal<Option<BlockId>>) -> Element {
    let Wired {
        shown,
        live,
        on_change,
        on_hold,
    } = use_block(id);
    let Some(shown) = shown() else { return rsx! {} };
    let Some(effect) = ours(&shown.block.kind.processor().to_string()) else {
        return rsx! {};
    };
    rsx! {
        effect_panel::window::EffectView { fill_graph:true, effect,held:shown.held(),live,on_change,
            on_hold:move |held| {
                if held {selected.set(Some(id));}
                on_hold.call(held);
            }
        }
    }
}
