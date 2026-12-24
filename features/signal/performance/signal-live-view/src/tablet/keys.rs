//! Signal's keys: its commands bound in Studio's key-bindings
//! (`key_bindings`: a [`Binding`] runs a call by name, here
//! `signal.undo`…, in the context `signal`), so they read, conflict and
//! show as Studio's do. [`defaults`] are the ones with a modifier (Ctrl,
//! and ⌘ on a Mac); the player's own (`keys.json` in Signal's home, a
//! key-bindings profile) replace a command's defaults ([`bindings`]).
//! [`hint`] is a command's keys as a tooltip says them.

use super::block_menu::Act;
use action_call::Call;
use key_bindings::{Binding, Chord, Context, KeyBindings, Keys, Lookup, Modifiers, Profile};

/// The context Signal's bindings are in.
pub const CONTEXT: &str = "signal";
/// The profile they make.
pub const PROFILE: &str = "Signal";

/// What a key can ask of Signal's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Undo,
    Redo,
    /// An empty patch, beside the one playing in its stack.
    NewPatch,
    /// The patch playing, copied beside it.
    Duplicate,
    NewStack,
    Perform,
    Build,
    Chart,
    Routing,
    Browser,
    Arrangement,
    /// The rig's changes saved in the library.
    Save,
    /// To the block picked in the chain.
    Block(Act),
    /// The progress bar shown or put away.
    ProgressBar,
    /// The rig as it's played on stage, over the whole page, or put away.
    Stage,
    /// Whatever sounds cut off.
    Panic,
}

/// Each command, its call's name, what it's called, and its default keys.
const COMMANDS: [(Command, &str, &str, &[&str]); 23] = [
    (Command::Undo, "signal.undo", "Undo", &["<C-z>", "<D-z>"]),
    (Command::Save, "signal.save", "Save", &["<C-s>", "<D-s>"]),
    (Command::Redo, "signal.redo", "Redo", &["<C-S-z>", "<D-S-z>", "<C-y>"]),
    (Command::NewPatch, "signal.new_patch", "New preset", &["<C-n>", "<D-n>"]),
    (Command::Duplicate, "signal.duplicate", "Duplicate", &["<C-d>", "<D-d>"]),
    (Command::NewStack, "signal.new_stack", "New stack", &["<C-A-n>", "<D-A-n>"]),
    (Command::Perform, "signal.view_perform", "Perform", &["<A-1>"]),
    (Command::Build, "signal.view_build", "Build", &["<A-2>"]),
    (Command::Chart, "signal.view_chart", "Chart", &["<A-3>"]),
    (Command::Routing, "signal.view_routing", "Routing", &["<A-4>"]),
    (Command::Browser, "signal.view_browser", "Browser", &["<A-5>", "<C-b>", "<D-b>"]),
    (Command::Arrangement, "signal.view_arrangement", "Arrangement", &["<A-6>"]),
    (Command::Block(Act::Bypass), "signal.block_bypass", "Bypass block", &["<A-b>"]),
    (Command::Block(Act::Replace), "signal.block_replace", "Replace block", &["<A-r>"]),
    (Command::Block(Act::Copy), "signal.block_copy", "Copy block", &["<C-c>", "<D-c>"]),
    (Command::Block(Act::Cut), "signal.block_cut", "Cut block", &["<C-x>", "<D-x>"]),
    (Command::Block(Act::Paste), "signal.block_paste", "Paste block", &["<C-v>", "<D-v>"]),
    (
        Command::Block(Act::Delete),
        "signal.block_delete",
        "Delete block",
        &["<C-BS>", "<D-BS>"],
    ),
    (
        Command::Block(Act::Earlier),
        "signal.block_earlier",
        "Move block earlier",
        &["<A-Left>"],
    ),
    (Command::Block(Act::Later), "signal.block_later", "Move block later", &["<A-Right>"]),
    (Command::ProgressBar, "signal.progress_bar", "Progress bar", &["<C-p>", "<D-p>"]),
    (Command::Stage, "signal.view_stage", "Stage", &["<A-7>"]),
    (Command::Panic, "signal.panic", "Panic", &["<A-.>"]),
];

impl Command {
    /// Its call's name (`signal.undo`).
    #[must_use]
    pub fn name(self) -> &'static str {
        COMMANDS.iter().find(|(c, ..)| *c == self).map_or("", |(_, name, ..)| name)
    }

    /// The command a call names.
    #[must_use]
    pub fn named(name: &str) -> Option<Command> {
        COMMANDS.iter().find(|(_, n, ..)| *n == name).map(|(c, ..)| *c)
    }
}

/// Signal's default bindings.
#[must_use]
pub fn defaults() -> Profile {
    let bindings = COMMANDS
        .iter()
        .flat_map(|(_, name, label, keys)| {
            keys.iter().filter_map(move |k| {
                Some(Binding {
                    keys: Keys::parse(k)?,
                    context: Context::Custom(CONTEXT.into()),
                    run: Call::new(*name),
                    description: Some((*label).into()),
                    release: None,
                })
            })
        })
        .collect();
    Profile {
        name: PROFILE.into(),
        bindings,
        labels: Vec::new(),
    }
}

