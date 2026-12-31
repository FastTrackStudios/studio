//! Key bindings: which keys, where, run which action.
//!
//! - [`Binding`]: a key sequence ([`Keys`], one [`Chord`] or several, as
//!   `g g`) in a [`Context`] runs an action, by its name and arguments
//!   (`action_call::Call`: `transport.play`, `{"action": "set_zoom",
//!   "zoom": 50}`).
//! - [`Profile`]: a named set of bindings (old Studio shipped five,
//!   REAPER-shaped, made of 64 files: the `key-profiles` library beside
//!   this reads them).
//! - [`KeyBindings`]: every profile and which is in use, with its actions
//!   ([`KeyAction`]) and rule ([`KeyBindings::apply`]): a binding that
//!   would take keys already bound in its context, or would make one
//!   binding's keys the start of another's, is refused as a conflict,
//!   naming what holds them.
//! - [`KeyBindings::lookup`]: what keys pressed in a context do: an
//!   action, the start of longer bindings (which-key waits), or nothing.
//!   A binding in the context wins over one in [`Context::Global`] (old
//!   `KeybindContext::matches`, and "later files win" for the layering).
//! - [`KeyBindings::continuations`]: which-key, what can follow keys
//!   pressed: each next chord, a group (named by the profile's
//!   [`Label`]s, `z` "Zoom") or the binding it completes (old
//!   `architect_input::which_key::menu`).
//!
//! - [`Command`]: Studio's own commands, what a key asks of the window
//!   where it depends on what's shown (play/stop, the next track); a
//!   binding runs one or an action.
//!
//! Which action names exist is `actions`', which is above this crate: so
//! the rule is given a way to ask (`is_action`), and `actions::is_action`
//! is that way.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod command;

use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use action_call::Call;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use self::command::{Command, CursorStep, NewTracks, Step, Zoom};

/// Modifier keys held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Modifiers {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    /// Cmd on a Mac, the Windows or Super key elsewhere.
    #[serde(default)]
    pub meta: bool,
}

/// One key press with its modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Chord {
    /// The key: a character (`s`, `?`), or a name (`space`, `enter`,
    /// `escape`, `tab`, `f1`, `left`).
    pub key: String,
    #[serde(default, flatten)]
    pub modifiers: Modifiers,
}

impl Chord {
    /// A key as the window reports it (`"a"`, `"Z"`, `" "`, `"Enter"`,
    /// `"ArrowLeft"`, `"+"`), with the modifiers held, as the profiles write
    /// it: named keys in lower case (`space`, `enter`, `left`, `plus`); a
    /// letter typed with Shift alone is the capital (`D`), with Ctrl, Alt or
    /// the meta key it's the letter with Shift held (`<C-S-z>`); a symbol is
    /// itself, its Shift already in it. A digit with Alt held keeps its
    /// Shift (`<A-S-3>`).
    pub fn from_key(key: &str, held: Modifiers) -> Option<Chord> {
        let Modifiers { ctrl, alt, shift, meta } = held;
        let named = match key {
            " " => Some("space"),
            "+" => Some("plus"),
            "-" => Some("minus"),
            "Enter" => Some("enter"),
            "Escape" => Some("escape"),
            "Delete" => Some("delete"),
            "Backspace" => Some("backspace"),
            "Tab" => Some("tab"),
            "ArrowLeft" => Some("left"),
            "ArrowRight" => Some("right"),
            "ArrowUp" => Some("up"),
            "ArrowDown" => Some("down"),
            "Home" => Some("home"),
            "End" => Some("end"),
            "Insert" => Some("insert"),
            "PageUp" => Some("pageup"),
            "PageDown" => Some("pagedown"),
            _ => None,
        };
        let held = |shift| Modifiers { ctrl, alt, shift, meta };
        // F1 to F12, as the profiles write them (`<C-F1>`).
        if key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) {
            return Some(Chord {
                key: key.into(),
                modifiers: held(shift),
            });
        }
        if let Some(name) = named {
            // `+` and `-` are symbols the profiles name: their Shift is in them.
            let symbol = matches!(key, "+" | "-");
            return Some(Chord {
                key: name.into(),
                modifiers: held(shift && !symbol),
            });
        }
        let mut chars = key.chars();
        let (Some(one), None) = (chars.next(), chars.next()) else {
            // Shift, Control and the like: not a key the profiles bind here.
            return None;
        };
        if one.is_alphabetic() {
            let plain = !(ctrl || alt || meta);
            return Some(if plain {
                Chord {
                    key: one.to_string(),
                    modifiers: held(false),
                }
            } else {
                Chord {
                    key: one.to_lowercase().to_string(),
                    modifiers: held(shift),
                }
            });
        }
        // A digit with Alt is read by its place on the keyboard (Option+3
        // types `£` on a Mac), so Shift isn't in it: `<A-S-3>`.
        let placed = alt && one.is_ascii_digit();
        Some(Chord {
            key: one.to_string(),
            modifiers: held(shift && placed),
        })
    }
}

