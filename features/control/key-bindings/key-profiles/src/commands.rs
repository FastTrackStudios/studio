//! The profiles' action ids as Studio's own [`Command`]s: the files were
//! written for REAPER and name its actions by number (`40285`) or by an
//! extension's name (`FTS_COMP_NEXT`); reading a profile turns each into
//! the command it asks for ([`crate::bridge`]). Old Studio's
//! `daw-view-kit::keys::action_of` (lines 72-176 at 6985ad98f), the ids
//! this window does.
//!
//! An id with no command yet stays as the file has it, and is listed in
//! [`not_yet`] (the arrangement's, then the MIDI editor's: the same number
//! is another action in REAPER's MIDI section). A test holds the lists to
//! the shipped profiles: every bound id is a command, an action, or listed.

use key_bindings::{Command, Context};

pub mod not_yet;

/// The command a REAPER (or FTS extension) action id bound in `context`
/// asks for; `None` for one not done yet. In the MIDI editor (REAPER's
/// MIDI section, its own numbers) only undo and redo are commands yet.
#[must_use]
pub fn command(id: &str, context: &Context) -> Option<Command> {
    if matches!(context, Context::Midi | Context::MidiInline) {
        return match id {
            "40013" => Some(Command::Undo),
            "40014" => Some(Command::Redo),
            _ => None,
        };
    }
    Some(match id {
        "40044" => Command::PlayStop,
        "1007" => Command::Play,
        "1016" => Command::Stop,
        "40042" => Command::GoToStart,
        "1013" => Command::ToggleRecording,
        "1068" => Command::ToggleRepeat,
        "40364" => Command::ToggleMetronome,
        // To the next bar, and to the current or previous one.
        "40837" | "40222" => Command::MoveCursorBars { by: 1 },
        "40838" => Command::MoveCursorBars { by: -1 },
        // To the grid division: a beat is the arrangement's step (old Studio's).
        "40646" | "40104" => Command::MoveCursorBeats { by: -1 },
        "40647" | "40105" => Command::MoveCursorBeats { by: 1 },
        "40172" => Command::StepMarker { by: -1 },
        "40173" => Command::StepMarker { by: 1 },
        "40157" => Command::InsertMarker,
        "40029" => Command::Undo,
        "40030" => Command::Redo,
        "40285" => Command::StepTrack { by: 1, extend: false },
        "40286" => Command::StepTrack { by: -1, extend: false },
        "40421" => Command::StepTrack { by: 1, extend: true },
        "40420" => Command::StepTrack { by: -1, extend: true },
        "40035" | "40182" => Command::SelectAllItems,
        // "Remove time selection and loop points", "Unselect all items":
        // Escape, nothing selected (old Studio's ClearSelection).
        "40020" | "40289" => Command::ClearSelection,
        "40006" | "40697" => Command::DeleteSelectedItems,
        "40757" => Command::SplitAtCursor,
        "40719" => Command::MuteSelectedItems,
        "40280" => Command::SoloSelectedTracks,
        "40281" => Command::MuteSelectedTracks,
        "1012" => Command::ZoomIn,
        "1011" => Command::ZoomOut,
        "1157" => Command::ToggleSnap,
        _ => return numbered(id),
    })
}

/// "Go to marker 1" to 10 (40161 to 40170) and "Load screenset 1" to 10
/// (40454 to 40463).
fn numbered(id: &str) -> Option<Command> {
    let id: u32 = id.parse().ok()?;
    match id {
        40161..=40170 => Some(Command::GoToMarker { number: id - 40160 }),
        40454..=40463 => Some(Command::RecallScreenset { slot: u8::try_from(id - 40453).ok()? }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use key_bindings::{Command, Context};

    use super::{command, not_yet};
    use crate::embedded::{PROFILES, profile};

    /// What one shipped binding is: a command, an action named as such, or a listed not yet.
    #[derive(Debug, PartialEq)]
    enum Is {
        Command,
        Action,
        NotYet,
        Unlisted(String),
    }

    fn midi(context: &Context) -> bool {
        matches!(context, Context::Midi | Context::MidiInline)
    }

    #[test]
    fn every_shipped_binding_is_a_command_an_action_or_listed_as_not_yet() {
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut unlisted = Vec::new();
        for (slug, _) in PROFILES {
            let loaded = profile(slug).expect("the profile reads");
            for binding in &loaded.profile.bindings {
                let name = binding.run.name.as_str();
                let listed = if midi(&binding.context) { not_yet::MIDI_EDITOR } else { not_yet::ARRANGEMENT };
                let is = if Command::of_call(&binding.run).is_some() {
                    Is::Command
                } else if name.contains('.') {
                    Is::Action
                } else if listed.iter().any(|(id, _)| *id == name) {
                    Is::NotYet
                } else {
                    Is::Unlisted(format!("{slug} {:?} {} {name}", binding.context, binding.keys))
                };
                match is {
                    Is::Command => *counts.entry("command").or_default() += 1,
                    Is::Action => *counts.entry("action").or_default() += 1,
                    Is::NotYet => *counts.entry("not yet").or_default() += 1,
                    Is::Unlisted(what) => unlisted.push(what),
                }
            }
        }
        assert!(unlisted.is_empty(), "bound, but neither a command nor listed as not yet: {unlisted:#?}");
        assert!(counts["command"] >= 100, "{counts:?}");
        assert_eq!(counts.values().sum::<usize>(), 685, "every shipped binding counted: {counts:?}");
    }

    #[test]
    fn nothing_listed_as_not_yet_is_a_command_or_unbound() {
        let mut bound: BTreeSet<(bool, String)> = BTreeSet::new();
        for (slug, _) in PROFILES {
            for binding in &profile(slug).expect("reads").profile.bindings {
                bound.insert((midi(&binding.context), binding.run.name.clone()));
            }
        }
        for (in_midi, list) in [(false, not_yet::ARRANGEMENT), (true, not_yet::MIDI_EDITOR)] {
            for (id, what) in list {
                let context = if in_midi { Context::Midi } else { Context::Global };
                assert_eq!(command(id, &context), None, "{id} ({what}) is a command now: take it off the list");
                assert!(bound.contains(&(in_midi, (*id).to_owned())), "{id} ({what}) isn't bound there any more");
            }
        }
    }

    #[test]
    fn the_default_profiles_keys_are_studios_commands() {
        let loaded = crate::embedded::fasttrackstudio().expect("reads");
        let runs = |notation: &str| {
            let keys = key_bindings::Keys::parse(notation).expect("keys");
            let binding = loaded.profile.bindings.iter().find(|binding| binding.keys == keys && !midi(&binding.context)).expect("bound");
            Command::of_call(&binding.run)
        };
        assert_eq!(runs("j"), Some(Command::StepTrack { by: 1, extend: false }), "j: the next track");
        assert_eq!(runs("k"), Some(Command::StepTrack { by: -1, extend: false }), "k: the one before");
        assert_eq!(runs("<S-j>"), Some(Command::StepTrack { by: 1, extend: true }));
        assert_eq!(runs("<space>"), Some(Command::PlayStop));
        assert_eq!(runs("<C-z>"), Some(Command::Undo));
        assert_eq!(command("40458", &Context::Global), Some(Command::RecallScreenset { slot: 5 }));
        assert_eq!(command("40170", &Context::Global), Some(Command::GoToMarker { number: 10 }));
        assert_eq!(command("40044", &Context::Midi), None, "the MIDI editor's ids are its own");
    }
}
