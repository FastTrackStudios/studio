//! The rig as the engine plays it, and the services a screen reaches it
//! through. The rig is a track whose Signal fx holds the profile's patches
//! (`signal::Patches`, run by `signal-engine`'s patches); this names why
//! it refused something ([`RigError`]), the rig playing ([`LiveRig`]), the
//! foot controller ([`FootController`]) and the profile's files
//! ([`RigFiles`]). Implemented in the engine's assembly and the files
//! store; a screen knows only these.

use alloc::{string::String, vec::Vec};

use signal::{Chain, Notes, Patches, PatchesError};

use crate::{Profile, presets::BlockPreset};

/// Frames of the input the tuner reads: what a patches block keeps.
pub const TUNER_WINDOW: usize = signal::HEARD_FRAMES;

/// The rig's id for a patch: `stack/patch`.
#[must_use]
pub fn patch_id(stack: &str, patch: &str) -> String {
    alloc::format!("{stack}/{patch}")
}

impl Profile {
    /// The rig's id for the playing patch.
    #[must_use]
    pub fn playing_id(&self) -> String {
        patch_id(&self.playing.stack.0, &self.playing.patch.0)
    }

    /// Every stack's every patch as the rig's Signal fx holds them, and the
    /// one playing.
    #[must_use]
    pub fn rig_patches(&self) -> Patches {
        Patches {
            patches: self
                .stacks
                .iter()
                .flat_map(|stack| {
                    stack
                        .patches
                        .iter()
                        .map(|patch| (patch_id(&stack.id.0, &patch.id.0), patch.chain.clone()))
                })
                .collect(),
            playing: self.playing_id(),
        }
    }

    /// The playing patch, to change.
    pub fn playing_patch_mut(&mut self) -> Option<&mut crate::Patch> {
        let playing = self.playing.clone();
        self.stacks
            .iter_mut()
            .find(|stack| stack.id == playing.stack)?
            .patches
            .iter_mut()
            .find(|patch| patch.id == playing.patch)
    }

    /// The playing patch's block `id`, to change.
    pub fn block_mut(&mut self, id: &str) -> Option<&mut signal::Block> {
        self.playing_patch_mut()?
            .chain
            .lanes
            .iter_mut()
            .flat_map(|lane| lane.blocks.iter_mut())
            .find(|block| block.id == id)
    }

    /// The playing patch's blocks, in order.
    #[must_use]
    pub fn blocks(&self) -> Vec<signal::Block> {
        self.playing_patch()
            .chain
            .lanes
            .iter()
            .flat_map(|lane| lane.blocks.iter().cloned())
            .collect()
    }

    /// Whether a patch of it holds an instrument, so that it's played from
    /// a keyboard.
    #[must_use]
    pub fn plays_keys(&self) -> bool {
        let chains = self.stacks.iter().flat_map(|stack| &stack.patches).map(|patch| &patch.chain);
        let mut blocks = chains.flat_map(|chain| &chain.lanes).flat_map(|lane| &lane.blocks);
        blocks.any(|block| block.kind.is_instrument())
    }
}

/// Why the rig refused, or couldn't be built.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RigError {
    #[error("a rig with no patches")]
    NoPatches,
    #[error("the rig has no patch {id}")]
    NoPatch { id: String },
    #[error("{patch}: block {block} didn't build: {why}")]
    Unbuilt { patch: String, block: String, why: String },
    #[error("{patch}: block {block} takes no sound")]
    TakesNoSound { patch: String, block: String },
    /// The audio thread hasn't taken the last changes yet: try again.
    #[error("the rig is still taking the last changes")]
    Busy,
    /// The engine didn't put the rig in its graph.
    #[error("the rig didn't start: {why}")]
    NotStarted { why: String },
    /// Its interface isn't there: worth another look in a while.
    #[error("the rig didn't start: {why}")]
    NoDevice { why: String },
    /// The session refused an edit of the profile (its track or fx is gone),
    /// or the patch's chain did.
    #[error("the session refused it: {why}")]
    Refused { why: String },
    #[error("the rig isn't played from MIDI input {port}")]
    NoInput { port: String },
    /// It's so until the rig closes.
    #[error("the choice wasn't saved: {why}")]
    NotSaved { why: String },
}