/// A key sequence: one chord, or several pressed in turn.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Keys(pub Vec<Chord>);

impl Keys {
    /// Keys as old Studio's profiles write them (vim's notation): plain
    /// characters, and `<C-s>`, `<A-S-left>`, `<D-z>`, `<space>` for a
    /// key with modifiers (`C` ctrl, `A` or `M` alt, `S` shift, `D` meta)
    /// or a named key. Spaces between chords are ignored. `None` when it
    /// isn't keys.
    pub fn parse(notation: &str) -> Option<Keys> {
        let mut chords = Vec::new();
        let mut rest = notation.trim();
        while let Some(first) = rest.chars().next() {
            if first == ' ' {
                rest = &rest[1..];
                continue;
            }
            if first == '<'
                && let Some(end) = rest.find('>')
                && end > 1
            {
                chords.push(chord(&rest[1..end])?);
                rest = &rest[end + 1..];
                continue;
            }
            chords.push(Chord {
                key: first.to_string(),
                modifiers: Modifiers::default(),
            });
            rest = &rest[first.len_utf8()..];
        }
        (!chords.is_empty()).then_some(Keys(chords))
    }

    /// Whether these keys start `longer` and are shorter.
    pub fn starts(&self, longer: &Keys) -> bool {
        self.0.len() < longer.0.len() && longer.0.starts_with(&self.0)
    }
}

/// The inside of `<…>`: modifiers joined by `-`, then the key.
fn chord(inside: &str) -> Option<Chord> {
    let (mods, key) = match inside.rsplit_once('-') {
        // `<C-->`: the key is `-` itself.
        Some((mods, "")) => (mods.strip_suffix('-').unwrap_or(mods), "-"),
        Some((mods, key)) => (mods, key),
        None => ("", inside),
    };
    let mut modifiers = Modifiers::default();
    for one in mods.split('-').filter(|one| !one.is_empty()) {
        match one {
            "C" | "c" => modifiers.ctrl = true,
            "A" | "a" | "M" | "m" => modifiers.alt = true,
            "S" | "s" => modifiers.shift = true,
            "D" | "d" => modifiers.meta = true,
            _ => return None,
        }
    }
    let key = key.to_lowercase_named();
    // `<S-j>` is the capital `J` a keyboard sends: one spelling for both.
    let mut letter = key.chars();
    if let (Some(one), None) = (letter.next(), letter.next())
        && one.is_alphabetic()
        && modifiers
            == (Modifiers {
                shift: true,
                ..Modifiers::default()
            })
    {
        return Some(Chord {
            key: one.to_uppercase().collect(),
            modifiers: Modifiers::default(),
        });
    }
    (!key.is_empty()).then_some(Chord { key, modifiers })
}

/// A key's name in one spelling: `CR` and `Enter` are `enter`, `Esc` is
/// `escape`; a single character stays as it is.
trait Named {
    fn to_lowercase_named(&self) -> String;
}

