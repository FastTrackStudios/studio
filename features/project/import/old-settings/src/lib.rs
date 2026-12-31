//! Old Studio's own settings brought over: the sound card it played
//! through, the keys changed in it, and the theme it showed.
//!
//! It only reads. [`Places`] says where to look (the app gives the
//! person's own folders, a test its made-up ones), [`read`] finds what's
//! there, and [`Found::changes`] says what to change here, leaving alone
//! what's been chosen here already. What this Studio has no place for is
//! listed, never dropped in silence.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use action_call::Call;
use audio_device::OutputAction;
use device_settings::{DeviceAction, DeviceSettings};
use key_bindings::{Binding, Chord, Context, KeyAction, Keys, Modifiers};
use serde::Deserialize;

/// Where old Studio kept its settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The folder with `audio-device.json` and `studio-themes.json`.
    pub settings: PathBuf,
    /// The keys changed by hand.
    pub keymap: PathBuf,
}

impl Places {
    /// Under the person's `config` folder (`~/.config`, `~/Library/Application Support`).
    #[must_use]
    pub fn under(config: &Path) -> Places {
        let keys = if cfg!(target_os = "macos") {
            "FastTrackStudio"
        } else {
            "fasttrackstudio"
        };
        Places {
            settings: config.join("fts"),
            keymap: config.join(keys).join("keymap.styx"),
        }
    }
}

/// The output as its file held it; empty and 0 mean the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Output {
    output_device: String,
    sample_rate: u32,
    buffer_size: u32,
}

/// What was found. Empty: no old settings on this computer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    output: Option<Output>,
    keys: Vec<Binding>,
    /// What can't come over, in words.
    pub not_carried: Vec<String>,
}

/// What to change here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub actions: Vec<DeviceAction>,
    /// What stays behind, in words, each a line.
    pub not_carried: Vec<String>,
}

/// An old action, the one that does it here, and the keys old Studio
/// shipped it on: those aren't the person's own.
const ACTIONS: [(&str, &str, &str); 9] = [
    ("fts.standalone.command_palette", "command.toggle_action_list", ":"),
    ("FTS_SESSION_TOGGLE_PLAYBACK", "command.play_stop", "Space"),
    ("FTS_SESSION_TOGGLE_SONG_LOOP", "command.toggle_repeat", "Shift+l"),
    ("FTS_SESSION_SMART_NEXT", "perform.next_section", "Right"),
    ("FTS_SESSION_SMART_PREVIOUS", "perform.previous_section", "Left"),
    ("FTS_SESSION_NEXT_SONG", "perform.next_song", "Down"),
    ("FTS_SESSION_PREVIOUS_SONG", "perform.previous_song", "Up"),
    ("FTS_EDITOR_CURSOR_LEFT_GRID", "command.previous_grid", "Ctrl+h"),
    ("FTS_EDITOR_CURSOR_RIGHT_GRID", "command.next_grid", "Ctrl+l"),
];

/// The keys file, as far as it's read here.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Keymap {
    /// By mode: keys to an action.
    keymap: BTreeMap<String, BTreeMap<String, String>>,
    keymap_context: BTreeMap<String, Vec<InContext>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct InContext {
    bindings: BTreeMap<String, String>,
}

/// The themes file: the look chosen last.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Themes {
    chosen: Option<Chosen>,
}

#[derive(Debug, Deserialize)]
struct Chosen {
    pack: String,
    #[serde(default)]
    theme: Option<String>,
}

/// Old Studio's settings at `places`. Nothing there is written or moved.
#[must_use]
pub fn read(places: &Places) -> Found {
    let mut found = Found::default();
    let output: Option<Output> = json(&places.settings.join("audio-device.json"), &mut found.not_carried);
    found.output = output.filter(|output| *output != Output::default());
    if let Some(keymap) = json::<Keymap>(&places.keymap, &mut found.not_carried) {
        let bound = keymap
            .keymap
            .into_values()
            .chain(keymap.keymap_context.into_values().flatten().map(|one| one.bindings))
            .flatten();
        for (keys, action) in bound {
            match carried(&keys, &action) {
                Carried::Shipped => {}
                // One place for a key here, where the old had one a mode.
                Carried::Yours(binding) if found.keys.iter().any(|other| other.keys == binding.keys) => {
                    found
                        .not_carried
                        .push(format!("the keys {keys} for {action}: they do something else already"));
                }
                Carried::Yours(binding) => found.keys.push(binding),
                Carried::Not => found.not_carried.push(format!("the keys {keys} for {action}")),
            }
        }
    }
    if let Some(Themes { chosen: Some(chosen) }) = json(&places.settings.join("studio-themes.json"), &mut found.not_carried) {
        let theme = chosen
            .theme
            .map_or(chosen.pack.clone(), |theme| format!("{} › {theme}", chosen.pack));
        found
            .not_carried
            .push(format!("the theme {theme}: choose a look in Settings › Appearance"));
    }
    found
}

