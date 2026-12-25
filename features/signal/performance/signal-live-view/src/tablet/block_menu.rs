//! What can be done to a block of the chain: copied, pasted after, doubled,
//! moved along the chain, deleted. One menu, from the block's name over its
//! controls; the same by keys ([`run`]).

use dioxus::prelude::*;
use signal::{Block, Chain};
use signal_performance::blocks::{BlockEdit, Variation, VariationEdit};
use signal_performance::{Patch, Profile};
use signal_widgets::PopupHost;

use super::menu::{Item, Picked, open_menu, open_menu_by};
use super::routing::drawn_in;
use super::tokens::*;
use crate::{adapter::Rig, rig};

const BYPASS: &str = "bypass";
const COPY: &str = "copy";
const CUT: &str = "cut";
const PASTE: &str = "paste";
const DOUBLE: &str = "double";
const EARLIER: &str = "earlier";
const LATER: &str = "later";
const DELETE: &str = "delete";
const REPLACE: &str = "replace";
const KEEP: &str = "keep";
/// Before a variation's name: set as it, and it forgotten.
const RECALL: &str = "recall/";
const FORGET: &str = "forget/";

/// The block last copied, for any rig open.
static COPIED: GlobalSignal<Option<Block>> = Signal::global(|| None);

/// What the keys and the menu do to the block picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Bypass,
    Copy,
    Cut,
    Paste,
    Double,
    Earlier,
    Later,
    Delete,
    Replace,
}

impl Act {
    fn named(id: &str) -> Option<Act> {
        Some(match id {
            BYPASS => Act::Bypass,
            COPY => Act::Copy,
            CUT => Act::Cut,
            PASTE => Act::Paste,
            DOUBLE => Act::Double,
            EARLIER => Act::Earlier,
            LATER => Act::Later,
            DELETE => Act::Delete,
            REPLACE => Act::Replace,
            _ => return None,
        })
    }
}

/// The blocks beside `id` in its lane: the one before it and the one after.
fn beside<'a>(chain: &'a Chain, id: &str) -> (Option<&'a Block>, Option<&'a Block>) {
    let Some((lane, at)) = chain
        .lanes
        .iter()
        .find_map(|lane| Some((lane, lane.blocks.iter().position(|block| block.id == id)?)))
    else {
        return (None, None);
    };
    (
        at.checked_sub(1).and_then(|before| lane.blocks.get(before)),
        lane.blocks.get(at + 1),
    )
}

/// `id` one place along its lane, `later` or earlier, into the module the
/// block it passes is drawn in; none at the lane's end.
fn moved(profile: &Profile, id: &str, later: bool) -> Option<BlockEdit> {
    let (before, after) = beside(&profile.playing_patch().chain, id);
    let passed = if later { after } else { before }?;
    Some(BlockEdit::Drop {
        block: id.to_owned(),
        onto: passed.id.clone(),
        module: drawn_in(profile, &passed.id),
    })
}

/// `copied` just after block `id`, drawn beside it.
fn pasted(profile: &Profile, id: &str, copied: Block) -> BlockEdit {
    BlockEdit::Add {
        block: Block {
            module: drawn_in(profile, id),
            ..copied
        },
        after: Some(id.to_owned()),
    }
}

/// `act` done to block `id` of the playing patch.
pub(super) fn run(rig: &Rig, id: &str, act: Act) {
    let profile = rig.profile.peek().clone();
    let block = id.to_owned();
    let lanes = &profile.playing_patch().chain.lanes;
    let found = lanes.iter().flat_map(|lane| &lane.blocks).find(|block| block.id == id).cloned();
    let copy = || {
        if let Some(found) = found.clone() {
            *COPIED.write() = Some(found);
        }
    };
    let edit = match act {
        Act::Bypass => return rig.set_bypass(id, None),
        Act::Replace => return rig.replace(id),
        Act::Copy => {
            copy();
            let name = found.as_ref().map(crate::rig::block_name).unwrap_or_default();
            return rig.say(format!("Copied {name}"));
        }
        Act::Cut => {
            copy();
            Some(BlockEdit::Delete { block })
        }
        Act::Paste => COPIED.peek().clone().map(|copied| pasted(&profile, id, copied)),
        Act::Double => found.map(|found| pasted(&profile, id, found)),
        Act::Earlier => moved(&profile, id, false),
        Act::Later => moved(&profile, id, true),
        Act::Delete => Some(BlockEdit::Delete { block }),
    };
    if let Some(edit) = edit {
        rig.edit_blocks(edit);
    }
}