impl Named for str {
    fn to_lowercase_named(&self) -> String {
        if self.chars().count() == 1 {
            return self.to_string();
        }
        let lower = self.to_ascii_lowercase();
        if lower
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=12).contains(&n))
        {
            return lower.to_ascii_uppercase();
        }
        match lower.as_str() {
            "cr" | "return" => "enter".to_string(),
            "esc" => "escape".to_string(),
            "bs" => "backspace".to_string(),
            "del" => "delete".to_string(),
            _ => lower,
        }
    }
}

impl fmt::Display for Keys {
    /// In the notation [`Keys::parse`] reads.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, chord) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str(" ")?;
            }
            let Modifiers { ctrl, alt, shift, meta } = chord.modifiers;
            let named = chord.key.chars().count() > 1;
            if !(ctrl || alt || shift || meta || named) {
                f.write_str(&chord.key)?;
                continue;
            }
            f.write_str("<")?;
            for (held, letter) in [(ctrl, "C-"), (alt, "A-"), (shift, "S-"), (meta, "D-")] {
                if held {
                    f.write_str(letter)?;
                }
            }
            write!(f, "{}>", chord.key)?;
        }
        Ok(())
    }
}

/// Where a binding applies: old Studio's `KeybindContext`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    /// Everywhere, unless the place has its own binding for the keys.
    #[default]
    Global,
    /// The arrangement (REAPER's main section).
    Main,
    /// The MIDI editor.
    Midi,
    /// The MIDI editor inside an item.
    MidiInline,
    /// The media browser.
    MediaExplorer,
    /// A place a screen names itself.
    Custom(String),
}

/// Keys in a context running an action, or one of Studio's own
/// [`Command`]s (`command.step_track`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Binding {
    pub keys: Keys,
    #[serde(default)]
    pub context: Context,
    /// The action, by name, with its arguments.
    pub run: Call,
    /// What which-key shows for it.
    #[serde(default)]
    pub description: Option<String>,
    /// A held binding's: what letting its key go runs. A held binding (a
    /// momentary one: `z` held arms the zoom tool, let go the arrangement's
    /// own) runs `run` as its key goes down and this as it comes up. It
    /// takes no key from a sequence: `z` held and `z z` live side by side.
    /// One chord only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Call>,
}

impl Binding {
    /// Whether it's a held binding ([`Binding::release`]).
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.release.is_some()
    }

    /// Whether its key held down runs it again and again (a step, a nudge,
    /// a zoom). Not what starts, stops, turns over or opens something: Space
    /// held a moment too long would play and stop thirty times a second, and
    /// the next song's key run through the set.
    #[must_use]
    pub fn repeats(&self) -> bool {
        let name = self.run.name.rsplit('.').next().unwrap_or_default();
        let once = ["play", "stop", "record", "open_", "close_", "new_", "create_"];
        let turns_over = ["toggle", "mute", "solo"];
        !(once.iter().any(|start| name.starts_with(start)) || turns_over.iter().any(|word| name.contains(word)) || name.ends_with("_song"))
    }

    /// Whether, laid over `other`, it takes `other`'s place: the same keys
    /// in the same context, both held or neither, or it's an unbinding
    /// ([`UNBOUND`]), which takes both away.
    #[must_use]
    pub fn replaces(&self, other: &Binding) -> bool {
        self.keys == other.keys && self.context == other.context && (self.run.name == UNBOUND || self.is_held() == other.is_held())
    }
}

/// A named set of bindings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub bindings: Vec<Binding>,
    /// The names of key sequences that start bindings (`z` is "Zoom"):
    /// what which-key titles a group with. Not bindings: a label holds no
    /// keys, and saved profiles from before labels read with none.
    #[serde(default)]
    pub labels: Vec<Label>,
}

/// A group of bindings' name: the keys that open it, and what it's called.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Label {
    pub keys: Keys,
    pub label: String,
}

impl Profile {
    /// The binding that holds `keys` in `context`, or whose keys start or
    /// are started by them: the one a new binding there would conflict with.
    /// A held binding ([`Binding::is_held`], `held`) conflicts only with
    /// another held one on the same keys: it takes no key from a sequence.
    pub fn conflict(&self, keys: &Keys, context: &Context, held: bool) -> Option<&Binding> {
        self.bindings
            .iter()
            .filter(|binding| binding.context == *context && binding.is_held() == held)
            .find(|binding| binding.keys == *keys || (!held && (binding.keys.starts(keys) || keys.starts(&binding.keys))))
    }
}