/// The file at `path` read; none when it isn't there. One that can't be
/// read is said in `trouble`.
fn json<T: for<'a> Deserialize<'a>>(path: &Path, trouble: &mut Vec<String>) -> Option<T> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return None,
        Err(why) => {
            trouble.push(format!("{}: {why}", path.display()));
            return None;
        }
    };
    serde_json::from_str(&text)
        .map_err(|why| trouble.push(format!("{}: {why}", path.display())))
        .ok()
}

enum Carried {
    /// Old Studio's own keys, or its own modes: nothing of the person's.
    Shipped,
    Yours(Binding),
    Not,
}

fn carried(keys: &str, action: &str) -> Carried {
    // Its vim-like modes, motions and pages: there are none here.
    let is_own = ["mode:", "motion:", "operator:", "cursor.", "chart.", "input.", "fts.rig."];
    if is_own.iter().any(|start| action.starts_with(start)) {
        return Carried::Shipped;
    }
    let Some((_, name, shipped)) = ACTIONS.iter().find(|(old, ..)| *old == action) else {
        return Carried::Not;
    };
    if keys == *shipped {
        return Carried::Shipped;
    }
    parse(keys).map_or(Carried::Not, |keys| {
        Carried::Yours(Binding {
            keys,
            context: Context::Global,
            run: Call::new(*name),
            description: None,
            release: None,
        })
    })
}

/// Keys as old Studio's file writes them: chords apart by spaces, each its
/// modifiers and key joined by `+` (`g g`, `Ctrl+Shift+l`).
fn parse(keys: &str) -> Option<Keys> {
    let chords: Option<Vec<Chord>> = keys
        .split_whitespace()
        .map(|one| {
            let (held, key) = match one.rsplit_once('+') {
                // `Ctrl++`, or `+` alone: the key is `+`.
                Some((held, "")) => (held.trim_end_matches('+'), "+"),
                Some((held, key)) => (held, key),
                None => ("", one),
            };
            let mut modifiers = Modifiers::default();
            for name in held.split('+').filter(|name| !name.is_empty()) {
                match name.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => modifiers.ctrl = true,
                    "alt" | "option" => modifiers.alt = true,
                    "shift" => modifiers.shift = true,
                    "meta" | "cmd" | "super" => modifiers.meta = true,
                    _ => return None,
                }
            }
            let key = match key {
                "Space" => " ",
                "Left" => "ArrowLeft",
                "Right" => "ArrowRight",
                "Up" => "ArrowUp",
                "Down" => "ArrowDown",
                key => key,
            };
            // Shift with a letter is the capital the keyboard sends.
            let alone = modifiers.shift && !(modifiers.ctrl || modifiers.alt || modifiers.meta);
            let mut letters = key.chars();
            let typed = match (letters.next(), letters.next()) {
                (Some(letter), None) if alone && letter.is_alphabetic() => letter.to_uppercase().to_string(),
                _ => key.to_owned(),
            };
            Chord::from_key(&typed, modifiers)
        })
        .collect();
    chords.filter(|chords| !chords.is_empty()).map(Keys)
}

impl Found {
    /// Whether there's anything of the person's to bring.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.output.is_none() && self.keys.is_empty() && self.not_carried.is_empty()
    }

    /// What to change in `here`: what's chosen there already stays, and is
    /// said among what isn't carried.
    #[must_use]
    pub fn changes(&self, here: &DeviceSettings) -> Changes {
        let mut changes = Changes {
            actions: Vec::new(),
            not_carried: self.not_carried.clone(),
        };
        if let Some(output) = &self.output {
            if here.output.output_device.is_empty() && here.output.sample_rate == 0 && here.output.buffer_size == 0 {
                changes.actions.push(DeviceAction::Output(OutputAction::ChooseOutput {
                    output_device: Some(output.output_device.clone()).filter(|name| !name.is_empty()),
                    sample_rate: Some(output.sample_rate).filter(|hz| *hz != 0),
                    buffer_size: Some(output.buffer_size).filter(|frames| *frames != 0),
                }));
            } else {
                let name = if output.output_device.is_empty() {
                    "the default"
                } else {
                    &output.output_device
                };
                changes.not_carried.push(format!("the output {name}: one is chosen here already"));
            }
        }
        let yours = here
            .key_bindings
            .yours()
            .map(|profile| profile.bindings.as_slice())
            .unwrap_or_default();
        for binding in &self.keys {
            if yours.iter().any(|other| other.keys == binding.keys) {
                changes.not_carried.push(format!(
                    "the keys {} for {}: you've changed them here",
                    binding.keys, binding.run.name
                ));
            } else {
                changes
                    .actions
                    .push(DeviceAction::KeyBindings(KeyAction::Bind { binding: binding.clone() }));
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests;