impl From<PatchesError> for RigError {
    fn from(error: PatchesError) -> Self {
        match error {
            PatchesError::NoPatches => RigError::NoPatches,
            PatchesError::NoPatch { id } => RigError::NoPatch { id },
            PatchesError::Unbuilt { patch, block, why } => RigError::Unbuilt { patch, block, why },
            PatchesError::TakesNoSound { patch, block } => RigError::TakesNoSound { patch, block },
            PatchesError::Refused { patch, why } => RigError::Refused {
                why: alloc::format!("{patch}: {why}"),
            },
            PatchesError::Busy => RigError::Busy,
        }
    }
}

/// Why a block preset couldn't be read, written, renamed or deleted.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PresetError {
    #[error("{name:?} can't be a preset's name")]
    BadName { name: String },
    #[error("there's a preset called {name:?} already")]
    Taken { name: String },
    #[error("{why}")]
    Files { why: String },
}

/// The audio device under the rig: how it is keeping up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DeviceHealth {
    /// Over- and underruns since the device opened.
    pub xruns: u64,
    /// Input frames dropped.
    pub input_dropped: u64,
    /// How late what's played is heard, frames: the device's input and
    /// output, and what the patch playing (and the mix it goes through)
    /// holds the sound back by.
    pub round_trip_frames: u32,
}

/// The MIDI keyboards a rig is played from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardsHeard {
    /// Every MIDI input there is, by name, and whether it's played from.
    pub ports: Vec<(String, bool)>,
    /// The one a key was last struck on, pulled out since or not.
    pub playing: Option<String>,
    /// Those pulled out while they were heard, until they're back.
    pub gone: Vec<String>,
    /// Part of the name of the port asked for; empty: every keyboard.
    pub wanted: String,
}

impl KeyboardsHeard {
    /// The ports it's played from now, by name.
    #[must_use]
    pub fn heard(&self) -> Vec<&str> {
        self.ports.iter().filter(|(_, on)| *on).map(|(name, _)| name.as_str()).collect()
    }
}