/// The bindings in use: the defaults, each command the player bound
/// (`own`, a profile's bindings) taking only theirs.
#[must_use]
pub fn bindings(own: Option<&Profile>) -> KeyBindings {
    let mut profile = defaults();
    if let Some(own) = own {
        let rebound: Vec<&str> = own.bindings.iter().map(|b| b.run.name.as_str()).collect();
        profile.bindings.retain(|b| !rebound.contains(&b.run.name.as_str()));
        profile.bindings.extend(
            own.bindings
                .iter()
                .filter(|b| Command::named(&b.run.name).is_some())
                .cloned()
                .map(|b| Binding {
                    context: Context::Custom(CONTEXT.into()),
                    ..b
                }),
        );
    }
    KeyBindings::from_profiles(vec![profile], Some(PROFILE.into()))
}

/// The command a key pressed runs, if any.
#[must_use]
pub fn command(bindings: &KeyBindings, chord: Chord) -> Option<Command> {
    match bindings.lookup(&Context::Custom(CONTEXT.into()), &Keys(vec![chord])) {
        Lookup::Run(binding) => Command::named(&binding.run.name),
        Lookup::Prefix | Lookup::Miss => None,
    }
}

/// A command's first key as a tooltip says it: ⌘ on a Mac, Ctrl elsewhere
/// (`mac`); empty when it has none for this computer.
#[must_use]
pub fn hint(bindings: &KeyBindings, command: Command, mac: bool) -> String {
    let Some(profile) = bindings.profiles().iter().find(|p| p.name == PROFILE) else {
        return String::new();
    };
    profile
        .bindings
        .iter()
        .filter(|b| b.run.name == command.name())
        .filter(|b| b.keys.0.len() == 1)
        .map(|b| b.keys.0[0].clone())
        .find(|chord| if mac { !chord.modifiers.ctrl } else { !chord.modifiers.meta })
        .map(|chord| spoken(&chord, mac))
        .unwrap_or_default()
}

/// A chord as a person reads it: `⇧⌘Z`, `Ctrl+Shift+Z`, `⌥2`.
fn spoken(chord: &Chord, mac: bool) -> String {
    let Modifiers { ctrl, alt, shift, meta } = chord.modifiers;
    let key = match chord.key.as_str() {
        "space" => "Space".to_owned(),
        k => k.to_uppercase(),
    };
    if mac {
        let marks = [(ctrl, "⌃"), (alt, "⌥"), (shift, "⇧"), (meta, "⌘")];
        let mut out: String = marks.iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect();
        out.push_str(&key);
        return out;
    }
    let names = [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift"), (meta, "Super")];
    let mut parts: Vec<String> = names.iter().filter(|(on, _)| *on).map(|(_, n)| (*n).to_owned()).collect();
    parts.push(key);
    parts.join("+")
}

/// Whether this computer is a Mac (or an iPad): ⌘ the modifier.
#[must_use]
pub fn on_mac() -> bool {
    cfg!(any(target_os = "macos", target_os = "ios"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Chord {
        Chord::from_key(key, Modifiers { ctrl, alt, shift, meta }).expect("a key")
    }

    #[test]
    fn every_command_has_keys_and_one_name_each() {
        let all = defaults();
        for (command, name, ..) in COMMANDS {
            assert!(all.bindings.iter().any(|b| b.run.name == name), "{name} bound");
            assert_eq!(Command::named(name), Some(command));
        }
        let bindings = bindings(None);
        for b in &all.bindings {
            assert_eq!(
                all.conflict(&b.keys, &b.context, b.is_held()).map(|c| &c.run),
                Some(&b.run),
                "{} held by one command only",
                b.keys
            );
        }
        assert_eq!(command(&bindings, press("z", true, false, false, false)), Some(Command::Undo));
    }

    #[test]
    fn a_key_runs_its_command_with_ctrl_or_cmd_and_a_plain_key_none() {
        let b = bindings(None);
        assert_eq!(command(&b, press("z", false, false, false, true)), Some(Command::Undo), "⌘Z");
        assert_eq!(
            command(&b, press("Z", true, false, true, false)),
            Some(Command::Redo),
            "Ctrl+Shift+Z"
        );
        assert_eq!(command(&b, press("n", true, true, false, false)), Some(Command::NewStack));
        assert_eq!(command(&b, press("4", false, true, false, false)), Some(Command::Routing));
        assert_eq!(command(&b, press("b", false, false, false, true)), Some(Command::Browser));
        assert_eq!(
            command(&b, press("z", false, false, false, false)),
            None,
            "no modifier, nothing (yet: the owner's call)"
        );
        assert_eq!(command(&b, press(" ", false, false, false, false)), None);
    }

    #[test]
    fn the_players_own_keys_replace_a_commands_defaults() {
        let own = Profile {
            name: "mine".into(),
            bindings: vec![Binding {
                keys: Keys::parse("<C-u>").expect("keys"),
                context: Context::Global,
                run: Call::new("signal.undo"),
                description: None,
                release: None,
            }],
            labels: Vec::new(),
        };
        let b = bindings(Some(&own));
        assert_eq!(command(&b, press("u", true, false, false, false)), Some(Command::Undo));
        assert_eq!(command(&b, press("z", true, false, false, false)), None, "the default gone");
        assert_eq!(
            command(&b, press("y", true, false, false, false)),
            Some(Command::Redo),
            "the rest kept"
        );
    }

    #[test]
    fn a_hint_says_the_keys_as_this_computer_writes_them() {
        let b = bindings(None);
        assert_eq!(hint(&b, Command::Undo, true), "⌘Z");
        assert_eq!(hint(&b, Command::Redo, true), "⇧⌘Z");
        assert_eq!(hint(&b, Command::Undo, false), "Ctrl+Z");
        assert_eq!(hint(&b, Command::NewStack, false), "Ctrl+Alt+N");
        assert_eq!(hint(&b, Command::Routing, true), "⌥4");
    }
}