/// What keys pressed in a context do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lookup<'a> {
    /// They run this binding's action.
    Run(&'a Binding),
    /// They're the start of longer bindings: wait for the next chord.
    Prefix,
    /// Nothing.
    Miss,
}

/// One key that can follow keys pressed (which-key's row): the chord, its
/// name, and whether it opens a further group or runs a binding.
#[derive(Debug, Clone, PartialEq)]
pub struct Continuation<'a> {
    pub chord: Chord,
    /// The group's label, or the binding's description; `None` when the
    /// profile names neither (show what it runs).
    pub label: Option<&'a str>,
    pub next: Next<'a>,
}

/// What pressing a [`Continuation`]'s chord leads to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next<'a> {
    /// More keys: a group of bindings.
    Group,
    /// This binding runs.
    Binding(&'a Binding),
}

/// A held binding's own rule ([`Binding::release`]): one chord, and what
/// its release runs is an action or a command.
fn check_held(binding: &Binding, is_action: &dyn Fn(&str) -> bool) -> Result<(), KeyError> {
    let Some(release) = &binding.release else { return Ok(()) };
    if binding.keys.0.len() != 1 {
        return Err(KeyError::HeldIsOneKey);
    }
    if !is_action(&release.name) && Command::of_call(release).is_none() {
        return Err(KeyError::UnknownAction {
            name: release.name.clone(),
        });
    }
    Ok(())
}

/// The profile a person's own changes are kept in: bound over the
/// keymap's files ([`over`]), on this device.
pub const YOURS: &str = "yours";

/// What an unbinding of yours runs: nothing. Over the keymap's files it
/// takes the keys away ([`over`]).
pub const UNBOUND: &str = "none";

/// `base` (the keymap's files) with your changes (`yours`) over it: the
/// same keys in the same context replaced by yours, or taken away by an
/// unbinding of yours ([`UNBOUND`]).
#[must_use]
pub fn over(mut base: Profile, yours: Option<&Profile>) -> Profile {
    for binding in yours.map(|yours| yours.bindings.as_slice()).unwrap_or_default() {
        base.bindings.retain(|held| !binding.replaces(held));
        if binding.run.name != UNBOUND {
            base.bindings.push(binding.clone());
        }
    }
    base
}

/// A mouse binding: a drag (or a click) from a place with exactly these
/// keys held does a named behaviour (REAPER's Mouse Modifiers). Places and
/// behaviours are named by what offers them (the arrangement's: `item`,
/// `drag.move_item`), so a tool of its own can add its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MouseBinding {
    /// Where it starts: `empty_lane`, `item`, `item_edge`, `razor_area`,
    /// `take_lane`, `fade_handle`, … .
    pub place: String,
    /// The keys held (Ctrl is Cmd on a Mac).
    #[serde(default)]
    pub held: Modifiers,
    /// What it does: `drag.marquee`, `drag.razor`, `drag.move_item`, … , or
    /// [`UNBOUND`]: nothing (your change, taking the factory's away).
    pub does: String,
}

/// Imported overrides over the REAPER defaults, below personal bindings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReaperKeys {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mouse: Vec<MouseBinding>,
    #[serde(default)]
    pub bindings: Vec<Binding>,
    #[serde(default)]
    pub wheel: Vec<WheelBinding>,
}

/// A mouse wheel assignment in the arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WheelBinding {
    pub horizontal: bool,
    pub held: Modifiers,
    pub motion: WheelMotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WheelMotion {
    Across,
    AcrossReversed,
    Down,
    ZoomTime,
    ZoomTracks,
}

