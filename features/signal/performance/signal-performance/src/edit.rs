//! Building a profile: the stacks layer, its patches and their blocks, one
//! [`ProfileEdit`] at a time, each with its rule ([`Profile::edit`]). An
//! edit that is refused leaves the profile as it was; one that's done
//! leaves it valid ([`Profile::validate`]): every stack has a patch, the
//! playing patch exists, no switch names a stack that's gone.
//!
//! Undo is the caller's: an edit is a whole new profile, so keeping the one
//! before is the undo.

use alloc::{format, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::blocks::{BlockEdit, BlockError, VariationEdit, edit_blocks, edit_variations};
use crate::groups::GroupEdit;
use crate::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch};

/// One change to a profile's stacks, patches and blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "edit")]
pub enum ProfileEdit {
    /// The profile's own name.
    RenameProfile {
        name: String,
    },
    /// A stack, last, with one patch: from `from` (an empty one by
    /// default), named as the stack when empty, else as it is.
    NewStack {
        name: String,
        colour: String,
        #[serde(default)]
        from: PatchFrom,
    },
    RenameStack {
        stack: StackId,
        name: String,
    },
    /// A copy of `stack`, every patch of it, named `name`, just after it.
    DuplicateStack {
        stack: StackId,
        name: String,
    },
    /// Refused for the last stack. Its switches go empty; the playing patch,
    /// if it was here, becomes the first stack's.
    DeleteStack {
        stack: StackId,
    },
    /// The stack to place `to` (0 first), the others keeping their order.
    MoveStack {
        stack: StackId,
        to: usize,
    },
    /// A patch, last in `stack`, from `from`.
    NewPatch {
        stack: StackId,
        name: String,
        from: PatchFrom,
    },
    RenamePatch {
        stack: StackId,
        patch: PatchId,
        name: String,
    },
    /// Refused for a stack's last patch.
    DeletePatch {
        stack: StackId,
        patch: PatchId,
    },
    /// The patch to place `to` in stack `into` (its own or another), moved
    /// or, when `copy`, copied (a copy into its own stack is a duplicate,
    /// named afresh).
    MovePatch {
        stack: StackId,
        patch: PatchId,
        into: StackId,
        to: usize,
        copy: bool,
    },
    /// The patch a stack plays when it's chosen.
    OpensOn {
        stack: StackId,
        patch: PatchId,
    },
    /// A change to the blocks of patch `patch` ([`BlockEdit`]).
    Blocks {
        stack: StackId,
        patch: PatchId,
        change: BlockEdit,
    },
    /// A change to what's kept of its blocks' settings ([`VariationEdit`]).
    Variations {
        stack: StackId,
        patch: PatchId,
        change: VariationEdit,
    },
    /// A change to the rig's groups ([`GroupEdit`]), in every patch.
    Groups(GroupEdit),
}

/// Where a new patch comes from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchFrom {
    /// Nothing in it: every module of the layout there, no blocks.
    #[default]
    Empty,
    /// A copy of a patch of this profile.
    Copy { stack: StackId, patch: PatchId },
    /// This one (a template's, another profile's), taken as it is.
    Given(Patch),
}

/// What an edit made: the stack and patch it's about, for the screen to
/// pick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edited {
    pub stack: Option<StackId>,
    pub patch: Option<PatchId>,
    /// The block, for an edit of blocks (none left: the patch is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
}

/// Why an edit was refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum EditError {
    #[error("no stack {0:?}")]
    NoStack(StackId),
    #[error("no patch {patch:?} in stack {stack:?}")]
    NoPatch { stack: StackId, patch: PatchId },
    #[error("a name can't be empty")]
    NoName,
    #[error("no group {0:?}")]
    NoGroup(String),
    #[error("no slot {slot:?} in group {group:?}")]
    NoSlot { group: String, slot: String },
    #[error("{0:?} is taken")]
    Taken(String),
    #[error("a profile keeps one stack at least")]
    LastStack,
    #[error("a stack keeps one patch at least")]
    LastPatch,
    #[error(transparent)]
    Block(#[from] BlockError),
}

impl Profile {
    /// Does `edit`; what it made.
    ///
    /// # Errors
    ///
    /// The edit's rule refuses it ([`EditError`]); the profile is unchanged.
    pub fn edit(&mut self, edit: ProfileEdit) -> Result<Edited, EditError> {
        let mut next = self.clone();
        let made = next.edit_in_place(edit)?;
        *self = next;
        Ok(made)
    }

