//! Signal's window, played live by an agent (`signal_live.*`,
//! docs/signal/mcp.md): the set open in the window and its songs, where the
//! set is (a song and a section of it, as the pedal steps them), the cue
//! sheet (each song's sections and the patch each plays, Signal's own
//! `cues.json`), the rig loaded or not, and the patch playing.
//!
//! The values here are what the window shows; [`LiveAction::check`] is each
//! action's rule against them, answering what to do ([`Checked`]: the song,
//! section or patch it names, found) or why not ([`LiveError`]). The window
//! (`signal-assembly`'s `Desktop`) does it.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The `kind` Signal's window gives itself in a control socket's list of
/// windows (its `hello`): how an agent's server tells the window, which
/// serves `signal_live.*`, from a headless Signal, which serves a song's
/// session.
pub const WINDOW_KIND: &str = "signal-window";

/// The most cues one song may have.
pub const MOST_CUES: usize = 64;

/// A song of the set or a section of a song: its number (from 1, in order)
/// or its name (any case; a name that is all digits and names nothing is
/// read as a number).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Pick {
    Number(u32),
    Name(String),
}

/// A section of a song and the patch it plays (a patch's name or id, any
/// case): a line of the cue sheet.
///
/// A section's name is the song document's; its second, third… of that
/// name is `"<name> (2)"`. Patch changes fire as the followed show plays
/// into each section (and each turn of an alternation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub section: String,
    pub patch: String,
    /// Inside the section, every `every` bars the next of `patch` and
    /// `with` plays, round and round from `patch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate: Option<Alternate>,
}

/// Patches taking turns inside a section, every so many bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Alternate {
    /// Bars each plays (at least 1).
    pub every: u32,
    /// The patches after the cue's own, in turn (names or ids).
    pub with: Vec<String>,
}

/// One change to a song's cues, its sections numbered from 1 (as
/// [`LiveAction::GetCues`] numbers them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum CueEdit {
    /// Section `section` plays `patch` (its name or id).
    SetPatch { section: u32, patch: String },
    /// Section `section` called `name`.
    Rename { section: u32, name: String },
    /// A section `section` playing `patch` added, numbered `at` once added
    /// (none: at the end).
    Add {
        #[serde(default)]
        at: Option<u32>,
        section: String,
        patch: String,
    },
    /// Section `section` taken out.
    Delete { section: u32 },
    /// Section `section` moved to be number `to`.
    Move { section: u32, to: u32 },
    /// Inside section `section`, its patch and `with` take turns every
    /// `every` bars, starting with its own (`every` none: its one patch
    /// throughout again). She's American's verses: `{every: 2, with:
    /// ["Funk"]}` on a verse playing Ambient.
    Alternate {
        section: u32,
        #[serde(default)]
        every: Option<u32>,
        #[serde(default)]
        with: Vec<String>,
    },
}

/// One change to a song's overrides of its profile's sounds, or a read of
/// them. `scene` is a patch of the profile playing (its name or id), for
/// that scene alone; none: song-wide (every scene, while the song is on).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum OverrideChange {
    /// What the song overrides, song-wide and scene by scene.
    List,
    /// Block `block`'s parameter `param` to `value`.
    Set {
        #[serde(default)]
        scene: Option<String>,
        block: String,
        param: String,
        value: f64,
    },
    /// Block `block` on or off (`on` none: as the profile has it again).
    Bypass {
        #[serde(default)]
        scene: Option<String>,
        block: String,
        #[serde(default)]
        on: Option<bool>,
    },
    /// Back to the profile's: one parameter (`block` and `param`), one
    /// block (`block`), or everything of the scene (or the song-wide).
    Revert {
        #[serde(default)]
        scene: Option<String>,
        #[serde(default)]
        block: Option<String>,
        #[serde(default)]
        param: Option<String>,
    },
    /// The profile the song plays (none: whichever is loaded).
    Profile {
        #[serde(default)]
        profile: Option<String>,
    },
}

impl OverrideChange {
    /// The scene it names, if any.
    #[must_use]
    pub fn scene(&self) -> Option<&str> {
        match self {
            OverrideChange::Set { scene, .. } | OverrideChange::Bypass { scene, .. } | OverrideChange::Revert { scene, .. } => {
                scene.as_deref()
            }
            OverrideChange::List | OverrideChange::Profile { .. } => None,
        }
    }