/// Every profile, and which is in use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KeyBindings {
    /// Optional compatibility layer below personal bindings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaper: Option<ReaperKeys>,
    profiles: Vec<Profile>,
    /// Your changes to the mouse map, over the factory's: each in place of
    /// the factory's binding on its place and keys.
    #[serde(default)]
    mouse: Vec<MouseBinding>,
    /// The profile in use, if any.
    #[serde(default)]
    pub active: Option<String>,
}

impl KeyBindings {
    /// The keys bound in the profile in use to `name` run as it is (no
    /// arguments), in the profile's order: an action's shortcuts, for a
    /// menu to show and the Action List to list.
    #[must_use]
    pub fn keys_for(&self, name: &str) -> Vec<&Keys> {
        let Some(profile) = self.active.as_deref().and_then(|active| self.profile(active)) else {
            return Vec::new();
        };
        profile
            .bindings
            .iter()
            .filter(|binding| binding.run.name == name && binding.run.args.is_empty())
            .map(|binding| &binding.keys)
            .collect()
    }

    /// Your changes to the mouse map ([`MouseBinding`]), in the order made.
    #[must_use]
    pub fn mouse(&self) -> &[MouseBinding] {
        &self.mouse
    }

    /// Your own changes over the keymap's files ([`YOURS`]), if you've made any.
    #[must_use]
    pub fn yours(&self) -> Option<&Profile> {
        self.profile(YOURS)
    }

    /// Every binding in the profile in use, in its order: the keymap as
    /// it stands, for the Action List.
    #[must_use]
    pub fn bound(&self) -> &[Binding] {
        self.active
            .as_deref()
            .and_then(|name| self.profile(name))
            .map(|profile| profile.bindings.as_slice())
            .unwrap_or_default()
    }

