//! What can be done to a whole module of the grid: turned off or on, copied
//! to another patch, and its presets. Its menu, by a right-click or a long
//! press on its name.

use dioxus::prelude::*;
use signal::Block;
use signal_performance::layout::Module;
use signal_widgets::PopupHost;

use super::build::{ModulePick, module_items, module_picked, module_presets};
use super::menu::{Item, Picked, open_menu};
use crate::adapter::Rig;

const PLAYS: &str = "plays";
const COPY: &str = "copy_module";
const PASTE: &str = "paste_module";

/// The module last copied, for any rig open: its name and its blocks.
static COPIED: GlobalSignal<Option<(String, Vec<Block>)>> = Signal::global(|| None);

/// Blocks `ids` of the playing patch.
fn blocks(rig: &Rig, ids: &[String]) -> Vec<Block> {
    rig.profile
        .peek()
        .blocks()
        .into_iter()
        .filter(|block| ids.contains(&block.id))
        .collect()
}

/// The menu of module `name`, which `blocks` are in now; `copied`: what
/// Paste would lay on the patch.
fn items(name: &str, blocks: &[Block], copied: Option<&str>) -> Vec<Item> {
    let empty = blocks.is_empty().then(|| "Nothing in it".to_owned());
    vec![
        Item::head(name.to_owned()),
        Item::run(PLAYS, "On")
            .checked(blocks.iter().any(|block| !block.bypass))
            .unless(empty.clone()),
        Item::Sep,
        Item::run(COPY, "Copy").unless(empty),
        Item::run(PASTE, "Paste")
            .detail(copied.unwrap_or_default())
            .unless(copied.is_none().then(|| "No module copied".to_owned())),
    ]
}

/// The menu of module `name`, whose blocks are `ids`, at `(x, y)` of the
/// window. `module`: as the profile lays it out, for its presets.
pub(super) fn open(rig: &Rig, host: Option<PopupHost>, name: &str, ids: Vec<String>, module: Option<Module>, (x, y): (f64, f64)) {
    let mut all = items(name, &blocks(rig, &ids), COPIED.peek().as_ref().map(|(name, _)| name.as_str()));
    if let Some(module) = &module {
        let playing = rig.modules_applied.peek().get(&module.name).cloned();
        all.push(Item::Sep);
        // Its own heading is there already.
        all.extend(
            module_items(&module.name, &module_presets(rig, &module.name), playing.as_deref())
                .into_iter()
                .skip(1),
        );
    }
    let (rig, name) = (rig.clone(), name.to_owned());
    let on_pick = EventHandler::new(move |picked: Picked| {
        let now = blocks(&rig, &ids);
        match picked.id.as_str() {
            PLAYS => rig.bypass_all(&ids, now.iter().any(|block| !block.bypass)),
            COPY => {
                *COPIED.write() = Some((name.clone(), now));
                rig.say(format!("Copied {name}"));
            }
            PASTE => {
                let copied = COPIED.peek().clone();
                if let Some((_, blocks)) = copied {
                    rig.lay_blocks(blocks);
                }
            }
            _ => {
                if let Some(module) = &module {
                    run(&rig, module, &picked);
                }
            }
        }
    });
    open_menu(host, x, y, all, on_pick);
}

/// A pick among module `module`'s presets.
pub(super) fn run(rig: &Rig, module: &Module, picked: &Picked) {
    match module_picked(picked) {
        Some(ModulePick::Load { folder, name }) => rig.apply_module_preset(&folder, &name),
        Some(ModulePick::Save(name)) => rig.save_module_preset(module, &name),
        Some(ModulePick::Rename { from, to }) => rig.rename_module_preset(&module.name, &from, &to),
        Some(ModulePick::Delete(name)) => rig.delete_module_preset(&module.name, &name),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_is_on_while_any_of_it_plays_and_empty_has_nothing_to_copy() {
        let mut delay = Block::signal("delay", "delay");
        delay.bypass = true;
        let on = |blocks: &[Block]| items("Time", blocks, None).into_iter().nth(1).expect("On");
        let expected = |checked: bool| Item::run(PLAYS, "On").checked(checked).unless(None);
        assert_eq!(on(&[delay.clone()]), expected(false));
        assert_eq!(on(&[delay.clone(), Block::signal("verb", "reverb")]), expected(true));
        assert!(items("Time", &[], None).contains(&Item::run(COPY, "Copy").unless(Some("Nothing in it".into()))));
        assert!(items("Time", &[delay], Some("Drive")).contains(&Item::run(PASTE, "Paste").detail("Drive").unless(None)));
    }
}