/// The rig playing: what the screen, the switches and the macros reach.
/// Patches are named by [`patch_id`]; values are plain, as a block's
/// contract has them.
pub trait LiveRig: Send + Sync {
    /// The patches, by [`patch_id`], in the rig's order.
    fn patches(&self) -> Vec<String>;
    /// Play patch `id`, with the fade. False: no such patch.
    fn play(&self, id: &str) -> bool;
    /// The patch playing (or fading in).
    fn playing(&self) -> String;
    /// Set `parameter` of block `block` of patch `patch`. False: no such block.
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool;
    /// Bypass block `block` of patch `patch`, or put it back. False: no such block.
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool;
    /// Whether block `block` of patch `patch` is bypassed.
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool>;
    /// Which notes layer `layer` of patch `patch` plays, from now on: nothing
    /// is built, cut or faded, and a key held goes on until it's released.
    ///
    /// # Errors
    ///
    /// No such patch or layer, notes no layer can play, or [`RigError::Busy`].
    fn set_notes(&self, patch: &str, layer: &str, notes: &Notes) -> Result<(), RigError>;
    /// The output's peak since the last read, linear.
    fn take_peak(&self) -> f32;
    /// Mute the instrument into the chain (the tuner's), tails ringing on.
    fn mute_input(&self, muted: bool);
    /// The latest [`TUNER_WINDOW`] frames the instrument played, oldest first.
    fn heard(&self) -> Vec<f32>;
    /// Patch `id` built again as `chain`, swapped in with the switch's fade.
    ///
    /// # Errors
    ///
    /// No such patch, a block that can't be built, or [`RigError::Busy`].
    fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), RigError>;

    /// Patch `id`'s chain was edited from `was` to `now` on a screen whose
    /// rig is another machine's: that machine keeps it. What is only heard
    /// (a song's own value, a tempo tapped) isn't said here. A rig in this
    /// process has its document for this.
    fn keep(&self, id: &str, was: &Chain, now: &Chain) {
        let _ = (id, was, now);
    }
    /// The profile was edited from `was` to `now` in more than its chains, on
    /// a screen whose rig is another machine's, as [`LiveRig::keep`]; false
    /// when that machine can't take it whole (its chains are said alone).
    fn keep_profile(&self, was: &Profile, now: &Profile) -> bool {
        let _ = (was, now);
        false
    }
    /// The machine that keeps the edits asked to save them to its library;
    /// false when there's none.
    fn save_kept(&self) -> bool {
        false
    }
    /// Panic: everything sounding cut off, tails too, and `patches` (the one
    /// playing, and any whose tail may still be in it) built again with
    /// nothing in them. The rig is heard again as soon as they are.
    ///
    /// # Errors
    ///
    /// The first patch that couldn't be built; the rest still are.
    fn panic(&self, patches: &[(String, Chain)]) -> Result<(), RigError> {
        patches
            .iter()
            .map(|(id, chain)| self.replace_patch(id, chain))
            .fold(Ok(()), Result::and)
    }
    /// The parameters block `block` has (ids, names, ranges, defaults), for
    /// a face to draw; none for one the engine has no contract for.
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>>;
    /// The audio device's health.
    fn health(&self) -> DeviceHealth;
    /// The keyboards plugged in here that it's played from; none for a rig
    /// whose keys come another way (a session's track).
    fn keyboards(&self) -> Option<KeyboardsHeard> {
        None
    }
    /// Play it from the MIDI input `port` from now on, or not, whatever its
    /// name says of it; kept with the setup.
    ///
    /// # Errors
    ///
    /// Its keys come another way, or the choice wasn't saved (it's heeded
    /// until the rig closes).
    fn play_from(&self, port: &str, on: bool) -> Result<(), RigError> {
        let _ = on;
        Err(RigError::NoInput { port: port.into() })
    }
    /// The rate the rig plays at, Hz.
    fn rate(&self) -> u32;
    /// Follow a song's tempo, or a tapped one: what turns in time (a
    /// tremolo, a wah) keeps to it. The synced delays' times are written
    /// besides ([`set`](Self::set)). One on a track follows
    /// the transport, and needn't heed this.
    fn follow_tempo(&self, bpm: f64) {
        let _ = bpm;
    }
    /// Let the rig be heard, or not, beside the others open on its device:
    /// one let go of rings on. A rig alone on its device is always heard,
    /// and needn't heed this.
    fn sound(&self, on: bool) {
        let _ = on;
    }
    /// Whether it was last let be heard.
    fn sounds(&self) -> bool {
        true
    }
    /// Whether its device was closed under it (another was chosen): it plays
    /// nothing from then on, and has to be made again.
    fn closed(&self) -> bool {
        false
    }
}

/// The MIDI foot controller, listened for.
// conformance:none. Its presses come from a device: what it promises is the
// contract's own rule for a message (`setup::Controller::pressed`), tested
// in this crate; an implementation only hands those presses on.
pub trait FootController: Send + Sync {
    /// The footswitches pressed since the last take: `(switch, hold)`, in order.
    fn take_presses(&self) -> Vec<(usize, bool)>;
    /// The port it's heard on now, if any.
    fn connected(&self) -> Option<String>;
    /// What its presses play beyond the switches' own jobs (the patch of a
    /// section stepped to, a song chosen) since the last take, in order.
    fn take_actions(&self) -> Vec<crate::PerformAction> {
        Vec::new()
    }
    /// What a followed show's own changes play since the last take, in
    /// order: nobody's press, so nothing a press puts away goes.
    fn take_programmed(&self) -> Vec<crate::PerformAction> {
        Vec::new()
    }
    /// The presses and the actions since the last take, in the order they
    /// came, each with how long ago that was: a tapped tempo is as steady as
    /// the foot, whenever it is looked at.
    fn take_aged(&self) -> Vec<(crate::PerformAction, core::time::Duration)> {
        let presses = self.take_presses().into_iter();
        presses
            .map(|(switch, hold)| crate::PerformAction::Press { switch, hold })
            .chain(self.take_actions())
            .map(|action| (action, core::time::Duration::ZERO))
            .collect()
    }
}

