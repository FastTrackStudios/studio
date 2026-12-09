//! The lighting effect library as actions, so a person or an agent can
//! list, read, write and extend it with `studio do`, without rebuilding.
//!
//! Effects and MAtricks presets are Luau files (see
//! `light-effect-library`): an effect returns `recipe`, `phaser` or
//! `frame`; a preset returns only `matricks`. The library is the shipped
//! files with the user's folder over them; writing goes to the user's
//! folder, and a file that doesn't load is refused with its line, never
//! saved over the version playing.
//!
//! | action | what it does |
//! |---|---|
//! | `list_effect_files` | every effect: name, family, note, kind, params, Ignition tags, portability, its last error |
//! | `read_effect_file` | one effect's source |
//! | `create_effect_file` | a new effect (refused if the name is taken) |
//! | `update_effect_file` | a new version of one (shipped or the user's) |
//! | `list_matricks_presets` | every MAtricks preset |
//! | `read_matricks_preset` | one preset's source |
//! | `create_matricks_preset` | a new preset |
//! | `update_matricks_preset` | a new version of one |
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The longest file the library takes, in bytes.
pub const MAX_SOURCE: usize = 256 * 1024;

/// Every action on the library. As JSON `{"action": "read_effect_file", "name": "chase"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EffectLibraryAction {
    /// Every effect, summed up ([`EffectSummary`]).
    ListEffectFiles,
    /// One effect's Luau source ([`EffectFile`]).
    ReadEffectFile { name: String },
    /// A new effect from Luau source; refused if the name is taken or it
    /// doesn't load.
    CreateEffectFile { name: String, source: String },
    /// A new version of an effect; refused if there is none of that name
    /// or it doesn't load (the version playing stays).
    UpdateEffectFile { name: String, source: String },
    /// Every MAtricks preset, summed up.
    ListMatricksPresets,
    /// One preset's Luau source.
    ReadMatricksPreset { name: String },
    /// A new MAtricks preset (`return { matricks = { … } }`).
    CreateMatricksPreset { name: String, source: String },
    /// A new version of a preset.
    UpdateMatricksPreset { name: String, source: String },
}

/// What kind of file an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Phaser data the show's evaluator plays.
    Recipe,
    /// A grandMA3 phaser the runtime plays per frame.
    Phaser,
    /// A Luau function called every frame.
    Frame,
    /// A MAtricks preset.
    Matricks,
}

/// Where the version playing comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Shipped,
    User,
}

/// One entry, as a list shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectSummary {
    pub name: String,
    pub kind: EntryKind,
    pub origin: Origin,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub about: String,
    /// The params a programmer can turn.
    #[serde(default)]
    pub params: Vec<String>,
    /// What Ignition's live palettes select it by: its kind, its weight
    /// and its own tags (docs/ignition). Empty: the file says none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Why it only reads right on one rig; absent: it names roles only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_portable: Option<String>,
    /// The library effect it is another name for (a song's old name, kept
    /// so its sessions play); live palettes never pick it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// The last load that failed, if the newest edit didn't load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether anything of this name plays. `false` for a file in the
    /// folder that has never loaded: it is listed so its `error` can be
    /// read, and placing it is refused with that error rather than as an
    /// effect nobody has heard of.
    #[serde(default = "plays_by_default", skip_serializing_if = "Clone::clone")]
    pub plays: bool,
}

const fn plays_by_default() -> bool {
    true
}

/// One entry's source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EffectFile {
    pub name: String,
    pub kind: EntryKind,
    pub origin: Origin,
    pub source: String,
}

/// What an action answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Answer {
    List(Vec<EffectSummary>),
    File(EffectFile),
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[serde(tag = "refusal", rename_all = "snake_case")]
pub enum EffectLibraryError {
    #[error("`{name}` isn't a name: lower-case words, digits and single spaces")]
    BadName { name: String },
    #[error("the source is empty")]
    EmptySource,
    #[error("the source is {size} bytes, over the {MAX_SOURCE} the library takes")]
    TooLarge { size: usize },
    #[error("there is no `{name}` in the library")]
    NotFound { name: String },
    #[error("`{name}` is already in the library: update it instead")]
    Taken { name: String },
    #[error("`{name}` is a {is:?}, not a {asked:?}")]
    WrongKind { name: String, is: EntryKind, asked: EntryKind },
    #[error("`{name}` didn't load{}: {message}", line.map_or_else(String::new, |l| alloc::format!(" (line {l})")))]
    DoesNotLoad { name: String, line: Option<u32>, message: String },
    #[error("the user library folder couldn't be written: {why}")]
    Storage { why: String },
}

impl EffectLibraryAction {
    /// The rule every action passes before it reaches the library: a
    /// plain name, a source that isn't empty or huge.
    ///
    /// # Errors
    /// The name or source the action carries breaks the rule.
    pub fn check(&self) -> Result<(), EffectLibraryError> {
        match self {
            Self::ListEffectFiles | Self::ListMatricksPresets => Ok(()),
            Self::ReadEffectFile { name } | Self::ReadMatricksPreset { name } => check_name(name),
            Self::CreateEffectFile { name, source }
            | Self::UpdateEffectFile { name, source }
            | Self::CreateMatricksPreset { name, source }
            | Self::UpdateMatricksPreset { name, source } => {
                check_name(name)?;
                check_source(source)
            }
        }
    }

    /// Whether it changes the library.
    #[must_use]
    pub const fn writes(&self) -> bool {
        matches!(
            self,
            Self::CreateEffectFile { .. }
                | Self::UpdateEffectFile { .. }
                | Self::CreateMatricksPreset { .. }
                | Self::UpdateMatricksPreset { .. }
        )
    }

    /// The kind of entry it is about.
    #[must_use]
    pub const fn about_presets(&self) -> bool {
        matches!(
            self,
            Self::ListMatricksPresets
                | Self::ReadMatricksPreset { .. }
                | Self::CreateMatricksPreset { .. }
                | Self::UpdateMatricksPreset { .. }
        )
    }
}

/// A name a programmer types: lower-case ASCII words and digits, one space
/// between them, at most 64 characters. It is also the file's name, with
/// `-` for each space.
///
/// # Errors
/// [`EffectLibraryError::BadName`].
pub fn check_name(name: &str) -> Result<(), EffectLibraryError> {
    let plain = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == ' ')
        && !name.starts_with(' ')
        && !name.ends_with(' ')
        && !name.contains("  ");
    if plain {
        Ok(())
    } else {
        Err(EffectLibraryError::BadName { name: name.into() })
    }
}

/// # Errors
/// [`EffectLibraryError::EmptySource`] or [`EffectLibraryError::TooLarge`].
pub fn check_source(source: &str) -> Result<(), EffectLibraryError> {
    if source.trim().is_empty() {
        return Err(EffectLibraryError::EmptySource);
    }
    if source.len() > MAX_SOURCE {
        return Err(EffectLibraryError::TooLarge { size: source.len() });
    }
    Ok(())
}

/// The library as a service: what answers the actions.
#[architect::service]
pub trait EffectLibrary {
    /// Runs one action: [`EffectLibraryAction::check`] first, then the
    /// library.
    ///
    /// # Errors
    /// The rule, or the library, refused it.
    fn execute(&self, action: &EffectLibraryAction) -> Result<Answer, EffectLibraryError>;
}

/// The JSON Schema of [`EffectLibraryAction`], for the command line's and MCP's lists.
#[must_use]
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EffectLibraryAction)
}

#[cfg(test)]
mod tests;