    /// Its names given and its value a number.
    fn checked(&self) -> Result<(), LiveError> {
        match self {
            OverrideChange::Set { block, param, value, .. } => {
                named("a block", block)?;
                named("a parameter", param)?;
                if !value.is_finite() {
                    return Err(LiveError::BadProfile {
                        why: format!("{value} isn't a value"),
                    });
                }
            }
            OverrideChange::Bypass { block, .. } => {
                named("a block", block)?;
            }
            OverrideChange::Revert { block, param, .. } => {
                if param.is_some() && block.is_none() {
                    return Err(LiveError::BadProfile {
                        why: "a parameter is reverted on a block: give `block` too".into(),
                    });
                }
            }
            OverrideChange::Profile { profile: Some(profile) } => {
                named("a profile", profile)?;
            }
            OverrideChange::List | OverrideChange::Profile { profile: None } => {}
        }
        Ok(())
    }
}

/// What an agent does with Signal's window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LiveAction {
    /// The window now: the set's songs (number, title, sections), where the
    /// set is (song, section and its patch), the rig (loaded or not, its
    /// profile and device) and the patch playing.
    GetState,
    /// A profile's stacks and their patches (each one's name and id) and
    /// switches (none: the one the rig plays, or will on Load, and the
    /// patch playing).
    GetProfile {
        #[serde(default)]
        profile: Option<String>,
    },
    /// A song's cues: its sections in order and the patch each plays (none:
    /// the song the set is on).
    GetCues {
        #[serde(default)]
        song: Option<Pick>,
    },
    /// Go to a song of the set (its number or title) and play its first
    /// section's patch.
    ChooseSong { song: Pick },
    /// One section on (or `back`), as the pedal's step switch: past a song's
    /// last section is the next song's first.
    StepSection {
        #[serde(default)]
        back: bool,
    },
    /// Go to a section of a song (none: the song the set is on), by its
    /// number or name (`nth`: which of that name, from 1), and play its
    /// patch.
    GoToSection {
        #[serde(default)]
        song: Option<Pick>,
        section: Pick,
        #[serde(default)]
        nth: Option<u32>,
    },
    /// Play a patch of the loaded rig now, by its name or id (`stack/patch`
    /// or the patch's own id), as a press on the screen would.
    PlayPatch { patch: String },
    /// Load the rig (the sound card opens and the profile plays), as Load.
    LoadRig,
    /// Unload the rig (the sound stops), as Unload.
    UnloadRig,
    /// Play the rig from a MIDI input of this computer (its name in the
    /// state's `keyboards`), or not; kept.
    PlayFrom { port: String, on: bool },
    /// The audio interfaces plugged in, and the one the rigs play through.
    GetInterfaces,
    /// Play the rigs through an audio interface (its name in
    /// `get_interfaces`), from now and at the next start.
    PlayThrough { interface: String },
    /// Change one section of a song's cues (its patch, its name, one
    /// added, taken out or moved), saved to the cue sheet (`cues.json` in
    /// Signal's home, the file before it kept). Other songs' are left.
    EditCues { song: Pick, edit: CueEdit },
    /// A song's overrides of its profile's sounds (none: the song the set
    /// is on), kept with it in the cue sheet: read, set or reverted, song-
    /// wide or for one scene; heard now when the song is on.
    SongOverride {
        #[serde(default)]
        song: Option<Pick>,
        change: OverrideChange,
    },
    /// Rewrite one song's cues whole (a song with none yet, or all of it
    /// at once): every section in order and the patch it plays, saved as
    /// an edit is. Other songs' are left.
    SetSongCues { song: Pick, cues: Vec<Cue> },
    /// A song's patch changes as the followed show plays them (none: the
    /// song the set is on): each change point in time order, its section
    /// (and which of that name), its bar and second in the song, and the
    /// patch, from the song document's sections and the cue sheet.
    GetChanges {
        #[serde(default)]
        song: Option<Pick>,
    },
    /// Profile `profile` (made when there's none) gets patch `patch` on
    /// stack `stack` (made when there's none, coloured `colour`): profile
    /// `from.profile`'s patch `from.patch` (name or id), copied whole with
    /// its blocks and macros, then each module preset of `modules`
    /// (`"<module>/<preset>"`, Signal's library: `"Time/Rhythmic ·
    /// Eighth"`) laid on it. A patch of that name on the stack is replaced.
    /// A profile the rig plays is loaded again.
    ///
    /// The module presets are kept as links: laid on the patch again each
    /// time the profile is read, so a better preset improves every patch
    /// that links it. `simple`: gate → captures → reverb → delay → chorus,
    /// compressors and limiters bypassed. `bypass`: these blocks (ids)
    /// bypassed too.
    ProfilePutPatch {
        profile: String,
        stack: String,
        patch: String,
        from: PatchFrom,
        #[serde(default)]
        modules: Vec<String>,
        #[serde(default)]
        colour: Option<String>,
        #[serde(default)]
        simple: bool,
        #[serde(default)]
        bypass: Vec<String>,
    },
    /// Every patch of profile `profile` made simple: gate → captures →
    /// reverb → delay → chorus, every compressor and limiter bypassed.
    ProfileSimplify { profile: String },
    /// Profile `profile`'s patch `patch` played `gain_db` louder or quieter
    /// at its output (its last lane's gain): matching patches' levels.
    ProfileSetLevel { profile: String, patch: String, gain_db: f64 },
    /// Profile `profile` checked for a show, every patch: a delay, reverb
    /// or chorus all wet, feedback near runaway, a compressor or limiter
    /// on, a delay in ms that isn't a slap, two amps at once; each patch's
    /// links and captures.
    ProfileCheck { profile: String },
    /// A module preset saved to Signal's library (`presets/modules/<module>/
    /// <preset>.json`, over one of that name): blocks `blocks` (ids) of
    /// profile `from.profile`'s patch `from.patch`, each with `set`'s values
    /// (`{block: {param: value}}`) and `on` (`{block: true|false}`) laid on.
    ModulePresetSave {
        module: String,
        preset: String,
        from: PatchFrom,
        blocks: Vec<String>,
        #[serde(default)]
        set: alloc::collections::BTreeMap<String, alloc::collections::BTreeMap<String, f64>>,
        #[serde(default)]
        on: alloc::collections::BTreeMap<String, bool>,
    },
    /// Module `module`'s preset `preset` named `to` (refused when `to` is
    /// taken).
    ModulePresetRename { module: String, preset: String, to: String },
    /// Module `module`'s preset `preset` deleted (its file kept aside).
    ModulePresetDelete { module: String, preset: String },
    /// A new profile `profile`, from `from` (the factory rig, empty, or a
    /// copy of a profile), kept beside the others (refused when the name is
    /// taken). Build's New profile.
    ProfileNew { profile: String, from: NewProfileFrom },
    /// A module preset of the library changed: block `block`'s values
    /// `params` laid on, and on or off (`on`); saved over itself.
    ModulePresetSet {
        module: String,
        preset: String,
        block: String,
        #[serde(default)]
        params: alloc::collections::BTreeMap<String, f64>,
        #[serde(default)]
        on: Option<bool>,
    },
    /// Profile `profile`'s footswitches: up to five on the main row (tapped)
    /// and five on the hold row, each a stack's name, `tap`, `tuner`,
    /// `song`, `toggle <name>=<block>` or `` (none).
    ProfileSetSwitches {
        profile: String,
        main: Vec<String>,
        #[serde(default)]
        hold: Vec<String>,
    },
    /// Profile `profile`'s stack `stack` taken away, or only its patch
    /// `patch`.
    ProfileRemove {
        profile: String,
        stack: String,
        #[serde(default)]
        patch: Option<String>,
    },
    /// Profile `profile` built as the screen's Build view builds it: one
    /// edit of its stacks and patches ([`StackEdit`]), with that edit's rule.
    /// Stacks and patches are named by name or id.
    ProfileEdit { profile: String, edit: StackEdit },
    /// The rig plays profile `profile` (loaded in place of the one playing,
    /// and remembered for the next start), as the rig chooser does.
    ChooseRig { profile: String },
    /// The playing patch's macros (the macro bar's knobs, in its order):
    /// each one's name, where it is (0 to 1) and the block parameters it
    /// moves, each between the values it takes at 0 and at 1.
    GetMacros,
    /// Turn macro `name` (any case) of the playing patch to `value` (0 to
    /// 1), as the macro bar does: every parameter it moves, on the rig and
    /// saved in the profile.
    // `set_live_macro`: a bare `set_macro` is the chain's (`effects`), a
    // macro's value kept in the document; this one moves it live.
    #[serde(rename = "set_live_macro")]
    SetMacro { name: String, value: f64 },
    /// The tempo the rig's synced delays play at and where it came from
    /// (the followed show's, else the song document's tempo map at the
    /// section the set is on), and the playing patch's synced delays: each
    /// one's note value and time.
    GetTempo,
    /// Automated patch changes on or off (none: read them), as the top
    /// bar's switch. Off, no programmed change fires; back on, nothing
    /// plays until the next change point, unless `now`: the current
    /// section's patch at once. A patch played by hand holds until the
    /// next change point either way.
    AutoPatches {
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        now: bool,
    },
}

