//! A live rig's profile: stacks of patches, five footswitches with a hold
//! row, the patch playing, and what each press does. The contract: the
//! values, [`Profile::apply`] (what each [`PerformAction`] does and when it
//! is refused), the profile as a Signal fx's patches
//! ([`Profile::rig_patches`]: a live rig is a track whose Signal fx holds
//! them), and the services a screen reaches the rig through ([`LiveRig`],
//! [`FootController`], [`RigFiles`]). The profile file (JSON) is
//! `signal-performance-store`'s; the patches on the audio thread are
//! `signal-engine`'s.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{borrow::ToOwned, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

pub mod blocks;
pub mod edit;
mod guitar;
pub mod layout;
pub mod macros;
pub use macros::{give_old_macros, old_macros};
pub mod presets;
mod rig;
pub mod setup;
mod starter;
mod template;
pub use blocks::{BlockEdit, BlockError};
pub use edit::{EditError, Edited, PatchFrom, ProfileEdit, free_name, slug};
pub use guitar::worship_guitar;
pub use rig::{
    DeviceHealth, FootController, KeyboardsHeard, LiveRig, PresetError, ProfileDocument, RigError, RigFiles, TUNER_WINDOW, patch_id,
};
pub use starter::worship_bass;
pub use template::Template;

/// How many footswitches a row has.
pub const SWITCHES: usize = 5;

/// A stack's id, unique in its profile.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StackId(pub String);

/// A patch's id, unique in its stack.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PatchId(pub String);

/// Everything the rig plays tonight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub stacks: Vec<Stack>,
    pub switches: SwitchBank,
    pub playing: Playing,
    #[serde(default)]
    pub tempo_bpm: f64,
    /// How the rig is laid out on the routing grid, module by module (none:
    /// [`layout::guitar`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout: Vec<layout::Module>,
}

/// A sound family on one switch: its patches, one playing at a time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stack {
    pub id: StackId,
    pub name: String,
    /// `#rrggbb`.
    pub colour: String,
    pub patches: Vec<Patch>,
    /// The patch that plays when the stack is chosen.
    #[serde(default)]
    pub playing_patch: usize,
}

/// One sound: a Signal chain, and the module presets it links (laid on
/// the chain each time the profile is read: [`presets::compose`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub id: PatchId,
    pub name: String,
    pub chain: signal::Chain,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<presets::ModuleLink>,
    /// Settings kept of its blocks, to go back to ([`blocks::edit_variations`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variations: Vec<blocks::Variation>,
}

/// The footswitches: tapped (`main`) and held (`hold`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwitchBank {
    pub main: [Switch; SWITCHES],
    pub hold: [Switch; SWITCHES],
}

/// What one footswitch does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Switch {
    #[default]
    Empty,
    Stack(StackId),
    TapTempo,
    /// Bypass or unbypass block `patch_block` of the playing patch's chain.
    Toggle {
        name: String,
        patch_block: String,
    },
    Tuner,
    /// The set's next song (old Signal's Song switch): the app's to do (the
    /// rig only says so), lit while a set is open.
    Song,
}

/// The patch playing now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playing {
    pub stack: StackId,
    pub patch: PatchId,
}

/// What the player asks of the profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PerformAction {
    PlayPatch {
        stack: StackId,
        patch: PatchId,
    },
    /// Plays the stack's `playing_patch`.
    PlayStack {
        stack: StackId,
    },
    /// Switch `switch` (0..5): the main row, or the hold row when `hold`.
    Press {
        switch: usize,
        hold: bool,
    },
    /// Switch `switch` held: the hold row.
    Hold {
        switch: usize,
    },
    /// Macro `name` of the playing patch to `value` (0 to 1): an agent's
    /// turn of the macro bar.
    SetMacro {
        name: String,
        value: f64,
    },
}

/// What the rig does after an action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    /// The playing patch changed.
    Play(Playing),
    /// Bypass or unbypass this block of the playing patch.
    Toggle {
        block: String,
    },
    Tap,
    Tuner,
    /// The next song of the set open: the app's (the profile is unchanged).
    Song,
    /// A macro turned: what it moved, `(block, parameter, plain value)`, to
    /// send to the rig (the profile has them already).
    Moved(Vec<(String, String, f64)>),
    Nothing,
}

