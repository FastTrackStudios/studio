//! The rig's groups: the modules of its layout ([`Profile::layout`]),
//! made, named, put in order, filled and taken apart. A group is of the
//! whole rig, so each edit is one of every patch: the blocks in a group's
//! slots name it as their module, and its switch is that module's in each
//! patch. A block's own switch is never touched by its group's.

use alloc::{
    string::{String, ToString as _},
    vec::Vec,
};

use serde::{Deserialize, Serialize};
use signal::Layer;

use crate::{
    EditError, Profile, free_name,
    layout::{self, Module, Slot},
};

/// What slots are called together when they're in no group.
pub const UNGROUPED: &str = "Ungrouped";

/// A new group's colour.
const GREY: &str = "#6b7280";

/// A change to the rig's groups, each named by its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupEdit {
    /// A group with nothing in it, last; with `slot` of another group in it,
    /// just after that one.
    New {
        name: String,
        #[serde(default)]
        slot: Option<SlotAt>,
    },
    Rename {
        group: String,
        name: String,
    },
    /// The group to place `to` (0 first), the others keeping their order.
    Move {
        group: String,
        to: usize,
    },
    /// A slot, with what plays in it, last in `into`.
    MoveSlot {
        slot: SlotAt,
        into: String,
    },
    /// Every block of it switched off at once, or back as each was.
    Bypass {
        group: String,
        bypass: bool,
    },
    /// The group taken apart: its slots stay where they are, in none.
    Dissolve {
        group: String,
    },
}

/// A slot of the layout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotAt {
    pub group: String,
    pub slot: String,
}

impl Profile {
    /// The rig as it's laid out: its own layout, else the guitar's.
    #[must_use]
    pub fn groups(&self) -> Vec<Module> {
        if self.layout.is_empty() {
            layout::guitar()
        } else {
            self.layout.clone()
        }
    }

    /// Whether `group` is switched off, in the patches that have any of it.
    #[must_use]
    pub fn group_is_off(&self, group: &str) -> bool {
        let mut with = self.lanes().filter_map(|lane| lane.module(group)).peekable();
        with.peek().is_some() && with.all(|module| module.bypass)
    }

    fn lanes(&self) -> impl Iterator<Item = &Layer> {
        let patches = self.stacks.iter().flat_map(|stack| &stack.patches);
        patches.flat_map(|patch| &patch.chain.lanes)
    }

    fn lanes_mut(&mut self) -> impl Iterator<Item = &mut Layer> {
        let patches = self.stacks.iter_mut().flat_map(|stack| &mut stack.patches);
        patches.flat_map(|patch| &mut patch.chain.lanes)
    }

    /// [`GroupEdit`] done; the layout is the profile's own from then on.
    pub(crate) fn edit_groups(&mut self, edit: GroupEdit) -> Result<(), EditError> {
        let mut groups = self.groups();
        match edit {
            GroupEdit::New { name, slot } => {
                let name = free(&groups, &name, None)?;
                let mut made = Module {
                    name: name.clone(),
                    colour: GREY.into(),
                    bare: false,
                    slots: Vec::new(),
                };
                let mut at = groups.len();
                if let Some(slot) = slot {
                    let from = group_at(&groups, &slot.group)?;
                    let taken = take(&mut groups[from], &slot)?;
                    self.put_in(&taken, &name);
                    made.slots.push(taken);
                    at = from + 1;
                }
                groups.insert(at, made);
            }
            GroupEdit::Rename { group, name } => {
                let at = group_at(&groups, &group)?;
                let name = free(&groups, &name, Some(at))?;
                // Named, what was in no group is one.
                groups[at].bare &= group == name;
                for lane in self.lanes_mut() {
                    for module in lane.modules.iter_mut().filter(|module| module.id == group) {
                        module.id.clone_from(&name);
                        module.name.clone_from(&name);
                    }
                    for block in lane.blocks.iter_mut().filter(|block| block.module.as_ref() == Some(&group)) {
                        block.module = Some(name.clone());
                    }
                }
                groups[at].name = name;
            }
            GroupEdit::Move { group, to } => {
                let from = group_at(&groups, &group)?;
                let moved = groups.remove(from);
                groups.insert(to.min(groups.len()), moved);
            }
            GroupEdit::MoveSlot { slot, into } => {
                let (from, to) = (group_at(&groups, &slot.group)?, group_at(&groups, &into)?);
                let mut taken = take(&mut groups[from], &slot)?;
                self.put_in(&taken, &into);
                let names: Vec<&str> = groups[to].slots.iter().map(|slot| slot.name.as_str()).collect();
                taken.name = free_name(&taken.name, &names);
                groups[to].slots.push(taken);
            }
            GroupEdit::Bypass { group, bypass } => {
                let at = group_at(&groups, &group)?;
                for slot in groups[at].slots.clone() {
                    self.put_in(&slot, &group);
                }
                for module in self.lanes_mut().flat_map(|lane| &mut lane.modules) {
                    if module.id == group {
                        module.bypass = bypass;
                    }
                }
            }
            GroupEdit::Dissolve { group } => {
                let at = group_at(&groups, &group)?;
                for lane in self.lanes_mut() {
                    lane.modules.retain(|module| module.id != group);
                    for block in lane.blocks.iter_mut().filter(|block| block.module.as_ref() == Some(&group)) {
                        block.module = None;
                    }
                }
                groups[at].bare = true;
                groups[at].name = free(&groups, UNGROUPED, Some(at)).unwrap_or_else(|_| next_ungrouped(&groups));
            }
        }
        self.layout = groups;
        Ok(())
    }