/// Where a profile's new patch comes from: a profile and its patch (name
/// or id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PatchFrom {
    pub profile: String,
    pub patch: String,
}

/// What a footswitch does, as [`LiveAction::ProfileSetSwitches`] says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchSays {
    Empty,
    Stack(String),
    Tap,
    Tuner,
    Song,
    Toggle { name: String, block: String },
}

/// A footswitch as words say it: a stack's name, `tap`, `tuner`, `song`,
/// `toggle <name>=<block>` or blank.
///
/// # Errors
///
/// A toggle with no block.
pub fn switch_says(words: &str) -> Result<SwitchSays, LiveError> {
    let words = words.trim();
    let lower = words.to_ascii_lowercase();
    Ok(match lower.as_str() {
        "" | "empty" | "none" => SwitchSays::Empty,
        "tap" | "tap tempo" => SwitchSays::Tap,
        "tuner" => SwitchSays::Tuner,
        "song" => SwitchSays::Song,
        _ if lower.starts_with("toggle ") => {
            let (name, block) = words["toggle ".len()..].split_once('=').ok_or_else(|| LiveError::BadProfile {
                why: format!("{words:?}: a toggle is `toggle <name>=<block>`"),
            })?;
            SwitchSays::Toggle {
                name: name.trim().to_string(),
                block: block.trim().to_string(),
            }
        }
        _ => SwitchSays::Stack(words.to_string()),
    })
}