/// Why an action or a profile was refused.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum PerformError {
    #[error("no stack {0:?}")]
    NoStack(StackId),
    #[error("no patch {patch:?} in stack {stack:?}")]
    NoPatch { stack: StackId, patch: PatchId },
    #[error("stack {0:?} has no patches")]
    EmptyStack(StackId),
    #[error("there is no switch {0}: a row has {SWITCHES}")]
    NoSwitch(usize),
    #[error("stack {0:?} appears twice")]
    DuplicateStack(StackId),
    #[error("patch {patch:?} appears twice in stack {stack:?}")]
    DuplicatePatch { stack: StackId, patch: PatchId },
    #[error("the playing patch has no macro {0:?}")]
    NoMacro(String),
}

impl Profile {
    /// Does `action`, and says what the rig should do.
    pub fn apply(&mut self, action: PerformAction) -> Result<Outcome, PerformError> {
        match action {
            PerformAction::PlayPatch { stack, patch } => self.play_patch(stack, patch),
            PerformAction::PlayStack { stack } => self.play_stack(stack),
            PerformAction::Press { switch, hold } => self.press(switch, hold),
            PerformAction::Hold { switch } => self.press(switch, true),
            PerformAction::SetMacro { name, value } => self.set_macro(&name, value).map(Outcome::Moved),
        }
    }