    /// Profiles as their files hold them, and the one in use: what reading
    /// shipped profiles gives (as deserializing does). The actions' rule
    /// ([`KeyBindings::apply`]) governs what's changed after; where a file
    /// binds both a key and a sequence it starts, [`KeyBindings::lookup`]
    /// runs the exact match.
    pub fn from_profiles(profiles: Vec<Profile>, active: Option<String>) -> KeyBindings {
        KeyBindings {
            reaper: None,
            profiles,
            active,
            mouse: Vec::new(),
        }
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.name == name)
    }

    /// What `keys` pressed in `context` do with the profile in use: the
    /// context's own binding first, then a global one.
    pub fn lookup(&self, context: &Context, keys: &Keys) -> Lookup<'_> {
        let Some(profile) = self.active.as_deref().and_then(|name| self.profile(name)) else {
            return Lookup::Miss;
        };
        let in_context = |context: &Context| {
            let bound = profile
                .bindings
                .iter()
                .filter(move |binding| binding.context == *context && !binding.is_held());
            let mut found = Lookup::Miss;
            for binding in bound {
                if binding.keys == *keys {
                    return Lookup::Run(binding);
                }
                if keys.starts(&binding.keys) {
                    found = Lookup::Prefix;
                }
            }
            found
        };
        match in_context(context) {
            Lookup::Miss if *context != Context::Global => in_context(&Context::Global),
            found => found,
        }
    }

    /// The held binding of `chord` in `context` ([`Binding::release`]), else
    /// in [`Context::Global`]: what runs as it goes down and comes up, beside
    /// whatever sequence it starts.
    #[must_use]
    pub fn held(&self, context: &Context, chord: &Chord) -> Option<&Binding> {
        let profile = self.active.as_deref().and_then(|name| self.profile(name))?;
        let keys = Keys(alloc::vec![chord.clone()]);
        let in_context = |context: &Context| {
            profile
                .bindings
                .iter()
                .find(|binding| binding.is_held() && binding.context == *context && binding.keys == keys)
        };
        in_context(context).or_else(|| in_context(&Context::Global))
    }

    /// What can follow `keys` pressed in `context` (which-key): each next
    /// chord once, sorted as written, a group or the binding it completes.
    /// As [`KeyBindings::lookup`] reads them: the context's own bindings
    /// first, a global one only for a chord the context doesn't use, and a
    /// chord that both completes a binding and starts longer ones runs the
    /// binding. Empty when nothing follows (or no profile is in use).
    pub fn continuations(&self, context: &Context, keys: &Keys) -> Vec<Continuation<'_>> {
        let Some(profile) = self.active.as_deref().and_then(|name| self.profile(name)) else {
            return Vec::new();
        };
        let mut found: Vec<(Continuation<'_>, bool)> = Vec::new();
        let contexts = [Some(context), (*context != Context::Global).then_some(&Context::Global)];
        for (place, own) in contexts.into_iter().flatten().zip([true, false]) {
            for binding in profile
                .bindings
                .iter()
                .filter(|binding| binding.context == *place && !binding.is_held() && keys.starts(&binding.keys))
            {
                let chord = binding.keys.0[keys.0.len()].clone();
                let completes = binding.keys.0.len() == keys.0.len() + 1;
                let at = found.iter().position(|(held, _)| held.chord == chord);
                if let Some(at) = at {
                    // A global chord the context already uses is the context's.
                    let (held, held_own) = &mut found[at];
                    if *held_own == own && completes {
                        held.next = Next::Binding(binding);
                        held.label = binding.description.as_deref().or(held.label);
                    }
                    continue;
                }
                let mut next = keys.0.clone();
                next.push(chord.clone());
                let group_label = profile
                    .labels
                    .iter()
                    .find(|label| label.keys.0 == next)
                    .map(|label| label.label.as_str());
                let (next, label) = if completes {
                    (Next::Binding(binding), binding.description.as_deref().or(group_label))
                } else {
                    (Next::Group, group_label)
                };
                found.push((Continuation { chord, label, next }, own));
            }
        }
        let mut found: Vec<Continuation<'_>> = found.into_iter().map(|(continuation, _)| continuation).collect();
        found.sort_by_key(|continuation| Keys(alloc::vec![continuation.chord.clone()]).to_string());
        found
    }

    /// The name the profile in use gives `keys` as a group (`z`: "Zoom").
    pub fn label(&self, keys: &Keys) -> Option<&str> {
        let profile = self.active.as_deref().and_then(|name| self.profile(name))?;
        profile
            .labels
            .iter()
            .find(|label| label.keys == *keys)
            .map(|label| label.label.as_str())
    }

    /// The bindings after `action`, or why it's refused. `is_action` says
    /// whether a name is an action (`actions::is_action`).
    pub fn apply(&self, action: &KeyAction, is_action: &dyn Fn(&str) -> bool) -> Result<KeyBindings, KeyError> {
        let mut next = self.clone();
        let index = |name: &str| {
            self.profiles
                .iter()
                .position(|profile| profile.name == name)
                .ok_or(KeyError::NoSuchProfile { name: name.to_string() })
        };
        match action {
            KeyAction::SetReaperKeys { bindings } => {
                for binding in bindings.iter().flat_map(|set| &set.bindings) {
                    if binding.keys.0.is_empty() {
                        return Err(KeyError::NoKeys);
                    }
                    if !is_action(&binding.run.name) && Command::of_call(&binding.run).is_none() {
                        return Err(KeyError::UnknownAction {
                            name: binding.run.name.clone(),
                        });
                    }
                    check_held(binding, is_action)?;
                }
                next.reaper.clone_from(bindings);
            }
            KeyAction::AddProfile { name } => {
                if name.trim().is_empty() {
                    return Err(KeyError::NoName);
                }
                if self.profile(name).is_some() {
                    return Err(KeyError::ProfileExists { name: name.clone() });
                }
                next.profiles.push(Profile {
                    name: name.clone(),
                    bindings: Vec::new(),
                    labels: Vec::new(),
                });
            }
            KeyAction::RemoveProfile { name } => {
                next.profiles.remove(index(name)?);
                if next.active.as_deref() == Some(name) {
                    next.active = None;
                }
            }
            KeyAction::UseProfile { name } => {
                if let Some(name) = name {
                    index(name)?;
                }
                next.active = name.clone();
            }
            KeyAction::BindKeys { profile, binding } => {
                let at = index(profile)?;
                if binding.keys.0.is_empty() {
                    return Err(KeyError::NoKeys);
                }
                if !is_action(&binding.run.name) && Command::of_call(&binding.run).is_none() {
                    return Err(KeyError::UnknownAction {
                        name: binding.run.name.clone(),
                    });
                }
                check_held(binding, is_action)?;
                if let Some(holder) = self.profiles[at].conflict(&binding.keys, &binding.context, binding.is_held()) {
                    return Err(KeyError::Conflict {
                        keys: holder.keys.to_string(),
                        context: holder.context.clone(),
                        bound_to: holder.run.name.clone(),
                    });
                }
                next.profiles[at].bindings.push(binding.clone());
            }
            KeyAction::Bind { binding } => {
                if binding.keys.0.is_empty() {
                    return Err(KeyError::NoKeys);
                }
                if !is_action(&binding.run.name) && Command::of_call(&binding.run).is_none() {
                    return Err(KeyError::UnknownAction {
                        name: binding.run.name.clone(),
                    });
                }
                check_held(binding, is_action)?;
                next.put_yours(binding.clone());
            }
            KeyAction::Unbind { keys, context } => {
                if keys.0.is_empty() {
                    return Err(KeyError::NoKeys);
                }
                next.put_yours(Binding {
                    keys: keys.clone(),
                    context: context.clone(),
                    run: Call::new(UNBOUND),
                    description: None,
                    release: None,
                });
            }
            KeyAction::Reset { keys, context } => {
                let yours = next.yours_mut();
                let before = yours.bindings.len();
                yours
                    .bindings
                    .retain(|binding| !(binding.keys == *keys && binding.context == *context));
                if yours.bindings.len() == before {
                    return Err(KeyError::NotBound { keys: keys.to_string() });
                }
            }
            KeyAction::ResetAll => {
                next.yours_mut().bindings.clear();
                next.mouse.clear();
            }
            KeyAction::BindMouse { binding } => {
                if binding.place.trim().is_empty() || binding.does.trim().is_empty() {
                    return Err(KeyError::NoMouse);
                }
                next.put_mouse(binding.clone());
            }
            KeyAction::UnbindMouse { place, held } => {
                next.put_mouse(MouseBinding {
                    place: place.clone(),
                    held: *held,
                    does: UNBOUND.into(),
                });
            }
            KeyAction::ResetMouse { place, held } => {
                let before = next.mouse.len();
                next.mouse.retain(|binding| !(binding.place == *place && binding.held == *held));
                if next.mouse.len() == before {
                    return Err(KeyError::NotBound {
                        keys: alloc::format!("{place} {held:?}"),
                    });
                }
            }
            // What's bound is read in the window, which holds the keymap as
            // it stands: nothing changes here.
            KeyAction::List { .. } | KeyAction::ForAction { .. } | KeyAction::Conflicts { .. } | KeyAction::ListMouse => {}
            KeyAction::UnbindKeys { profile, keys, context } => {
                let at = index(profile)?;
                let bindings = &mut next.profiles[at].bindings;
                let before = bindings.len();
                bindings.retain(|binding| !(binding.keys == *keys && binding.context == *context));
                if bindings.len() == before {
                    return Err(KeyError::NotBound { keys: keys.to_string() });
                }
            }
        }
        Ok(next)
    }

    /// Your changes' profile, made when there's none yet.
    fn yours_mut(&mut self) -> &mut Profile {
        if self.yours().is_none() {
            self.profiles.push(Profile {
                name: YOURS.into(),
                bindings: Vec::new(),
                labels: Vec::new(),
            });
        }
        self.profiles.iter_mut().find(|profile| profile.name == YOURS).expect("made above")
    }

    /// `binding` as your mouse change: in place of any of yours on its
    /// place and keys.
    fn put_mouse(&mut self, binding: MouseBinding) {
        self.mouse
            .retain(|held| !(held.place == binding.place && held.held == binding.held));
        self.mouse.push(binding);
    }

    /// `binding` as your change: in place of any of yours on its keys.
    fn put_yours(&mut self, binding: Binding) {
        let yours = self.yours_mut();
        yours.bindings.retain(|held| !binding.replaces(held));
        yours.bindings.push(binding);
    }

    /// The bindings in use that `asked` picks, in order.
    #[must_use]
    pub fn listed(&self, asked: &Listed) -> Vec<&Binding> {
        self.bound()
            .iter()
            .filter(|binding| asked.context.as_ref().is_none_or(|context| binding.context == *context))
            .filter(|binding| asked.action.as_deref().is_none_or(|name| binding.run.name == name))
            .collect()
    }
}

