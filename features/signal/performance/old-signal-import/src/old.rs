//! Old Signal's files, as they are written (`~/.config/signal/rig/*.styx`):
//! the shapes old Studio's `signal/rigs/guitar` wrote, every field the
//! import reads. Fields not read here are skipped by the parser.

use facet::Facet;

/// A file that didn't parse: its name and why.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{file}: {why}")]
pub struct ParseError {
    pub file: String,
    pub why: String,
}

/// `text` (file `file`) as a `T`.
///
/// # Errors
///
/// The text isn't a `T`.
pub fn parse<T: Facet<'static>>(file: &str, text: &str) -> Result<T, ParseError> {
    facet_styx::from_str::<T>(text).map_err(|why| ParseError {
        file: file.to_owned(),
        why: why.to_string(),
    })
}

/// One override: `set` a param, `bypass` a block (value ≥ 0.5 bypassed),
/// or `set_text` (a file).
#[derive(Clone, Debug, Default, Facet)]
pub struct OverrideDef {
    #[facet(default)]
    pub module: String,
    #[facet(default)]
    pub block: String,
    #[facet(default)]
    pub param: String,
    #[facet(default)]
    pub op: String,
    #[facet(default)]
    pub value: f32,
    #[facet(default)]
    pub text: String,
}

/// A module's pick: which module preset, and which of its snapshots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Facet)]
pub struct ModuleChoiceDef {
    #[facet(default)]
    pub module: String,
    #[facet(default)]
    pub preset: String,
    #[facet(default)]
    pub snapshot: String,
}

/// A block preset put on a named chain block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Facet)]
pub struct BlockChoiceDef {
    #[facet(default)]
    pub block: String,
    #[facet(default)]
    pub preset: String,
}

/// A drive slot's pedal: which drive preset and which of its options.
#[derive(Clone, Debug, Default, Facet)]
pub struct DriveSlotDef {
    #[facet(default)]
    pub block: String,
    #[facet(default)]
    pub preset: String,
    #[facet(default)]
    pub option: usize,
}

/// A macro knob's position on a patch.
#[derive(Clone, Debug, Default, Facet)]
pub struct MacroValueDef {
    #[facet(default)]
    pub id: String,
    #[facet(default)]
    pub value: f32,
    #[facet(default)]
    pub pad: String,
}

/// An amp in the profile's pool: a capture, its cab, its level.
#[derive(Clone, Debug, Default, Facet)]
pub struct PresetDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub nam: String,
    #[facet(default)]
    pub cab: String,
    #[facet(default)]
    pub level_db: f32,
}

/// One patch.
#[derive(Clone, Debug, Default, Facet)]
pub struct PatchDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub song: String,
    #[facet(default)]
    pub preset: String,
    #[facet(default)]
    pub preset2: String,
    #[facet(default)]
    pub rig_preset: String,
    #[facet(default)]
    pub snapshot: String,
    #[facet(default)]
    pub tone: String,
    #[facet(default)]
    pub role: String,
    #[facet(default)]
    pub modules: Vec<ModuleChoiceDef>,
    #[facet(default)]
    pub blocks: Vec<BlockChoiceDef>,
    #[facet(default)]
    pub drives: Vec<DriveSlotDef>,
    #[facet(default)]
    pub trim_db: f32,
    #[facet(default)]
    pub level_db: f32,
    #[facet(default)]
    pub boost_db: f32,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
    #[facet(default)]
    pub macros: Vec<MacroValueDef>,
}

/// A footswitch's stack of patches, by name.
#[derive(Clone, Debug, Default, Facet)]
pub struct StackDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub patches: Vec<String>,
    #[facet(default)]
    pub momentary: bool,
    #[facet(default)]
    pub no_rotate: bool,
}

/// `profiles/<name>.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct ProfileDef {
    #[facet(default)]
    pub drives: Vec<DriveSlotDef>,
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub presets: Vec<PresetDef>,
    #[facet(default)]
    pub patches: Vec<PatchDef>,
    #[facet(default)]
    pub stacks: Vec<StackDef>,
    #[facet(default)]
    pub default_patch: String,
}

/// One parameter a block preset sets.
#[derive(Clone, Debug, Default, Facet)]
pub struct ParamSetDef {
    #[facet(default)]
    pub param: String,
    #[facet(default)]
    pub value: f32,
}