    /// The patch playing now. A profile that passed [`Profile::validate`]
    /// always has one.
    #[must_use]
    /// Turn macro `name` of the playing patch to `value` (0..1): the knob
    /// and every block value it sets, kept in the profile; what each target
    /// is now, `(block, parameter, plain value)`, to send to the rig.
    ///
    /// # Errors
    ///
    /// The playing patch has no macro `name`.
    /// What a profile saved by an earlier build lacks, filled in, nothing
    /// it has changed: a gate with no threshold set gets the bass's
    /// (-60 dBFS; its own default chokes a bass's sustain), a patch with no
    /// macros gets the macro bar's. True when anything was filled in.
    pub fn fill_in(&mut self) -> bool {
        let mut changed = false;
        for patch in self.stacks.iter_mut().flat_map(|stack| stack.patches.iter_mut()) {
            let chain = &mut patch.chain;
            for block in chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()) {
                if block.kind == signal::BlockKind::Signal("gate".into()) && !block.params.contains_key("threshold") {
                    block.params.insert("threshold".into(), starter::GATE_THRESHOLD);
                    changed = true;
                }
            }
            // A guitar chain (none of the bass starter's own blocks) with no
            // macros, or with what an earlier build filled in from the
            // bass's (its Gate, Comp, Boost and Output, all of the bass's
            // knobs a guitar chain had): old Signal's sixteen, at rest.
            let bass = chain
                .lanes
                .iter()
                .flat_map(|lane| &lane.blocks)
                .any(|b| starter::BASS_BLOCKS.contains(&b.id.as_str()));
            let starters = !chain.macros.is_empty() && chain.macros.iter().all(|m| starter::BASS_KNOBS.contains(&m.name.as_str()));
            if !bass && (chain.macros.is_empty() || starters) {
                chain.macros = macros::chain_macros(chain);
                changed = true;
            } else if chain.macros.is_empty() {
                let blocks: Vec<signal::Block> = chain.lanes.iter().flat_map(|lane| lane.blocks.iter().cloned()).collect();
                chain.macros = starter::macros_for(&blocks);
                changed |= !chain.macros.is_empty();
            }
        }
        changed
    }

    pub fn set_macro(&mut self, name: &str, value: f64) -> Result<Vec<(String, String, f64)>, PerformError> {
        let playing = self.playing.clone();
        let patch = self
            .stacks
            .iter_mut()
            .find(|stack| stack.id == playing.stack)
            .and_then(|stack| stack.patches.iter_mut().find(|patch| patch.id == playing.patch))
            .ok_or_else(|| PerformError::NoPatch {
                stack: playing.stack.clone(),
                patch: playing.patch.clone(),
            })?;
        let chain = &mut patch.chain;
        let knob = chain
            .macros
            .iter_mut()
            .find(|knob| knob.name == name)
            .ok_or_else(|| PerformError::NoMacro(name.to_owned()))?;
        knob.value = parameters::Normalized::new(value.clamp(0.0, 1.0));
        let moved: Vec<(String, String, f64)> = knob
            .targets
            .iter()
            .map(|target| (target.block.clone(), target.param.clone(), f64::from(target.at(knob.value))))
            .collect();
        for (block, param, plain) in &moved {
            if let Some(found) = chain
                .lanes
                .iter_mut()
                .flat_map(|lane| lane.blocks.iter_mut())
                .find(|b| &b.id == block)
            {
                found.params.insert(param.clone(), *plain);
            }
        }
        Ok(moved)
    }

    pub fn playing_patch(&self) -> &Patch {
        self.find(&self.playing.stack, &self.playing.patch)
            .expect("a validated profile's playing patch exists")
            .1
    }

    /// Ids unique, every switch's stack present, `playing` present.
    pub fn validate(&self) -> Result<(), PerformError> {
        for (i, stack) in self.stacks.iter().enumerate() {
            if self.stacks[..i].iter().any(|s| s.id == stack.id) {
                return Err(PerformError::DuplicateStack(stack.id.clone()));
            }
            for (j, patch) in stack.patches.iter().enumerate() {
                if stack.patches[..j].iter().any(|p| p.id == patch.id) {
                    return Err(PerformError::DuplicatePatch {
                        stack: stack.id.clone(),
                        patch: patch.id.clone(),
                    });
                }
            }
        }
        for switch in self.switches.main.iter().chain(&self.switches.hold) {
            if let Switch::Stack(id) = switch {
                self.stack(id)?;
            }
        }
        self.find(&self.playing.stack, &self.playing.patch).map(|_| ())
    }

    fn stack(&self, id: &StackId) -> Result<usize, PerformError> {
        self.stacks
            .iter()
            .position(|s| &s.id == id)
            .ok_or_else(|| PerformError::NoStack(id.clone()))
    }

    fn find(&self, stack: &StackId, patch: &PatchId) -> Result<(usize, &Patch), PerformError> {
        let s = &self.stacks[self.stack(stack)?];
        s.patches
            .iter()
            .enumerate()
            .find(|(_, p)| &p.id == patch)
            .ok_or_else(|| PerformError::NoPatch {
                stack: stack.clone(),
                patch: patch.clone(),
            })
    }

    fn play_patch(&mut self, stack: StackId, patch: PatchId) -> Result<Outcome, PerformError> {
        let (index, _) = self.find(&stack, &patch)?;
        let s = self.stack(&stack)?;
        self.stacks[s].playing_patch = index;
        self.playing = Playing { stack, patch };
        Ok(Outcome::Play(self.playing.clone()))
    }

    fn play_stack(&mut self, stack: StackId) -> Result<Outcome, PerformError> {
        let s = &self.stacks[self.stack(&stack)?];
        let patch = s
            .patches
            .get(s.playing_patch)
            .or_else(|| s.patches.first())
            .ok_or_else(|| PerformError::EmptyStack(stack.clone()))?
            .id
            .clone();
        self.play_patch(stack, patch)
    }

    /// Whether holding switch `switch` does something of its own. One that
    /// doesn't is pressed however long the foot stays on it.
    #[must_use]
    pub fn has_hold(&self, switch: usize) -> bool {
        self.switches.hold.get(switch).is_some_and(|on| *on != Switch::Empty)
    }

    fn press(&mut self, switch: usize, hold: bool) -> Result<Outcome, PerformError> {
        let row = if hold { &self.switches.hold } else { &self.switches.main };
        match row.get(switch).ok_or(PerformError::NoSwitch(switch))?.clone() {
            Switch::Empty => Ok(Outcome::Nothing),
            Switch::TapTempo => Ok(Outcome::Tap),
            Switch::Tuner => Ok(Outcome::Tuner),
            Switch::Song => Ok(Outcome::Song),
            Switch::Toggle { patch_block, .. } => Ok(Outcome::Toggle { block: patch_block }),
            Switch::Stack(id) if id == self.playing.stack => self.next_patch(id),
            Switch::Stack(id) => self.play_stack(id),
        }
    }

    /// The playing stack's next patch, wrapping.
    fn next_patch(&mut self, stack: StackId) -> Result<Outcome, PerformError> {
        let s = &self.stacks[self.stack(&stack)?];
        if s.patches.is_empty() {
            return Err(PerformError::EmptyStack(stack));
        }
        let current = s.patches.iter().position(|p| p.id == self.playing.patch).unwrap_or(0);
        let patch = s.patches[(current + 1) % s.patches.len()].id.clone();
        self.play_patch(stack, patch)
    }
}

#[cfg(test)]
mod tests;