/// The rig, as the window has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "rig", rename_all = "snake_case")]
pub enum Rig {
    /// Nothing plays (`failed`: why the last Load didn't start one).
    Unloaded {
        #[serde(default)]
        failed: Option<String>,
    },
    /// A controller's Load sent to the device, not answered yet.
    Asked,
    /// The profile `profile` plays on `device`.
    Playing { profile: String, device: String },
}

/// A patch of the profile: the stack it's on, its rig id (`stack/patch`)
/// and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PatchName {
    pub stack: String,
    pub id: String,
    pub name: String,
}

/// Where the set is: song `song` (from 0, in the set's order), its section
/// `cue` (from 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct At {
    pub song: usize,
    pub cue: usize,
}

/// The window as the rules see it.
#[derive(Debug, Clone, Copy)]
pub struct Window<'a> {
    /// The set's songs, in order (none: no set open).
    pub songs: &'a [String],
    pub at: Option<At>,
    pub rig: &'a Rig,
    /// The profile's patches (the one playing, else the one Load plays).
    pub patches: &'a [PatchName],
    /// The playing patch's macros, by name, in the bar's order.
    pub macros: &'a [String],
    /// The MIDI inputs the rig could be played from.
    pub ports: &'a [String],
    /// The interfaces it could play through (for [`LiveAction::PlayThrough`];
    /// a look at the computer's devices takes a moment).
    pub interfaces: &'a [String],
}

/// What an action, checked, is to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    /// A read of the window (state or profile): nothing changes.
    Read,
    /// Song `0`'s cues read.
    Cues(usize),
    /// Song `0`'s patch changes read.
    Changes(usize),
    /// The tempo read.
    Tempo,
    /// Go to song `0`'s first section.
    Song(usize),
    /// Go to this place.
    Section(At),
    /// One section on, or back.
    Step {
        back: bool,
    },
    /// Play patch `0` of [`Window::patches`].
    Patch(usize),
    Load,
    Unload,
    /// This input of [`Window::ports`] played from, or not.
    PlayFrom {
        port: String,
        on: bool,
    },
    /// The interfaces read.
    Interfaces,
    /// This one of [`Window::interfaces`] played through.
    PlayThrough(String),
    /// Song `song`'s cues changed by `edit` (none: replaced whole), to
    /// `cues`, checked.
    SetCues {
        song: usize,
        edit: Option<CueEdit>,
        cues: Vec<Cue>,
    },
    /// Auto patches turned `on` (none: read), the current section's patch
    /// played `now`.
    Auto {
        on: Option<bool>,
        now: bool,
    },
    /// A profile read (none: the one playing).
    Profile(Option<String>),
    /// A profile changed, its names checked (the switches read).
    EditProfile(LiveAction),
    /// The rig to play this profile.
    Rig(String),
    /// The playing patch's macros read.
    Macros,
    /// Macro `0` of [`Window::macros`] to `1`.
    Macro(usize, f64),
    /// Song `song`'s overrides changed (or read) by `change`, its scene
    /// patch `scene` of [`Window::patches`] (none: song-wide).
    Overrides {
        song: usize,
        scene: Option<usize>,
        change: OverrideChange,
    },
}

