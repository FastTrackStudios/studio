//! A live rig's profile: stacks of patches, five footswitches with a hold
//! row, the patch playing, and what each press does. JSON is the file.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub mod footswitch;
pub mod presets;
pub mod setup;
pub mod tuner;
mod starter;
pub use starter::worship_bass;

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

/// One sound: a Signal chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub id: PatchId,
    pub name: String,
    pub chain: signal::Chain,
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

/// Why a profile file couldn't be read or written.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not a profile: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(#[from] PerformError),
}

impl Profile {
    /// Does `action`, and says what the rig should do.
    pub fn apply(&mut self, action: PerformAction) -> Result<Outcome, PerformError> {
        match action {
            PerformAction::PlayPatch { stack, patch } => self.play_patch(stack, patch),
            PerformAction::PlayStack { stack } => self.play_stack(stack),
            PerformAction::Press { switch, hold } => self.press(switch, hold),
            PerformAction::Hold { switch } => self.press(switch, true),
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
            if chain.macros.is_empty() {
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
            .ok_or_else(|| PerformError::NoPatch { stack: playing.stack.clone(), patch: playing.patch.clone() })?;
        let chain = &mut patch.chain;
        let knob = chain.macros.iter_mut().find(|knob| knob.name == name).ok_or_else(|| PerformError::NoMacro(name.to_owned()))?;
        knob.value = parameters::Normalized::new(value.clamp(0.0, 1.0));
        let moved: Vec<(String, String, f64)> =
            knob.targets.iter().map(|target| (target.block.clone(), target.param.clone(), f64::from(target.at(knob.value)))).collect();
        for (block, param, plain) in &moved {
            if let Some(found) = chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()).find(|b| &b.id == block) {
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

    /// Reads and validates the profile at `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, FileError> {
        let profile: Self = serde_json::from_slice(&fs::read(path)?)?;
        profile.validate()?;
        Ok(profile)
    }

    /// Writes pretty JSON to `path` atomically: `<path>.tmp`, then renamed.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), FileError> {
        write_json(path.as_ref(), self)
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

    fn press(&mut self, switch: usize, hold: bool) -> Result<Outcome, PerformError> {
        let row = if hold { &self.switches.hold } else { &self.switches.main };
        match row.get(switch).ok_or(PerformError::NoSwitch(switch))?.clone() {
            Switch::Empty => Ok(Outcome::Nothing),
            Switch::TapTempo => Ok(Outcome::Tap),
            Switch::Tuner => Ok(Outcome::Tuner),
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

/// `value` as pretty JSON at `path`, atomically: `<path>.tmp`, then renamed.
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), FileError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Signal's home: `~/Library/Application Support/Signal/Studio`.
#[must_use]
pub fn home() -> PathBuf {
    let user = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
    user.join("Library/Application Support/Signal/Studio")
}

/// Where profile `name` is saved: `home()/profiles/<name>.json`.
#[must_use]
pub fn profile_path(name: &str) -> PathBuf {
    home().join("profiles").join(format!("{name}.json"))
}