    fn edit_in_place(&mut self, edit: ProfileEdit) -> Result<Edited, EditError> {
        match edit {
            ProfileEdit::RenameProfile { name } => {
                self.name = named(&name)?;
                Ok(Edited {
                    stack: None,
                    patch: None,
                    block: None,
                })
            }
            ProfileEdit::NewStack { name, colour, from } => self.new_stack(&name, colour, from),
            ProfileEdit::RenameStack { stack, name } => {
                let name = named(&name)?;
                let at = self.stack_at(&stack)?;
                if self.stacks.iter().enumerate().any(|(i, s)| i != at && same(&s.name, &name)) {
                    return Err(EditError::Taken(name));
                }
                self.stacks[at].name = name;
                Ok(about(stack, None))
            }
            ProfileEdit::DuplicateStack { stack, name } => self.duplicate_stack(&stack, &name),
            ProfileEdit::DeleteStack { stack } => self.delete_stack(&stack),
            ProfileEdit::MoveStack { stack, to } => {
                let at = self.stack_at(&stack)?;
                let moved = self.stacks.remove(at);
                self.stacks.insert(to.min(self.stacks.len()), moved);
                Ok(about(stack, None))
            }
            ProfileEdit::NewPatch { stack, name, from } => {
                let name = named(&name)?;
                let at = self.stack_at(&stack)?;
                let patch = match from {
                    PatchFrom::Empty => Patch {
                        id: PatchId(String::new()),
                        name: name.clone(),
                        chain: signal::Chain::serial(name.clone(), Vec::new()),
                        modules: Vec::new(),
                        variations: Vec::new(),
                    },
                    PatchFrom::Copy { stack: from, patch } => self.patch(&from, &patch)?.clone(),
                    PatchFrom::Given(patch) => patch,
                };
                let id = self.put_patch(at, patch, name, None)?;
                Ok(about(stack, Some(id)))
            }
            ProfileEdit::RenamePatch { stack, patch, name } => {
                let name = named(&name)?;
                let at = self.stack_at(&stack)?;
                let p = self.patch_at(at, &patch)?;
                if self.stacks[at]
                    .patches
                    .iter()
                    .enumerate()
                    .any(|(i, q)| i != p && same(&q.name, &name))
                {
                    return Err(EditError::Taken(name));
                }
                self.stacks[at].patches[p].name = name;
                Ok(about(stack, Some(patch)))
            }
            ProfileEdit::DeletePatch { stack, patch } => self.delete_patch(&stack, &patch),
            ProfileEdit::MovePatch {
                stack,
                patch,
                into,
                to,
                copy,
            } => self.move_patch(&stack, &patch, &into, to, copy),
            ProfileEdit::OpensOn { stack, patch } => {
                let at = self.stack_at(&stack)?;
                self.stacks[at].playing_patch = self.patch_at(at, &patch)?;
                Ok(about(stack, Some(patch)))
            }
            ProfileEdit::Groups(change) => {
                self.edit_groups(change)?;
                Ok(Edited {
                    stack: None,
                    patch: None,
                    block: None,
                })
            }
            ProfileEdit::Blocks { stack, patch, change } => {
                let at = self.stack_at(&stack)?;
                let p = self.patch_at(at, &patch)?;
                let here = &mut self.stacks[at].patches[p];
                let gone = if let BlockEdit::Delete { block } = &change {
                    Some(block.clone())
                } else {
                    None
                };
                let block = edit_blocks(&mut here.chain, change)?;
                here.variations.retain(|each| Some(&each.block.id) != gone.as_ref());
                Ok(Edited {
                    block,
                    ..about(stack, Some(patch))
                })
            }
            ProfileEdit::Variations { stack, patch, change } => {
                let at = self.stack_at(&stack)?;
                let p = self.patch_at(at, &patch)?;
                if matches!(&change, VariationEdit::Keep { name, .. } if name.trim().is_empty()) {
                    return Err(EditError::NoName);
                }
                let here = &mut self.stacks[at].patches[p];
                let block = edit_variations(&mut here.chain, &mut here.variations, change)?;
                Ok(Edited {
                    block,
                    ..about(stack, Some(patch))
                })
            }
        }
    }