/// Why an action of the window's isn't done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LiveError {
    #[error("no set is open in Signal's window: open one on its Overview")]
    NoSetOpen,
    #[error("the set has no song {song}; its songs: {}", songs.join(", "))]
    NoSuchSong { song: String, songs: Vec<String> },
    #[error("{song} has no sections on the cue sheet: signal_live.set_song_cues gives it some")]
    NoSections { song: String },
    #[error("{song} has no section {section}; its sections: {}", sections.join(", "))]
    NoSuchSection {
        song: String,
        section: String,
        sections: Vec<String>,
    },
    #[error("the profile has no patch {patch}; its patches: {}", patches.join(", "))]
    NoSuchPatch { patch: String, patches: Vec<String> },
    #[error("no rig is loaded: signal_live.load_rig loads it")]
    NoRig,
    #[error("the rig is loaded already ({profile}): signal_live.unload_rig first to load it again")]
    AlreadyLoaded { profile: String },
    #[error("a Load is on its way to the device: read signal_live.get_state again")]
    Loading,
    #[error("the rig didn't start: {why}")]
    RigFailed { why: String },
    #[error("those cues won't do: {why}")]
    BadCues { why: String },
    #[error("it wasn't saved: {why}")]
    NotSaved { why: String },
    #[error("the profile can't be changed so: {why}")]
    BadProfile { why: String },
    #[error("the playing patch has no macro {name}; its macros: {}", macros.join(", "))]
    NoSuchMacro { name: String, macros: Vec<String> },
    #[error("a macro goes from 0 to 1, not {value}")]
    MacroValue { value: String },
    #[error("there's no MIDI input {port}; those there are: {}", ports.join(", "))]
    NoSuchPort { port: String, ports: Vec<String> },
    #[error("there's no audio interface {interface} to choose here; those there are: {}", interfaces.join(", "))]
    NoSuchInterface { interface: String, interfaces: Vec<String> },
    #[error("Signal's window didn't answer in time (is it frozen, or closing?)")]
    WindowBusy,
}

