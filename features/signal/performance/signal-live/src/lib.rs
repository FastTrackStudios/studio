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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub section: String,
    pub patch: String,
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
}

/// What an agent does with Signal's window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LiveAction {
    /// The window now: the set's songs (number, title, sections), where the
    /// set is (song, section and its patch), the rig (loaded or not, its
    /// profile and device) and the patch playing.
    GetState,
    /// The profile the rig plays (or will on Load): its stacks and their
    /// patches (each one's name and id), and the patch playing.
    GetProfile,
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
    /// Change one section of a song's cues (its patch, its name, one
    /// added, taken out or moved), saved to the cue sheet (`cues.json` in
    /// Signal's home, the file before it kept). Other songs' are left.
    EditCues { song: Pick, edit: CueEdit },
    /// Rewrite one song's cues whole (a song with none yet, or all of it
    /// at once): every section in order and the patch it plays, saved as
    /// an edit is. Other songs' are left.
    SetSongCues { song: Pick, cues: Vec<Cue> },
    /// The playing patch's macros (the macro bar's knobs, in its order):
    /// each one's name, where it is (0 to 1) and the block parameters it
    /// moves, each between the values it takes at 0 and at 1.
    GetMacros,
    /// Turn macro `name` (any case) of the playing patch to `value` (0 to
    /// 1), as the macro bar does: every parameter it moves, on the rig and
    /// saved in the profile.
    SetMacro { name: String, value: f64 },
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
}

/// What an action, checked, is to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    /// A read of the window (state or profile): nothing changes.
    Read,
    /// Song `0`'s cues read.
    Cues(usize),
    /// Go to song `0`'s first section.
    Song(usize),
    /// Go to this place.
    Section(At),
    /// One section on, or back.
    Step { back: bool },
    /// Play patch `0` of [`Window::patches`].
    Patch(usize),
    Load,
    Unload,
    /// Song `song`'s cues changed by `edit` (none: replaced whole), to
    /// `cues`, checked.
    SetCues { song: usize, edit: Option<CueEdit>, cues: Vec<Cue> },
    /// The playing patch's macros read.
    Macros,
    /// Macro `0` of [`Window::macros`] to `1`.
    Macro(usize, f64),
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
    NoSuchSection { song: String, section: String, sections: Vec<String> },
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
    #[error("the cue sheet wasn't saved: {why}")]
    NotSaved { why: String },
    #[error("the playing patch has no macro {name}; its macros: {}", macros.join(", "))]
    NoSuchMacro { name: String, macros: Vec<String> },
    #[error("a macro goes from 0 to 1, not {value}")]
    MacroValue { value: String },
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
            LiveAction::GetState | LiveAction::GetProfile => Ok(Checked::Read),
            LiveAction::GetCues { song } => song_or_here(window, song.as_ref()).map(Checked::Cues),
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
            LiveAction::EditCues { song, edit } => {
                let song = find_song(window.songs, song)?;
                let edited = edit_cues(&window.songs[song], &cues_of(&window.songs[song]), edit)?;
                Ok(Checked::SetCues {
                    song,
                    edit: Some(edit.clone()),
                    cues: check_cues(&edited, window.patches)?,
                })
            }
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
                let at = window.macros.iter().position(|each| each.trim().eq_ignore_ascii_case(name.trim())).ok_or_else(|| LiveError::NoSuchMacro {
                    name: name.clone(),
                    macros: window.macros.to_vec(),
                })?;
                Ok(Checked::Macro(at, *value))
            }
        }
    }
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
        sections: cues.iter().enumerate().map(|(at, cue)| format!("{} {}", at + 1, cue.section)).collect(),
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
            Ok(Cue {
                section: section.to_string(),
                patch: patch.to_string(),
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
        (section as usize).checked_sub(1).filter(|at| *at < cues.len()).ok_or_else(|| LiveError::NoSuchSection {
            song: song.to_string(),
            section: section.to_string(),
            sections: cues.iter().enumerate().map(|(at, cue)| format!("{} {}", at + 1, cue.section)).collect(),
        })
    };
    let place = |to: u32, most: usize| {
        (to as usize).checked_sub(1).filter(|to| *to <= most).ok_or_else(|| LiveError::BadCues {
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
                },
            );
        }
        CueEdit::Delete { section } => {
            let at = at(*section, &cues)?;
            cues.remove(at);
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