    fn new_stack(&mut self, name: &str, colour: String, from: PatchFrom) -> Result<Edited, EditError> {
        let name = named(name)?;
        if self.stacks.iter().any(|s| same(&s.name, &name)) {
            return Err(EditError::Taken(name));
        }
        let mut patch = match from {
            PatchFrom::Empty => Patch {
                id: PatchId(slug(&name)),
                name: name.clone(),
                chain: signal::Chain::serial(name.clone(), Vec::new()),
                modules: Vec::new(),
                variations: Vec::new(),
            },
            PatchFrom::Copy { stack, patch } => self.patch(&stack, &patch)?.clone(),
            PatchFrom::Given(patch) => patch,
        };
        if patch.id.0.is_empty() {
            patch.id = PatchId(slug(&patch.name));
        }
        let taken: Vec<&str> = self.stacks.iter().map(|s| s.id.0.as_str()).collect();
        let id = StackId(free_id(&name, &taken));
        let first = patch.id.clone();
        self.stacks.push(Stack {
            id: id.clone(),
            name,
            colour,
            patches: alloc::vec![patch],
            playing_patch: 0,
        });
        Ok(about(id, Some(first)))
    }

    fn duplicate_stack(&mut self, stack: &StackId, name: &str) -> Result<Edited, EditError> {
        let name = named(name)?;
        let at = self.stack_at(stack)?;
        if self.stacks.iter().any(|s| same(&s.name, &name)) {
            return Err(EditError::Taken(name));
        }
        let taken: Vec<&str> = self.stacks.iter().map(|s| s.id.0.as_str()).collect();
        let id = StackId(free_id(&name, &taken));
        let copy = Stack {
            id: id.clone(),
            name,
            ..self.stacks[at].clone()
        };
        let opens = copy.patches.get(copy.playing_patch).map(|patch| patch.id.clone());
        self.stacks.insert(at + 1, copy);
        Ok(about(id, opens))
    }

    fn delete_stack(&mut self, stack: &StackId) -> Result<Edited, EditError> {
        if self.stacks.len() < 2 {
            return Err(EditError::LastStack);
        }
        let at = self.stack_at(stack)?;
        self.stacks.remove(at);
        for switch in self.switches.main.iter_mut().chain(self.switches.hold.iter_mut()) {
            if matches!(switch, Switch::Stack(id) if id == stack) {
                *switch = Switch::Empty;
            }
        }
        if &self.playing.stack == stack {
            self.playing = opening(&self.stacks[0]);
        }
        Ok(Edited {
            stack: Some(self.playing.stack.clone()),
            patch: None,
            block: None,
        })
    }

    fn delete_patch(&mut self, stack: &StackId, patch: &PatchId) -> Result<Edited, EditError> {
        let at = self.stack_at(stack)?;
        let p = self.patch_at(at, patch)?;
        let s = &mut self.stacks[at];
        if s.patches.len() < 2 {
            return Err(EditError::LastPatch);
        }
        s.patches.remove(p);
        s.playing_patch = opens_after_removing(s.playing_patch, p, s.patches.len());
        if &self.playing.stack == stack && &self.playing.patch == patch {
            self.playing = opening(&self.stacks[at]);
        }
        Ok(about(stack.clone(), None))
    }

    fn move_patch(&mut self, stack: &StackId, patch: &PatchId, into: &StackId, to: usize, copy: bool) -> Result<Edited, EditError> {
        let from = self.stack_at(stack)?;
        let p = self.patch_at(from, patch)?;
        let target = self.stack_at(into)?;
        if copy {
            let mut moved = self.stacks[from].patches[p].clone();
            let taken: Vec<&str> = self.stacks[target].patches.iter().map(|q| q.name.as_str()).collect();
            let name = if taken.iter().any(|n| same(n, &moved.name)) {
                free_name(&moved.name, &taken)
            } else {
                moved.name.clone()
            };
            moved.name = name.clone();
            let id = self.put_patch(target, moved, name, Some(to))?;
            return Ok(about(into.clone(), Some(id)));
        }
        if from == target {
            let s = &mut self.stacks[from];
            let opens = s.patches.get(s.playing_patch).map(|q| q.id.clone());
            let moved = s.patches.remove(p);
            s.patches.insert(to.min(s.patches.len()), moved);
            s.playing_patch = opens.and_then(|opens| s.patches.iter().position(|q| q.id == opens)).unwrap_or(0);
            return Ok(about(into.clone(), Some(patch.clone())));
        }
        if self.stacks[from].patches.len() < 2 {
            return Err(EditError::LastPatch);
        }
        if self.stacks[target]
            .patches
            .iter()
            .any(|q| same(&q.name, &self.stacks[from].patches[p].name))
        {
            return Err(EditError::Taken(self.stacks[from].patches[p].name.clone()));
        }
        let moved = self.stacks[from].patches.remove(p);
        let s = &mut self.stacks[from];
        s.playing_patch = opens_after_removing(s.playing_patch, p, s.patches.len());
        let name = moved.name.clone();
        let id = self.put_patch(target, moved, name, Some(to))?;
        if &self.playing.stack == stack && &self.playing.patch == patch {
            self.playing = Playing {
                stack: into.clone(),
                patch: id.clone(),
            };
        }
        Ok(about(into.clone(), Some(id)))
    }