    /// Every patch's blocks that `slot` holds, in module `group`: made in a
    /// patch that hasn't it yet, switched as it is in the others.
    fn put_in(&mut self, slot: &Slot, group: &str) {
        let off = self.group_is_off(group);
        for lane in self.lanes_mut() {
            let mut any = false;
            for block in lane.blocks.iter_mut().filter(|block| slot.blocks.contains(&block.id)) {
                block.module = Some(group.to_string());
                any = true;
            }
            if any && lane.module(group).is_none() {
                lane.modules.push(signal::Module {
                    id: group.to_string(),
                    name: group.to_string(),
                    bypass: off,
                });
            }
        }
    }
}

fn group_at(groups: &[Module], name: &str) -> Result<usize, EditError> {
    let at = groups.iter().position(|group| group.name == name);
    at.ok_or_else(|| EditError::NoGroup(name.to_string()))
}

/// `name` trimmed, not another group's (`except`: the one it's for).
fn free(groups: &[Module], name: &str, except: Option<usize>) -> Result<String, EditError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EditError::NoName);
    }
    let mut others = groups.iter().enumerate().filter(|(at, _)| Some(*at) != except);
    if others.any(|(_, group)| group.name.eq_ignore_ascii_case(name)) {
        return Err(EditError::Taken(name.to_string()));
    }
    Ok(name.to_string())
}

fn next_ungrouped(groups: &[Module]) -> String {
    let names: Vec<&str> = groups.iter().map(|group| group.name.as_str()).collect();
    free_name(UNGROUPED, &names)
}