/// Which bindings [`KeyAction::List`] asks for: in a context, running an
/// action (none: any).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Listed {
    #[serde(default)]
    pub context: Option<Context>,
    #[serde(default)]
    pub action: Option<String>,
}

/// Everything anyone can do to key bindings. As JSON
/// `{"action": "bind_keys", "profile": "Mine", "binding": {"keys": [{"key": "s", "ctrl": true}], "run": {"action": "transport.play"}}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum KeyAction {
    /// Select the REAPER layout plus imported overrides, or return to Studio.
    SetReaperKeys { bindings: Option<ReaperKeys> },
    /// A new, empty profile.
    AddProfile { name: String },
    /// Take a profile of bindings away.
    RemoveProfile { name: String },
    /// Use a profile's bindings, or none.
    UseProfile {
        #[serde(default)]
        name: Option<String>,
    },
    /// Bind keys in a profile.
    BindKeys { profile: String, binding: Binding },
    /// Take a binding out of a profile.
    UnbindKeys {
        profile: String,
        keys: Keys,
        #[serde(default)]
        context: Context,
    },
    /// Keys bound to an action as your own change, over the keymap's
    /// files: the same keys there are replaced.
    Bind { binding: Binding },
    /// Keys taken away, as your own change over the keymap's files.
    Unbind {
        keys: Keys,
        #[serde(default)]
        context: Context,
    },
    /// Your change to keys undone: the keymap's files' binding again.
    Reset {
        keys: Keys,
        #[serde(default)]
        context: Context,
    },
    /// Every change of yours undone.
    ResetAll,
    /// The keymap as it stands: every binding, or those in a context or
    /// running an action (a read, answered by the window).
    List {
        #[serde(flatten)]
        asked: Listed,
    },
    /// The keys that run an action (a read, answered by the window).
    ForAction { name: String },
    /// What `keys` in `context` would replace or clash with: the binding on
    /// them, or one they start or that starts them (a read, answered by
    /// the window).
    Conflicts {
        keys: Keys,
        #[serde(default)]
        context: Context,
    },
    /// A mouse binding as your change, over the factory's mouse map.
    BindMouse { binding: MouseBinding },
    /// A mouse binding taken away, as your change.
    UnbindMouse {
        place: String,
        #[serde(default)]
        held: Modifiers,
    },
    /// Your change to a mouse binding undone: the factory's again.
    ResetMouse {
        place: String,
        #[serde(default)]
        held: Modifiers,
    },
    /// The mouse map as it stands: every place, keys and behaviour, and
    /// the behaviours each place offers (a read, answered by the window).
    ListMouse,
}

/// Why a key-binding action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum KeyError {
    #[error("there's no profile called {name}")]
    NoSuchProfile { name: String },
    #[error("there's already a profile called {name}")]
    ProfileExists { name: String },
    #[error("a profile needs a name")]
    NoName,
    #[error("a binding needs keys")]
    NoKeys,
    #[error("a held binding is one key, held and let go")]
    HeldIsOneKey,
    #[error("there's no action called {name}")]
    UnknownAction { name: String },
    #[error("{keys} in {context:?} already runs {bound_to}, or starts or is started by keys that do")]
    Conflict { keys: String, context: Context, bound_to: String },
    #[error("{keys} isn't bound there")]
    NotBound { keys: String },
    #[error("a mouse binding needs a place and what it does")]
    NoMouse,
}

/// The JSON Schema of [`KeyAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(KeyAction)
}

#[cfg(test)]
mod tests;