/// The menu of block `block` in `patch`; `copied`: what Paste would add.
fn items(patch: &Patch, block: &Block, copied: Option<&Block>) -> Vec<Item> {
    let chain = &patch.chain;
    let (before, after) = beside(chain, &block.id);
    let none = |found: bool, why: &str| (!found).then(|| why.to_owned());
    let past = |beside: Option<&Block>| beside.map(rig::block_name).unwrap_or_default();
    let kept: Vec<&Variation> = patch.variations.iter().filter(|each| each.block.id == block.id).collect();
    let free = (1..)
        .map(|n| format!("Variation {n}"))
        .find(|name| kept.iter().all(|each| each.name != *name))
        .unwrap_or_default();
    let mut items = vec![
        Item::head(rig::block_name(block)),
        Item::run(BYPASS, "Bypass").checked(block.bypass),
        Item::run(REPLACE, "Replace"),
        Item::Sep,
    ];
    items.extend(
        kept.iter()
            .map(|each| Item::run(format!("{RECALL}{}", each.name), &each.name).checked(each.is(block))),
    );
    items.push(Item::name(KEEP, "Save variation", free, "Save", Vec::new()));
    items.extend(
        kept.iter()
            .filter(|each| each.is(block))
            .map(|each| Item::delete(format!("{FORGET}{}", each.name), format!("Delete {}", each.name))),
    );
    items.extend([
        Item::Sep,
        Item::run(COPY, "Copy"),
        Item::run(CUT, "Cut"),
        Item::run(PASTE, "Paste after")
            .detail(copied.map(rig::block_name).unwrap_or_default())
            .unless(none(copied.is_some(), "Nothing copied")),
        Item::run(DOUBLE, "Duplicate"),
        Item::Sep,
        Item::run(EARLIER, "Move earlier")
            .detail(past(before))
            .unless(none(before.is_some(), "First in the chain")),
        Item::run(LATER, "Move later")
            .detail(past(after))
            .unless(none(after.is_some(), "Last in the chain")),
        Item::Sep,
        Item::delete(DELETE, "Delete"),
    ]);
    items
}

/// The menu of block `id` of the playing patch, at `(x, y)` of the window.
pub(super) fn open(rig: &Rig, host: Option<PopupHost>, id: &str, x: f64, y: f64) {
    let patch = rig.profile.peek().playing_patch().clone();
    let Some(block) = patch.chain.lanes.iter().flat_map(|lane| &lane.blocks).find(|block| block.id == id) else {
        return;
    };
    open_menu(host, x, y, items(&patch, block, COPIED.peek().as_ref()), on_pick(rig, id));
}

fn on_pick(rig: &Rig, id: &str) -> EventHandler<Picked> {
    let (rig, id) = (rig.clone(), id.to_owned());
    EventHandler::new(move |picked: Picked| {
        if let Some(act) = Act::named(&picked.id) {
            return run(&rig, &id, act);
        }
        let block = id.clone();
        if picked.id == KEEP {
            rig.edit_variations(VariationEdit::Keep { block, name: picked.text });
        } else if let Some(name) = picked.id.strip_prefix(RECALL) {
            rig.edit_variations(VariationEdit::Recall {
                block,
                name: name.to_owned(),
            });
        } else if let Some(name) = picked.id.strip_prefix(FORGET) {
            rig.edit_variations(VariationEdit::Forget {
                block,
                name: name.to_owned(),
            });
        }
    })
}