fn take(group: &mut Module, slot: &SlotAt) -> Result<Slot, EditError> {
    let at = group.slots.iter().position(|each| each.name == slot.slot);
    let at = at.ok_or_else(|| EditError::NoSlot {
        group: slot.group.clone(),
        slot: slot.slot.clone(),
    })?;
    Ok(group.slots.remove(at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProfileEdit, worship_guitar};

    fn did(profile: &mut Profile, edit: GroupEdit) {
        profile.edit(ProfileEdit::Groups(edit)).expect("done");
    }

    fn at(group: &str, slot: &str) -> SlotAt {
        SlotAt {
            group: group.into(),
            slot: slot.into(),
        }
    }

    fn names(profile: &Profile) -> Vec<String> {
        profile.groups().into_iter().map(|group| group.name).collect()
    }

    /// Each block of every patch: its own switch, and whether it's heard.
    fn switches(profile: &Profile) -> Vec<(String, bool, bool)> {
        let chains = profile.stacks.iter().flat_map(|stack| &stack.patches).map(|patch| &patch.chain);
        chains
            .flat_map(|chain| chain.lanes.iter().map(move |lane| (chain, lane)))
            .flat_map(|(chain, lane)| {
                lane.blocks.iter().map(move |block| {
                    (
                        block.id.clone(),
                        block.bypass,
                        !block.bypass && !chain.is_block_kept_off(lane, block),
                    )
                })
            })
            .collect()
    }

    #[test]
    fn a_group_off_and_on_again_leaves_each_blocks_own_switch() {
        let mut rig = worship_guitar("");
        let before = switches(&rig);
        let time = GroupEdit::Bypass {
            group: "Time".into(),
            bypass: true,
        };
        did(&mut rig, time);
        assert!(rig.group_is_off("Time"));
        let off = switches(&rig);
        let of_time = |id: &str| ["delay", "delay2", "verb", "verb2"].contains(&id);
        assert!(off.iter().any(|(id, ..)| of_time(id)));
        for ((id, own, heard), (_, own_before, heard_before)) in off.iter().zip(&before) {
            assert_eq!(own, own_before, "{id}'s own switch");
            assert_eq!(*heard, *heard_before && !of_time(id), "{id}");
        }
        // Taken apart while off: each is as its own switch says.
        let mut apart = rig.clone();
        did(&mut apart, GroupEdit::Dissolve { group: "Time".into() });
        assert_eq!(switches(&apart), before);
        did(
            &mut rig,
            GroupEdit::Bypass {
                group: "Time".into(),
                bypass: false,
            },
        );
        assert_eq!(switches(&rig), before);
        assert!(!rig.group_is_off("Time"));
    }

    #[test]
    fn groups_are_made_named_ordered_and_filled_and_saved_with_the_profile() {
        let mut rig = worship_guitar("");
        let slot = Some(at("Time", "VERB 1"));
        did(
            &mut rig,
            GroupEdit::New {
                name: " Space ".into(),
                slot,
            },
        );
        let place = |rig: &Profile, name: &str| names(rig).iter().position(|each| each == name);
        assert_eq!(place(&rig, "Space"), place(&rig, "Time").map(|at| at + 1), "after the one it left");
        did(
            &mut rig,
            GroupEdit::MoveSlot {
                slot: at("Time", "VERB 2"),
                into: "Space".into(),
            },
        );
        did(
            &mut rig,
            GroupEdit::Rename {
                group: "Space".into(),
                name: "Room".into(),
            },
        );
        did(
            &mut rig,
            GroupEdit::Move {
                group: "Room".into(),
                to: 0,
            },
        );
        let room = &rig.groups()[0];
        assert_eq!(room.name, "Room");
        assert_eq!(
            room.slots.iter().map(|slot| slot.name.as_str()).collect::<Vec<_>>(),
            ["VERB 1", "VERB 2"]
        );
        for lane in rig.lanes() {
            for block in lane.blocks.iter().filter(|block| block.id == "verb") {
                assert_eq!(block.module.as_deref(), Some("Room"));
                assert!(lane.module("Room").is_some(), "the module it names is there");
            }
            assert!(lane.module("Space").is_none());
        }
        let text = serde_json::to_string(&rig).unwrap();
        let back: Profile = serde_json::from_str(&text).unwrap();
        // Not the whole of it: reading a block drops settings its kind no longer has.
        let grouped = |rig: &Profile| -> Vec<_> {
            let of = |lane: &Layer| {
                let blocks: Vec<_> = lane.blocks.iter().map(|block| (block.id.clone(), block.module.clone())).collect();
                (lane.modules.clone(), blocks)
            };
            rig.lanes().map(of).collect()
        };
        assert_eq!(back.layout, rig.layout);
        assert_eq!(grouped(&back), grouped(&rig));
    }

    #[test]
    fn a_name_taken_an_empty_one_and_a_group_that_isnt_there_are_refused() {
        let mut rig = worship_guitar("");
        let before = rig.clone();
        let mut refused = |edit| rig.edit(ProfileEdit::Groups(edit)).expect_err("refused");
        let named = |name: &str| GroupEdit::New {
            name: name.into(),
            slot: None,
        };
        assert_eq!(refused(named("drive")), EditError::Taken("drive".into()));
        assert_eq!(refused(named(" ")), EditError::NoName);
        assert_eq!(
            refused(GroupEdit::Dissolve { group: "Lead".into() }),
            EditError::NoGroup("Lead".into())
        );
        let nowhere = GroupEdit::MoveSlot {
            slot: at("Drive", "Fuzz"),
            into: "Amp".into(),
        };
        assert!(matches!(refused(nowhere), EditError::NoSlot { .. }));
        assert_eq!(rig, before);
    }

    #[test]
    fn two_groups_taken_apart_are_told_apart_and_one_is_a_group_again_once_its_named() {
        let mut rig = worship_guitar("");
        for group in ["Motion", "Modulation"] {
            did(&mut rig, GroupEdit::Dissolve { group: group.into() });
        }
        let loose: Vec<Module> = rig.groups().into_iter().filter(|group| group.name.starts_with(UNGROUPED)).collect();
        assert_eq!(
            loose.iter().map(|group| group.name.as_str()).collect::<Vec<_>>(),
            ["Ungrouped", "Ungrouped 2"]
        );
        assert!(loose.iter().all(|group| group.bare && !group.slots.is_empty()));
        did(
            &mut rig,
            GroupEdit::Rename {
                group: "Ungrouped".into(),
                name: "Swirl".into(),
            },
        );
        assert!(rig.groups().iter().any(|group| group.name == "Swirl" && !group.bare));
    }
}