/// The profile's files: where it is saved, the captures and other profiles
/// beside it, and the block presets. Paths are text.
pub trait RigFiles: Send + Sync {
    /// Save `profile` (soon: a burst of saves writes the last).
    fn save_profile(&self, profile: &Profile);
    /// The saved profiles' names.
    fn profiles(&self) -> Vec<String>;
    /// Every capture: `(its folder's name, its path)`, in order.
    fn captures(&self) -> Vec<(String, String)>;
    /// The captures in the same folder as `capture`, in order.
    fn captures_beside(&self, capture: &str) -> Vec<String>;
    /// Whether the file at `path`, that a block names, is here. Yes where
    /// it can't be told: only a file known to be missing is said.
    fn has(&self, path: &str) -> bool {
        let _ = path;
        true
    }
    /// The player's own file at `from` copied among the captures: its path
    /// there, for a block to name. One that's there already stays.
    ///
    /// # Errors
    ///
    /// Files aren't kept here, or it couldn't be copied.
    fn keep_capture(&self, from: &str) -> Result<String, PresetError> {
        Err(PresetError::Files {
            why: format!("{from}: no files are kept here"),
        })
    }
    /// The names of kind `kind`'s block presets, in order.
    fn presets(&self, kind: &str) -> Vec<String>;
    /// Block preset `name` of kind `kind`.
    ///
    /// # Errors
    ///
    /// It couldn't be read.
    fn load_preset(&self, kind: &str, name: &str) -> Result<BlockPreset, PresetError>;
    /// Save `preset` as `name` (over one of that name).
    ///
    /// # Errors
    ///
    /// A name that isn't a plain file name, or the file couldn't be written.
    fn save_preset(&self, kind: &str, name: &str, preset: &BlockPreset) -> Result<(), PresetError>;
    /// Rename preset `from` to `to`.
    ///
    /// # Errors
    ///
    /// `to` is taken or not a plain name, or the file couldn't be moved.
    fn rename_preset(&self, kind: &str, from: &str, to: &str) -> Result<(), PresetError>;
    /// Delete preset `name` (kept aside, never removed).
    ///
    /// # Errors
    ///
    /// The file couldn't be moved aside.
    fn delete_preset(&self, kind: &str, name: &str) -> Result<(), PresetError>;
    /// The kinds of block that have presets, in order.
    fn preset_kinds(&self) -> Vec<String> {
        Vec::new()
    }
    /// The modules that have presets (`Time`, `Drive`…), in order.
    fn modules(&self) -> Vec<String> {
        Vec::new()
    }
    /// The names of module `module`'s presets, in order.
    fn module_presets(&self, module: &str) -> Vec<String> {
        let _ = module;
        Vec::new()
    }
    /// Module `module`'s preset `name`.
    ///
    /// # Errors
    ///
    /// It couldn't be read (these files keep none).
    fn load_module_preset(&self, module: &str, name: &str) -> Result<crate::presets::ModulePreset, PresetError> {
        let _ = module;
        Err(PresetError::Files {
            why: alloc::format!("no module preset {name}"),
        })
    }
    /// Profile `name` as kept (another than the one playing, to take
    /// patches from).
    ///
    /// # Errors
    ///
    /// There's none of that name, or it can't be read (these files keep
    /// none).
    fn load_profile(&self, name: &str) -> Result<crate::Profile, PresetError> {
        Err(PresetError::Files {
            why: alloc::format!("no profile {name}"),
        })
    }
    /// A new profile, `profile`, kept under its name (beside the one
    /// playing, which this never touches).
    ///
    /// # Errors
    ///
    /// A profile has its name already, the name isn't a plain file name,
    /// or the file couldn't be written (these files keep none).
    fn create_profile(&self, profile: &crate::Profile) -> Result<(), PresetError> {
        Err(PresetError::Files {
            why: alloc::format!("profile {} can't be kept here", profile.name),
        })
    }
    /// Save `preset` as module `module`'s preset `name` (over one of that
    /// name).
    ///
    /// # Errors
    ///
    /// A name that isn't a plain file name, or the file couldn't be
    /// written (these files keep none).
    fn save_module_preset(&self, module: &str, name: &str, preset: &crate::presets::ModulePreset) -> Result<(), PresetError> {
        let _ = (module, preset);
        Err(PresetError::Files {
            why: alloc::format!("module preset {name} can't be kept here"),
        })
    }
    /// Rename module `module`'s preset `from` to `to`.
    ///
    /// # Errors
    ///
    /// `to` is taken or not a plain name, or the file couldn't be moved.
    fn rename_module_preset(&self, module: &str, from: &str, to: &str) -> Result<(), PresetError> {
        let _ = (module, to);
        Err(PresetError::Files {
            why: alloc::format!("no module preset {from}"),
        })
    }
    /// Delete module `module`'s preset `name` (kept aside, never removed).
    ///
    /// # Errors
    ///
    /// The file couldn't be moved aside.
    fn delete_module_preset(&self, module: &str, name: &str) -> Result<(), PresetError> {
        let _ = module;
        Err(PresetError::Files {
            why: alloc::format!("no module preset {name}"),
        })
    }
}