/// How a macro moves a param, as a preset tunes it.
#[derive(Clone, Debug, Default, Facet)]
pub struct MacroResponseDef {
    #[facet(default)]
    pub block: String,
    #[facet(default)]
    pub knob: String,
    #[facet(default)]
    pub param: String,
}

/// A preset for one kind of block (`blocks.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct BlockPresetDef {
    #[facet(default)]
    pub block_type: String,
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub params: Vec<ParamSetDef>,
    #[facet(default)]
    pub bypass: bool,
    #[facet(default)]
    pub target_gr_db: f32,
    #[facet(default)]
    pub macros: Vec<MacroResponseDef>,
}

/// `blocks.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct BlockLib {
    #[facet(default)]
    pub presets: Vec<BlockPresetDef>,
}

/// One variation of a module preset.
#[derive(Clone, Debug, Default, Facet)]
pub struct ModuleSnapshotDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub nam: String,
    #[facet(default)]
    pub cab: String,
    #[facet(default)]
    pub nam2: String,
    #[facet(default)]
    pub cab2: String,
    #[facet(default)]
    pub level_db: f32,
    #[facet(default)]
    pub level2_db: f32,
    #[facet(default)]
    pub drives: Vec<DriveSlotDef>,
    #[facet(default)]
    pub blocks: Vec<BlockChoiceDef>,
    #[facet(default)]
    pub modules: Vec<ModuleChoiceDef>,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
    #[facet(default)]
    pub macros: Vec<MacroResponseDef>,
}

/// A named sound for one module, with its snapshots (`modules.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct ModulePresetDef {
    #[facet(default)]
    pub module: String,
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub snapshots: Vec<ModuleSnapshotDef>,
}

/// `modules.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct ModuleLib {
    #[facet(default)]
    pub presets: Vec<ModulePresetDef>,
}

/// One variation of a Core (a rig preset).
#[derive(Clone, Debug, Default, Facet)]
pub struct PresetSnapshotDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub modules: Vec<ModuleChoiceDef>,
    #[facet(default)]
    pub blocks: Vec<BlockChoiceDef>,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
    #[facet(default)]
    pub level_db: f32,
    #[facet(default)]
    pub gain_bias_db: f32,
    #[facet(default)]
    pub macros: Vec<MacroValueDef>,
    #[facet(default)]
    pub frozen_nam: String,
    #[facet(default)]
    pub frozen: bool,
}

/// A Core: a composition of module presets, with snapshots (`presets.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct RigPresetDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub snapshots: Vec<PresetSnapshotDef>,
}

/// `presets.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct PresetLib {
    #[facet(default)]
    pub presets: Vec<RigPresetDef>,
}

/// A shared sound made of picks (`tones.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct ToneDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub rig_preset: String,
    #[facet(default)]
    pub snapshot: String,
    #[facet(default)]
    pub preset: String,
    #[facet(default)]
    pub preset2: String,
    #[facet(default)]
    pub modules: Vec<ModuleChoiceDef>,
    #[facet(default)]
    pub blocks: Vec<BlockChoiceDef>,
    #[facet(default)]
    pub drives: Vec<DriveSlotDef>,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
    #[facet(default)]
    pub level_db: f32,
    #[facet(default)]
    pub macros: Vec<MacroValueDef>,
}

/// `tones.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct ToneLib {
    #[facet(default)]
    pub tones: Vec<ToneDef>,
}

/// One capture of a drive pedal.
#[derive(Clone, Debug, Default, Facet)]
pub struct DriveOptionDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub nam: String,
    #[facet(default)]
    pub level_db: f32,
}

/// A drive pedal and its captures (`drive-presets.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct DrivePresetDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub options: Vec<DriveOptionDef>,
}

/// `drive-presets.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct DriveLib {
    #[facet(default)]
    pub presets: Vec<DrivePresetDef>,
}

/// A switch's action for a song or a part.
#[derive(Clone, Debug, Default, Facet)]
pub struct SwitchActionDef {
    #[facet(default)]
    pub switch: u32,
    #[facet(default)]
    pub action: String,
}

/// A stack's patches for a song.
#[derive(Clone, Debug, Default, Facet)]
pub struct StackDefaultDef {
    #[facet(default)]
    pub stack: String,
    #[facet(default)]
    pub patch: String,
    #[facet(default)]
    pub patches: Vec<String>,
    #[facet(default)]
    pub momentary: bool,
    #[facet(default)]
    pub no_rotate: bool,
}

