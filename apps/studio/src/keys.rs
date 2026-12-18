//! Keys: the keymap (the factory's, `factory-settings`, with a person's own
//! over it, read into the `key-bindings` contract) looked up as keys are
//! pressed, and what a binding names turned into the named actions the
//! window's one `execute` runs.
//!
//! A binding runs what its file says. A named action (`transport.play`)
//! runs as it is. A Studio command (`command.play_stop`) is worked out
//! from what the window shows now (`timeline_view_model::commands`):
//! play/stop depends on whether it's playing, delete on what's selected.
//! An id no command does yet is said to be not served. A zoom key's frame
//! (`z z`, `z v`) is worked out here, from the lanes as drawn ([`zoom`]).

pub mod zoom;

use actions::Action;
use key_bindings::{Chord, Command, KeyBindings, Modifiers};
use timeline_view_model::Edit;
use timeline_view_model::commands::{self, Asked};

use crate::studio::named;

/// The keymap a window uses: the factory's, with the person's own files in
/// `yours` (their Keymaps folder) over it. A file of theirs that doesn't
/// read is left out, and said.
pub fn bindings(yours: Option<&std::path::Path>) -> KeyBindings {
    let (profile, unread) = factory_settings::keymaps::keymap(yours);
    for (file, why) in unread {
        tracing::warn!(%file, %why, "keys: a keymap file of yours didn't read; the factory's keys stand for it");
    }
    let active = Some(profile.name.clone());
    KeyBindings::from_profiles(vec![profile], active)
}

/// A key as the window reports it, with the modifiers held, as the
/// profiles write it: [`key_bindings::Chord::from_key`] (Signal reads keys
/// the same way).
pub fn chord(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<Chord> {
    Chord::from_key(key, Modifiers { ctrl, alt, shift, meta })
}

/// The letter or digit a physical key code names (`KeyV` is `v`,
/// `Digit1` is `1`): what a key pressed with Option (Alt) is, since macOS
/// types a symbol for it. `None` for any other key.
pub fn under_alt(code: &str) -> Option<String> {
    let one = code.strip_prefix("Key").or_else(|| code.strip_prefix("Digit"))?;
    let mut chars = one.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase().to_string()),
        _ => None,
    }
}

/// The key a key-up names, as [`chord`] names it when it goes down (a
/// key-up matches by key, whatever modifiers are still held).
pub fn released(key: &str) -> Option<String> {
    chord(key, false, false, false, false).map(|chord| chord.key)
}

/// The actions a Studio command in `run` asks for now, in order; `None`
/// when `run` names no command (a named action, run as it is, or an id
/// not served).
pub fn command_actions(run: &action_call::Call, now: &commands::Now<'_>) -> Option<Vec<Action>> {
    let command = Command::of_call(run)?;
    Some(actions(commands::resolve(command, now)))
}

/// What a command asked for, as named actions, in order: a project edit
/// of several actions is its actions (run together, one step).
pub fn actions(asked: Vec<Asked>) -> Vec<Action> {
    let mut out = Vec::new();
    for asked in asked {
        match asked {
            Asked::Edit(Edit::Project(action)) => out.extend(named(action)),
            Asked::Edit(Edit::Together(actions)) => out.extend(actions.into_iter().filter_map(named)),
            Asked::Edit(Edit::Timeline(action)) => out.push(action.into()),
            Asked::Edit(Edit::Transport(action)) => out.push(action.into()),
            // No command asks the engine to listen to the audio.
            Asked::Edit(Edit::Engine(_)) => {}
            Asked::History(action) => out.push(action.into()),
            Asked::Recorder(action) => out.push(action.into()),
            Asked::Screenset(slot) => out.push(workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Slot(slot) }.into()),
        }
    }
    out
}

/// Whether the window does what `binding` runs: a Studio command or a
/// named action (a REAPER id the profile still names is not served yet).
pub fn served(binding: &key_bindings::Binding) -> bool {
    Command::of_call(&binding.run).is_some() || actions::is_action(&binding.run.name)
}

#[cfg(test)]
mod tests {
    use key_bindings::{Binding, Context, Keys, Lookup};
    use timeline_view_model::commands::Now;

    use super::*;

    fn keys(chord: Chord) -> String {
        Keys(vec![chord]).to_string()
    }