/// Block `block`'s name over its controls, `words` of it: its menu.
#[component]
pub(super) fn BlockButton(block: Block, words: String) -> Element {
    let rig = use_context::<Rig>();
    let host = PopupHost::try_use();
    rsx! {
        button {
            "data-block-menu": "{block.id}",
            "aria-label": "{words} actions",
            style: "height: {HIT}px; min-width: 0; flex-shrink: 2; display: flex; align-items: center; gap: 8px; overflow: hidden; padding: 0 10px; border: none; border-radius: {R}; background: transparent; color: {INK_2}; font-family: {FONT}; font-size: 12px; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; white-space: nowrap; cursor: pointer;",
            onclick: move |e: MouseEvent| {
                e.stop_propagation();
                let (at, within) = (e.client_coordinates(), e.element_coordinates());
                let (left, top) = (at.x - within.x, at.y - within.y);
                let items = items(rig.profile.peek().playing_patch(), &block, COPIED.peek().as_ref());
                open_menu_by(host, left, top + f64::from(HIT) + 4.0, top, items, on_pick(&rig, &block.id));
            },
            "{words}"
            svg { width: "8", height: "5", view_box: "0 0 8 5", style: "display: block; flex-shrink: 0;",
                path { d: "M1 1l3 3 3-3", fill: "none", stroke: INK_3, stroke_width: "1.5", stroke_linecap: "round" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use signal_performance::blocks::edit_blocks;

    use super::*;

    fn chain() -> Chain {
        Chain::serial("Lead", ["drive", "amp", "verb"].map(|id| Block::signal(id, id)).into())
    }

    fn guitar() -> Profile {
        signal_performance::worship_guitar("/made/up/captures")
    }

    fn order(profile: &Profile) -> Vec<String> {
        profile.playing_patch().chain.lanes[0].blocks.iter().map(|b| b.id.clone()).collect()
    }

    fn done(mut profile: Profile, edit: BlockEdit) -> (Profile, String) {
        let patch = profile.playing_patch_mut().expect("a patch");
        let made = edit_blocks(&mut patch.chain, edit).expect("done").expect("a block");
        (profile, made)
    }

    /// Every block of a rig one place along: the sound's order changes, and
    /// it's drawn in the module of the block it passed, whichever that is.
    #[test]
    fn a_block_moves_one_place_and_is_drawn_where_it_went() {
        let profile = guitar();
        let ids = order(&profile);
        let mut crossed = 0;
        for later in [true, false] {
            for (at, id) in ids.iter().enumerate() {
                let passed = if later { at.checked_add(1) } else { at.checked_sub(1) }.and_then(|to| ids.get(to));
                let Some(edit) = moved(&profile, id, later) else {
                    assert_eq!(passed, None, "{id} is at the end");
                    continue;
                };
                let passed = passed.expect("one to pass");
                let (now, _) = done(profile.clone(), edit);
                let mut swapped = ids.clone();
                swapped.swap(at, ids.iter().position(|each| each == passed).expect("it"));
                assert_eq!(order(&now), swapped, "{id} past {passed}");
                let Some(there) = drawn_in(&profile, passed) else { continue };
                assert_eq!(drawn_in(&now, id).as_ref(), Some(&there), "{id} past {passed}");
                crossed += usize::from(drawn_in(&profile, id).as_ref() != Some(&there));
            }
        }
        assert!(crossed > 0, "some went over a module's edge");
        assert_eq!(moved(&profile, "gone", true), None);
    }

    #[test]
    fn a_block_pasted_or_doubled_is_drawn_beside_the_one_it_follows() {
        let profile = guitar();
        let blocks = profile.playing_patch().chain.lanes[0].blocks.clone();
        for after in &blocks {
            let Some(there) = drawn_in(&profile, &after.id) else { continue };
            for copied in &blocks {
                let (now, made) = done(profile.clone(), pasted(&profile, &after.id, copied.clone()));
                let ids = order(&now);
                let at = ids.iter().position(|id| *id == after.id).expect("it");
                assert_eq!(ids[at + 1], made);
                if drawn_in(&profile, &copied.id).is_some() {
                    assert_eq!(drawn_in(&now, &made).as_ref(), Some(&there), "{made} after {}", after.id);
                }
            }
        }
    }

    #[test]
    fn every_item_of_the_menu_does_something() {
        let chain = chain();
        let patch = Patch {
            id: signal_performance::PatchId("lead".into()),
            name: "Lead".into(),
            chain,
            variations: Vec::new(),
            modules: Vec::new(),
        };
        for item in items(&patch, &patch.chain.lanes[0].blocks[1], None) {
            if let Item::Run { id, .. } | Item::Delete { id, .. } = item {
                assert!(Act::named(&id).is_some(), "{id}");
            }
        }
    }
}