/// What a part of a song recalls.
#[derive(Clone, Debug, Default, Facet)]
pub struct PartRecallDef {
    #[facet(default)]
    pub part: String,
    #[facet(default)]
    pub profile: String,
    #[facet(default)]
    pub patch: String,
    #[facet(default)]
    pub stack: String,
    #[facet(default)]
    pub preset: String,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
    #[facet(default)]
    pub section: String,
    #[facet(default)]
    pub stack_defaults: Vec<StackDefaultDef>,
    #[facet(default)]
    pub profile_switches: bool,
    #[facet(default)]
    pub switch_actions: Vec<SwitchActionDef>,
    #[facet(default)]
    pub repeat_of: String,
}

/// A song's edits to a profile patch.
#[derive(Clone, Debug, Default, Facet)]
pub struct SongPatchOverridesDef {
    #[facet(default)]
    pub patch: String,
    #[facet(default)]
    pub overrides: Vec<OverrideDef>,
}

/// A song's own version of a profile's patch.
#[derive(Clone, Debug, Default, Facet)]
pub struct SongPatchVersionDef {
    #[facet(default)]
    pub profile: String,
    #[facet(default)]
    pub patch: PatchDef,
}

/// One song (`songs.styx`).
#[derive(Clone, Debug, Default, Facet)]
pub struct SongDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub key: String,
    #[facet(default)]
    pub bpm: u32,
    #[facet(default)]
    pub stack: usize,
    #[facet(default)]
    pub parts: Vec<String>,
    #[facet(default)]
    pub stack_defaults: Vec<StackDefaultDef>,
    #[facet(default)]
    pub part_recalls: Vec<PartRecallDef>,
    #[facet(default)]
    pub profile: String,
    #[facet(default)]
    pub start_part: String,
    #[facet(default)]
    pub start_patch: String,
    #[facet(default)]
    pub patches: Vec<PatchDef>,
    #[facet(default)]
    pub switch_actions: Vec<SwitchActionDef>,
    #[facet(default)]
    pub patch_overrides: Vec<SongPatchOverridesDef>,
    #[facet(default)]
    pub patch_versions: Vec<SongPatchVersionDef>,
}

/// `songs.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct SongLib {
    #[facet(default)]
    pub songs: Vec<SongDef>,
}

/// A song in a setlist.
#[derive(Clone, Debug, Default, Facet)]
pub struct SetlistEntryDef {
    #[facet(default)]
    pub song: String,
    #[facet(default)]
    pub key: String,
    #[facet(default)]
    pub bpm: u32,
    #[facet(default)]
    pub start: String,
}

/// One setlist.
#[derive(Clone, Debug, Default, Facet)]
pub struct SetlistDef {
    #[facet(default)]
    pub name: String,
    #[facet(default)]
    pub date: String,
    #[facet(default)]
    pub event: String,
    #[facet(default)]
    pub title: String,
    #[facet(default)]
    pub profile: String,
    #[facet(default)]
    pub entries: Vec<SetlistEntryDef>,
}

/// `setlists.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct SetlistLib {
    #[facet(default)]
    pub setlists: Vec<SetlistDef>,
}

/// A CC that loads a slot directly.
#[derive(Clone, Debug, Default, Facet)]
pub struct DirectCcDef {
    #[facet(default)]
    pub cc: u32,
    #[facet(default)]
    pub slot: u32,
}

/// `midi.styx`: the foot controller.
#[derive(Clone, Debug, Default, Facet)]
pub struct MidiMapDef {
    #[facet(default)]
    pub tap_ccs: Vec<u32>,
    #[facet(default)]
    pub tap_notes: Vec<u32>,
    #[facet(default)]
    pub direct: Vec<DirectCcDef>,
    #[facet(default)]
    pub led_output: String,
}

/// A keyboard shortcut.
#[derive(Clone, Debug, Default, Facet)]
pub struct KeyBindingDef {
    #[facet(default)]
    pub keys: String,
    #[facet(default)]
    pub action: String,
}

/// `keymap.styx`.
#[derive(Clone, Debug, Default, Facet)]
pub struct KeymapDef {
    #[facet(default)]
    pub bindings: Vec<KeyBindingDef>,
}