impl LiveAction {
    /// The action's rule in `window`: what it is to do, every song, section
    /// and patch it names found, or why it won't. `cues_of` gives a song's
    /// cues by its title.
    ///
    /// # Errors
    ///
    /// What the window lacks for it: a set, a song, a section, a patch, a
    /// rig (or one already loaded), or cues that won't do.
    pub fn check(&self, window: Window<'_>, cues_of: &dyn Fn(&str) -> Vec<Cue>) -> Result<Checked, LiveError> {
        match self {
            LiveAction::GetState => Ok(Checked::Read),
            LiveAction::GetTempo => Ok(Checked::Tempo),
            LiveAction::GetProfile { profile } => Ok(Checked::Profile(
                profile.as_ref().map(|name| name.trim().to_string()).filter(|name| !name.is_empty()),
            )),
            LiveAction::ProfilePutPatch {
                profile,
                stack,
                patch,
                from,
                modules,
                ..
            } => {
                named("a profile", profile)?;
                named("a stack", stack)?;
                named("a patch", patch)?;
                named("the profile it's from", &from.profile)?;
                named("the patch it's from", &from.patch)?;
                if let Some(bad) = modules.iter().find(|each| !each.contains('/')) {
                    return Err(LiveError::BadProfile {
                        why: format!("{bad:?}: a module preset is `<module>/<preset>`"),
                    });
                }
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileSetSwitches { profile, main, hold } => {
                named("a profile", profile)?;
                if main.len() > 5 || hold.len() > 5 {
                    return Err(LiveError::BadProfile {
                        why: "a row has five switches".to_string(),
                    });
                }
                for each in main.iter().chain(hold) {
                    switch_says(each)?;
                }
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileSimplify { profile } | LiveAction::ProfileCheck { profile } => {
                named("a profile", profile)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileSetLevel { profile, patch, gain_db } => {
                named("a profile", profile)?;
                named("a patch", patch)?;
                if !gain_db.is_finite() || gain_db.abs() > 24.0 {
                    return Err(LiveError::BadProfile {
                        why: format!("{gain_db} dB: a level is within ±24 dB"),
                    });
                }
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ModulePresetSave {
                module,
                preset,
                from,
                blocks,
                ..
            } => {
                named("a module", module)?;
                named("a preset", preset)?;
                named("the profile it's from", &from.profile)?;
                named("the patch it's from", &from.patch)?;
                if blocks.is_empty() {
                    return Err(LiveError::BadProfile {
                        why: "a module preset needs a block".to_string(),
                    });
                }
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ModulePresetRename { module, preset, to } => {
                named("a module", module)?;
                named("a preset", preset)?;
                named("its new name", to)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ModulePresetDelete { module, preset } => {
                named("a module", module)?;
                named("a preset", preset)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileNew { profile, from } => {
                named("a profile", profile)?;
                if let NewProfileFrom::CopyOf { profile: of } = from {
                    named("the profile copied", of)?;
                }
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ModulePresetSet { module, preset, block, .. } => {
                named("a module", module)?;
                named("a preset", preset)?;
                named("a block", block)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileRemove { profile, stack, .. } => {
                named("a profile", profile)?;
                named("a stack", stack)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ProfileEdit { profile, .. } => {
                named("a profile", profile)?;
                Ok(Checked::EditProfile(self.clone()))
            }
            LiveAction::ChooseRig { profile } => named("a profile", profile).map(|name| Checked::Rig(name.to_string())),
            LiveAction::GetCues { song } => song_or_here(window, song.as_ref()).map(Checked::Cues),
            LiveAction::GetChanges { song } => song_or_here(window, song.as_ref()).map(Checked::Changes),
            LiveAction::ChooseSong { song } => find_song(window.songs, song).map(Checked::Song),
            LiveAction::StepSection { back } => match window.songs.is_empty() {
                true => Err(LiveError::NoSetOpen),
                false => Ok(Checked::Step { back: *back }),
            },
            LiveAction::GoToSection { song, section, nth } => {
                let song = song_or_here(window, song.as_ref())?;
                let title = &window.songs[song];
                let cue = find_section(title, &cues_of(title), section, nth.unwrap_or(1))?;
                Ok(Checked::Section(At { song, cue }))
            }
            LiveAction::PlayPatch { patch } => match window.rig {
                Rig::Playing { .. } => find_patch(window.patches, patch).map(Checked::Patch),
                Rig::Asked => Err(LiveError::Loading),
                Rig::Unloaded { .. } => Err(LiveError::NoRig),
            },
            LiveAction::LoadRig => match window.rig {
                Rig::Playing { profile, .. } => Err(LiveError::AlreadyLoaded { profile: profile.clone() }),
                Rig::Asked => Err(LiveError::Loading),
                Rig::Unloaded { .. } => Ok(Checked::Load),
            },
            LiveAction::UnloadRig => match window.rig {
                Rig::Unloaded { .. } => Err(LiveError::NoRig),
                Rig::Asked | Rig::Playing { .. } => Ok(Checked::Unload),
            },
            LiveAction::PlayFrom { port, on } => match window.rig {
                Rig::Playing { .. } => {
                    let is_it = |each: &String| each.trim().eq_ignore_ascii_case(port.trim());
                    let there = window.ports.iter().find(|each| is_it(each)).ok_or_else(|| LiveError::NoSuchPort {
                        port: port.clone(),
                        ports: window.ports.to_vec(),
                    })?;
                    Ok(Checked::PlayFrom {
                        port: there.clone(),
                        on: *on,
                    })
                }
                Rig::Asked => Err(LiveError::Loading),
                Rig::Unloaded { .. } => Err(LiveError::NoRig),
            },
            LiveAction::GetInterfaces => Ok(Checked::Interfaces),
            LiveAction::PlayThrough { interface } => {
                let is_it = |each: &&String| each.trim().eq_ignore_ascii_case(interface.trim());
                let there = window.interfaces.iter().find(is_it).ok_or_else(|| LiveError::NoSuchInterface {
                    interface: interface.clone(),
                    interfaces: window.interfaces.to_vec(),
                })?;
                Ok(Checked::PlayThrough(there.clone()))
            }
            LiveAction::EditCues { song, edit } => {
                let song = find_song(window.songs, song)?;
                let edited = edit_cues(&window.songs[song], &cues_of(&window.songs[song]), edit)?;
                Ok(Checked::SetCues {
                    song,
                    edit: Some(edit.clone()),
                    cues: check_cues(&edited, window.patches)?,
                })
            }
            LiveAction::SongOverride { song, change } => {
                let song = song_or_here(window, song.as_ref())?;
                change.checked()?;
                let scene = change.scene().map(|scene| find_patch(window.patches, scene)).transpose()?;
                Ok(Checked::Overrides {
                    song,
                    scene,
                    change: change.clone(),
                })
            }
            LiveAction::AutoPatches { on, now } => Ok(Checked::Auto { on: *on, now: *now }),
            LiveAction::SetSongCues { song, cues } => {
                let song = find_song(window.songs, song)?;
                Ok(Checked::SetCues {
                    song,
                    edit: None,
                    cues: check_cues(cues, window.patches)?,
                })
            }
            LiveAction::GetMacros => Ok(Checked::Macros),
            LiveAction::SetMacro { name, value } => {
                if !(0.0..=1.0).contains(value) {
                    return Err(LiveError::MacroValue { value: value.to_string() });
                }
                let at = window
                    .macros
                    .iter()
                    .position(|each| each.trim().eq_ignore_ascii_case(name.trim()))
                    .ok_or_else(|| LiveError::NoSuchMacro {
                        name: name.clone(),
                        macros: window.macros.to_vec(),
                    })?;
                Ok(Checked::Macro(at, *value))
            }
        }
    }
}

/// `name`, trimmed, when it isn't blank.
/// What a new profile starts from (Build's New profile).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewProfileFrom {
    /// The factory rig (the worship guitar).
    Factory,
    /// The layout's modules, one stack with one empty patch.
    Empty,
    /// A copy of profile `profile`.
    CopyOf { profile: String },
}

/// One edit of a profile's stacks and patches, as an agent asks it
/// (`signal_performance::ProfileEdit`, by names): the Build view's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "edit")]
pub enum StackEdit {
    RenameProfile {
        name: String,
    },
    /// A stack, last, with one empty patch.
    NewStack {
        name: String,
        #[serde(default)]
        colour: Option<String>,
    },
    RenameStack {
        stack: String,
        name: String,
    },
    /// A copy of `stack`, every patch of it, named `name`, just after it.
    DuplicateStack {
        stack: String,
        name: String,
    },
    DeleteStack {
        stack: String,
    },
    /// To place `to` (0 first).
    MoveStack {
        stack: String,
        to: usize,
    },
    /// A patch, last in `stack`: empty, or a copy of `copy_of` (a patch of
    /// this profile, `stack/patch` or a patch's name in `stack`).
    NewPatch {
        stack: String,
        name: String,
        #[serde(default)]
        copy_of: Option<String>,
    },
    RenamePatch {
        stack: String,
        patch: String,
        name: String,
    },
    DeletePatch {
        stack: String,
        patch: String,
    },
    /// Moved (or, `copy`, copied) into stack `into` at place `to`.
    MovePatch {
        stack: String,
        patch: String,
        into: String,
        to: usize,
        #[serde(default)]
        copy: bool,
    },
    /// The patch stack `stack` plays when it's chosen.
    OpensOn {
        stack: String,
        patch: String,
    },
}

fn named<'a>(what: &str, name: &'a str) -> Result<&'a str, LiveError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(LiveError::BadProfile {
            why: format!("{what} needs a name"),
        });
    }
    Ok(name)
}

/// The song `pick` names, else the one the set is on.
fn song_or_here(window: Window<'_>, pick: Option<&Pick>) -> Result<usize, LiveError> {
    match pick {
        Some(pick) => find_song(window.songs, pick),
        None if window.songs.is_empty() => Err(LiveError::NoSetOpen),
        None => Ok(window.at.map_or(0, |at| at.song.min(window.songs.len() - 1))),
    }
}

/// The song of `songs` that `pick` names.
///
/// # Errors
///
/// No set open, or no such song (the set's songs named).
pub fn find_song(songs: &[String], pick: &Pick) -> Result<usize, LiveError> {
    if songs.is_empty() {
        return Err(LiveError::NoSetOpen);
    }
    let names: Vec<&str> = songs.iter().map(String::as_str).collect();
    find(&names, pick, 1).ok_or_else(|| LiveError::NoSuchSong {
        song: said(pick),
        songs: songs.iter().enumerate().map(|(at, title)| format!("{} {title}", at + 1)).collect(),
    })
}

/// The section of song `song`'s `cues` that `pick` names (`nth` of that
/// name, from 1).
///
/// # Errors
///
/// The song has no cues, or no such section (its sections named).
pub fn find_section(song: &str, cues: &[Cue], pick: &Pick, nth: u32) -> Result<usize, LiveError> {
    if cues.is_empty() {
        return Err(LiveError::NoSections { song: song.to_string() });
    }
    let names: Vec<&str> = cues.iter().map(|cue| cue.section.as_str()).collect();
    find(&names, pick, nth.max(1)).ok_or_else(|| LiveError::NoSuchSection {
        song: song.to_string(),
        section: match (pick, nth) {
            (Pick::Name(name), nth) if nth > 1 => format!("{name} {nth}"),
            _ => said(pick),
        },
        sections: cues
            .iter()
            .enumerate()
            .map(|(at, cue)| format!("{} {}", at + 1, cue.section))
            .collect(),
    })
}

/// The patch of `patches` named `wanted`: its rig id, its own id (after the
/// stack's) or its name, any case.
///
/// # Errors
///
/// No such patch (the profile's named).
pub fn find_patch(patches: &[PatchName], wanted: &str) -> Result<usize, LiveError> {
    let wanted = wanted.trim();
    let own_id = |patch: &PatchName| patch.id.rsplit_once('/').map_or(patch.id.clone(), |(_, id)| id.to_string());
    patches
        .iter()
        .position(|patch| patch.id.eq_ignore_ascii_case(wanted) || patch.name.eq_ignore_ascii_case(wanted))
        .or_else(|| patches.iter().position(|patch| own_id(patch).eq_ignore_ascii_case(wanted)))
        .ok_or_else(|| LiveError::NoSuchPatch {
            patch: wanted.to_string(),
            patches: patches.iter().map(|patch| patch.name.clone()).collect(),
        })
}

/// `cues` as a song's cue sheet takes them: trimmed, each with a section and
/// a patch the profile has (`patches`; none known: any), at most
/// [`MOST_CUES`].
///
/// # Errors
///
/// Too many, a blank section or patch, or a patch the profile lacks.
pub fn check_cues(cues: &[Cue], patches: &[PatchName]) -> Result<Vec<Cue>, LiveError> {
    if cues.len() > MOST_CUES {
        return Err(LiveError::BadCues {
            why: format!("{} cues; a song has at most {MOST_CUES}", cues.len()),
        });
    }
    cues.iter()
        .enumerate()
        .map(|(at, cue)| {
            let (section, patch) = (cue.section.trim(), cue.patch.trim());
            if section.is_empty() || patch.is_empty() {
                return Err(LiveError::BadCues {
                    why: format!("cue {} needs a section and a patch", at + 1),
                });
            }
            if !patches.is_empty() {
                find_patch(patches, patch)?;
            }
            let alternate = match &cue.alternate {
                Some(rule) => {
                    let with: Vec<String> = rule
                        .with
                        .iter()
                        .map(|each| each.trim().to_string())
                        .filter(|each| !each.is_empty())
                        .collect();
                    if rule.every == 0 || with.is_empty() {
                        return Err(LiveError::BadCues {
                            why: format!("cue {}'s alternation needs every ≥ 1 bar and another patch", at + 1),
                        });
                    }
                    if !patches.is_empty() {
                        for each in &with {
                            find_patch(patches, each)?;
                        }
                    }
                    Some(Alternate { every: rule.every, with })
                }
                None => None,
            };
            Ok(Cue {
                section: section.to_string(),
                patch: patch.to_string(),
                alternate,
            })
        })
        .collect()
}

/// Song `song`'s `cues` with `edit` made.
///
/// # Errors
///
/// A section number the song doesn't have (its sections named), or a
/// place to add or move to past its end.
pub fn edit_cues(song: &str, cues: &[Cue], edit: &CueEdit) -> Result<Vec<Cue>, LiveError> {
    let mut cues = cues.to_vec();
    let at = |section: u32, cues: &[Cue]| {
        (section as usize)
            .checked_sub(1)
            .filter(|at| *at < cues.len())
            .ok_or_else(|| LiveError::NoSuchSection {
                song: song.to_string(),
                section: section.to_string(),
                sections: cues
                    .iter()
                    .enumerate()
                    .map(|(at, cue)| format!("{} {}", at + 1, cue.section))
                    .collect(),
            })
    };
    let place = |to: u32, most: usize| {
        (to as usize)
            .checked_sub(1)
            .filter(|to| *to <= most)
            .ok_or_else(|| LiveError::BadCues {
                why: format!("there's no place {to}: from 1 to {}", most + 1),
            })
    };
    match edit {
        CueEdit::SetPatch { section, patch } => {
            let at = at(*section, &cues)?;
            cues[at].patch = patch.clone();
        }
        CueEdit::Rename { section, name } => {
            let at = at(*section, &cues)?;
            cues[at].section = name.clone();
        }
        CueEdit::Add { at: to, section, patch } => {
            let to = match to {
                Some(to) => place(*to, cues.len())?,
                None => cues.len(),
            };
            cues.insert(
                to,
                Cue {
                    section: section.clone(),
                    patch: patch.clone(),
                    alternate: None,
                },
            );
        }
        CueEdit::Delete { section } => {
            let at = at(*section, &cues)?;
            cues.remove(at);
        }
        CueEdit::Alternate { section, every, with } => {
            let at = at(*section, &cues)?;
            cues[at].alternate = every.map(|every| Alternate { every, with: with.clone() });
        }
        CueEdit::Move { section, to } => {
            let from = at(*section, &cues)?;
            let to = place(*to, cues.len() - 1)?;
            let cue = cues.remove(from);
            cues.insert(to, cue);
        }
    }
    Ok(cues)
}

/// Which of `names` `pick` names: a number from 1, else the `nth` (from 1)
/// of that name in any case, else a name of digits read as a number.
fn find(names: &[&str], pick: &Pick, nth: u32) -> Option<usize> {
    let numbered = |number: u32| (number as usize).checked_sub(1).filter(|at| *at < names.len());
    match pick {
        Pick::Number(number) => numbered(*number),
        Pick::Name(name) => {
            let name = name.trim();
            names
                .iter()
                .enumerate()
                .filter(|(_, each)| each.trim().eq_ignore_ascii_case(name))
                .nth(nth.saturating_sub(1) as usize)
                .map(|(at, _)| at)
                .or_else(|| name.parse().ok().and_then(numbered))
        }
    }
}

fn said(pick: &Pick) -> String {
    match pick {
        Pick::Number(number) => number.to_string(),
        Pick::Name(name) => name.clone(),
    }
}

#[cfg(test)]
mod tests;