impl<T: LiveRig + ?Sized> LiveRig for alloc::sync::Arc<T> {
    fn patches(&self) -> Vec<String> {
        (**self).patches()
    }
    fn play(&self, id: &str) -> bool {
        (**self).play(id)
    }
    fn playing(&self) -> String {
        (**self).playing()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        (**self).set(patch, block, parameter, value)
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        (**self).bypass(patch, block, bypass)
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        (**self).bypassed(patch, block)
    }
    fn set_notes(&self, patch: &str, layer: &str, notes: &Notes) -> Result<(), RigError> {
        (**self).set_notes(patch, layer, notes)
    }
    fn take_peak(&self) -> f32 {
        (**self).take_peak()
    }
    fn mute_input(&self, muted: bool) {
        (**self).mute_input(muted);
    }
    fn heard(&self) -> Vec<f32> {
        (**self).heard()
    }
    fn panic(&self, patches: &[(String, Chain)]) -> Result<(), RigError> {
        (**self).panic(patches)
    }
    fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), RigError> {
        (**self).replace_patch(id, chain)
    }
    fn keep(&self, id: &str, was: &Chain, now: &Chain) {
        (**self).keep(id, was, now);
    }
    fn keep_profile(&self, was: &Profile, now: &Profile) -> bool {
        (**self).keep_profile(was, now)
    }
    fn save_kept(&self) -> bool {
        (**self).save_kept()
    }
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
        (**self).parameters_of(block)
    }
    fn health(&self) -> DeviceHealth {
        (**self).health()
    }
    fn keyboards(&self) -> Option<KeyboardsHeard> {
        (**self).keyboards()
    }
    fn play_from(&self, port: &str, on: bool) -> Result<(), RigError> {
        (**self).play_from(port, on)
    }
    fn rate(&self) -> u32 {
        (**self).rate()
    }
    fn follow_tempo(&self, bpm: f64) {
        (**self).follow_tempo(bpm);
    }
    fn sound(&self, on: bool) {
        (**self).sound(on);
    }
    fn sounds(&self) -> bool {
        (**self).sounds()
    }
    fn closed(&self) -> bool {
        (**self).closed()
    }
}

/// The profile as the session holds it, on the rig's track's Signal fx:
/// what the screen reads, and where its edits go (each one action, undone
/// as one by the person who made it, seen by everyone in the session).
/// Switching patches and tapping the tempo are playing, not editing: they
/// don't come here. Used on a screen's thread only (it edits through that
/// window's copy of the session), so neither `Send` nor `Sync`.
pub trait ProfileDocument {
    /// The profile on the track now, as the session has it (another
    /// person's edits included); none when the track holds none.
    fn profile(&self) -> Option<Profile>;
    /// `profile` edited: the track's Signal fx holds it from now on.
    ///
    /// # Errors
    ///
    /// The session refused it (the track or its fx is gone).
    fn edit(&self, profile: &Profile) -> Result<(), RigError>;
    /// Whether it has edits the library's profile hasn't; none where the
    /// document doesn't know.
    fn unsaved(&self) -> Option<bool> {
        None
    }
    /// The profile saved over the library's. False: this document leaves
    /// that to [`RigFiles::save_profile`].
    ///
    /// # Errors
    ///
    /// The file couldn't be written.
    fn save(&self) -> Result<bool, RigError> {
        Ok(false)
    }
}

impl<T: ProfileDocument + ?Sized> ProfileDocument for alloc::rc::Rc<T> {
    fn profile(&self) -> Option<Profile> {
        (**self).profile()
    }
    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        (**self).edit(profile)
    }
    fn unsaved(&self) -> Option<bool> {
        (**self).unsaved()
    }
    fn save(&self) -> Result<bool, RigError> {
        (**self).save()
    }
}