    /// `patch` into stack `at` as `name` (unique there), at `to` (else
    /// last), its id made unique there; its id.
    fn put_patch(&mut self, at: usize, mut patch: Patch, name: String, to: Option<usize>) -> Result<PatchId, EditError> {
        let s = &mut self.stacks[at];
        if s.patches.iter().any(|q| same(&q.name, &name)) {
            return Err(EditError::Taken(name));
        }
        let taken: Vec<&str> = s.patches.iter().map(|q| q.id.0.as_str()).collect();
        let base = if patch.id.0.is_empty() { slug(&name) } else { patch.id.0.clone() };
        patch.id = PatchId(free_id(&base, &taken));
        patch.name = name;
        let id = patch.id.clone();
        let opens = s.patches.get(s.playing_patch).map(|q| q.id.clone());
        s.patches.insert(to.unwrap_or(s.patches.len()).min(s.patches.len()), patch);
        s.playing_patch = opens.and_then(|opens| s.patches.iter().position(|q| q.id == opens)).unwrap_or(0);
        Ok(id)
    }

    fn stack_at(&self, id: &StackId) -> Result<usize, EditError> {
        self.stacks
            .iter()
            .position(|s| &s.id == id)
            .ok_or_else(|| EditError::NoStack(id.clone()))
    }

    fn patch_at(&self, at: usize, id: &PatchId) -> Result<usize, EditError> {
        self.stacks[at]
            .patches
            .iter()
            .position(|p| &p.id == id)
            .ok_or_else(|| EditError::NoPatch {
                stack: self.stacks[at].id.clone(),
                patch: id.clone(),
            })
    }

    fn patch(&self, stack: &StackId, patch: &PatchId) -> Result<&Patch, EditError> {
        let at = self.stack_at(stack)?;
        Ok(&self.stacks[at].patches[self.patch_at(at, patch)?])
    }
}

/// A name for a new one beside `taken`: `base` itself when free, else
/// `base 2`, `base 3`… (what a Duplicate is called).
#[must_use]
pub fn free_name(base: &str, taken: &[&str]) -> String {
    let base = base.trim();
    if !taken.iter().any(|t| same(t, base)) {
        return base.into();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken.iter().any(|t| same(t, name)))
        .unwrap_or_default()
}

/// What an edit is about.
fn about(stack: StackId, patch: Option<PatchId>) -> Edited {
    Edited {
        stack: Some(stack),
        patch,
        block: None,
    }
}

/// The stack's opening patch, as the one playing.
fn opening(stack: &Stack) -> Playing {
    let patch = stack
        .patches
        .get(stack.playing_patch)
        .or(stack.patches.first())
        .map(|p| p.id.clone())
        .unwrap_or(PatchId(String::new()));
    Playing {
        stack: stack.id.clone(),
        patch,
    }
}

/// A stack's opening patch once patch `removed` is gone (`left` remain).
fn opens_after_removing(opens: usize, removed: usize, left: usize) -> usize {
    let opens = if removed < opens {
        opens - 1
    } else if removed == opens {
        0
    } else {
        opens
    };
    opens.min(left.saturating_sub(1))
}

/// `name` trimmed, refused when empty.
fn named(name: &str) -> Result<String, EditError> {
    let name = name.trim();
    if name.is_empty() { Err(EditError::NoName) } else { Ok(name.into()) }
}

/// Two names are the same one, case aside.
fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// An id from a name: lower case, words joined by `-`.
#[must_use]
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for word in name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push('-');
        }
        out.extend(word.chars().flat_map(char::to_lowercase));
    }
    if out.is_empty() { "untitled".into() } else { out }
}

/// `base`'s slug, made unique beside `taken` (`-2`, `-3`…).
fn free_id(base: &str, taken: &[&str]) -> String {
    let base = slug(base);
    if !taken.contains(&base.as_str()) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken.contains(&id.as_str()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