    #[test]
    fn keys_are_named_as_the_profiles_write_them() {
        let k = |key, ctrl, alt, shift| keys(chord(key, ctrl, alt, shift, false).expect("a key"));
        assert_eq!(k(" ", false, false, false), "<space>");
        assert_eq!(k(" ", false, false, true), "<S-space>");
        assert_eq!(k("z", true, false, false), "<C-z>");
        assert_eq!(k("Z", true, false, true), "<C-S-z>", "Ctrl+Shift+Z is z with both held");
        assert_eq!(k("D", false, false, true), "D", "Shift+D alone is the capital");
        assert_eq!(k("+", false, false, true), "<plus>", "+'s Shift is in it");
        assert_eq!(k("Delete", false, false, false), "<delete>");
        assert_eq!(k("ArrowLeft", false, false, false), "<left>");
        assert_eq!(keys(chord("F3", true, false, false, false).expect("an F-key")), "<C-F3>");
        assert!(chord("Shift", false, false, true, false).is_none(), "a modifier alone is no key");
        assert_eq!(released("ArrowLeft").as_deref(), Some("left"));
        assert_eq!(released("z").as_deref(), Some("z"));
    }

    /// The window's chords are the keymap's, on ⌘ and on Ctrl alike, so
    /// rebinding one changes what it does: none is handled before it.
    #[test]
    fn the_windows_chords_are_the_keymaps() {
        let bound = bindings(None);
        let run = |notation: &str| match bound.lookup(&Context::Main, &Keys::parse(notation).expect("keys")) {
            Lookup::Run(binding) => binding.run.clone(),
            _ => panic!("{notation} is bound"),
        };
        for held in ["C", "D"] {
            assert_eq!(run(&format!("<{held}-,>")), Command::OpenSettings.call());
            assert_eq!(run(&format!("<{held}-S-,>")), Command::OpenAudioSettings.call());
            assert_eq!(run(&format!("<{held}-n>")), Command::NewProject.call());
            assert_eq!(run(&format!("<{held}-o>")), Command::OpenProject.call());
            assert_eq!(run(&format!("<{held}-S-l>")), Command::ToggleLightsManual.call());
            for slot in 1..=9u8 {
                assert_eq!(run(&format!("<{held}-{slot}>")), Command::RecallScreenset { slot }.call());
            }
        }
    }

    #[test]
    fn a_command_runs_as_the_actions_it_asks_for() {
        let project = project::ProjectState::default();
        let timeline = timeline::Timeline::default();
        let now = Now { project: &project, timeline: &timeline, playing: true, looping: false, metronome: false, playhead: 0.0, loop_range: None };
        assert_eq!(command_actions(&Command::PlayStop.call(), &now), Some(vec![transport::TransportAction::Stop.into()]));
        assert_eq!(command_actions(&Command::Undo.call(), &now), Some(vec![project::HistoryAction::Undo.into()]));
        assert_eq!(command_actions(&Command::ToggleRecording.call(), &now), Some(vec![recording::RecorderAction::ToggleRecording.into()]));
        assert_eq!(
            command_actions(&Command::RecallScreenset { slot: 2 }.call(), &now),
            Some(vec![workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Slot(2) }.into()])
        );
        assert_eq!(command_actions(&action_call::Call::new("transport.play"), &now), None, "an action runs as named");
    }

    #[test]
    fn a_project_edit_of_several_actions_runs_as_its_actions() {
        let removed = actions(vec![Asked::Edit(Edit::Together(vec![
            item::ItemAction::RemoveItem { id: item::ItemId(1) }.into(),
            item::ItemAction::RemoveItem { id: item::ItemId(2) }.into(),
        ]))]);
        assert_eq!(removed, [item::ItemAction::RemoveItem { id: item::ItemId(1) }.into(), item::ItemAction::RemoveItem { id: item::ItemId(2) }.into()]);
    }

    #[test]
    fn the_window_serves_commands_and_named_actions_and_not_unread_ids() {
        let bind = |name: &str| Binding { keys: Keys::parse("x").expect("keys"), context: Context::Global, run: action_call::Call::new(name), description: None };
        assert!(served(&bind("command.play_stop")));
        assert!(served(&bind("transport.play")));
        assert!(!served(&bind("40001")), "a name nothing answers to");
    }

    #[test]
    fn option_v_is_v_on_a_mac_whatever_symbol_it_types() {
        assert_eq!(super::under_alt("KeyV").as_deref(), Some("v"));
        assert_eq!(super::under_alt("Digit3").as_deref(), Some("3"));
        assert_eq!(super::under_alt("Space"), None);
        let chord = super::chord("v", false, true, false, false).expect("a chord");
        assert_eq!((chord.key.as_str(), chord.modifiers.alt), ("v", true));
    }

    #[test]
    fn the_factory_keymaps_j_and_k_step_the_track_selection() {
        let keys = bindings(None);
        for (notation, by) in [("j", 1), ("k", -1)] {
            let Lookup::Run(binding) = keys.lookup(&Context::Main, &Keys::parse(notation).expect("keys")) else { panic!("{notation} is bound") };
            assert_eq!(Command::of_call(&binding.run), Some(Command::StepTrack { by, extend: false }), "{notation}");
        }
    }
}
