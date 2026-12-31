//! The factory's keymap, and a person's over it.

use std::path::Path;

use key_profiles::Definitions;

/// The keymap's name, as the window lists it.
pub const NAME: &str = "Studio";

/// The factory's keymap files, by name: `profile.styx` lists the sections
/// in the order they're read.
pub const STUDIO: &[(&str, &str)] = &[
    ("audio.styx", include_str!("../keymaps/studio/audio.styx")),
    ("tuning.styx", include_str!("../keymaps/studio/tuning.styx")),
    ("chart.styx", include_str!("../keymaps/studio/chart.styx")),
    ("editing.styx", include_str!("../keymaps/studio/editing.styx")),
    ("midi.styx", include_str!("../keymaps/studio/midi.styx")),
    ("navigation.styx", include_str!("../keymaps/studio/navigation.styx")),
    ("options.styx", include_str!("../keymaps/studio/options.styx")),
    ("profile.styx", include_str!("../keymaps/studio/profile.styx")),
    ("scrolling.styx", include_str!("../keymaps/studio/scrolling.styx")),
    ("stage.styx", include_str!("../keymaps/studio/stage.styx")),
    ("transport.styx", include_str!("../keymaps/studio/transport.styx")),
    ("views.styx", include_str!("../keymaps/studio/views.styx")),
];

/// The arrangement's mouse map (each gesture it's meant to have, as
/// modifiers and what they do).
pub const MOUSE_PROFILE: &str = include_str!("../keymaps/studio/mouse-profile.styx");

/// The factory's keymap as its files define it.
#[must_use]
pub fn factory() -> Definitions {
    let read = |name: &str| STUDIO.iter().find(|(file, _)| *file == name).map(|(_, text)| (*text).to_owned());
    key_profiles::definitions_from(read)
        .map(|(_, definitions)| definitions)
        .unwrap_or_default()
}

/// A person's keymap files in `folder` (every `.styx` section there, by
/// name), and each that didn't read with why; none when there's no folder.
#[must_use]
pub fn yours(folder: &Path) -> (Definitions, Vec<(String, String)>) {
    let Ok(read) = std::fs::read_dir(folder) else {
        return (Definitions::default(), Vec::new());
    };
    let mut files: Vec<_> = read
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "styx"))
        .collect();
    files.sort();
    let mut out = Definitions::default();
    let mut unread = Vec::new();
    for path in files {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read_to_string(&path)
            .map_err(|why| why.to_string())
            .and_then(|text| Definitions::of_section(&text))
        {
            Ok(section) => out = out.then(section),
            Err(why) => unread.push((name, why)),
        }
    }
    (out, unread)
}

/// The keymap a window uses: the factory's, then a person's own from
/// `folder` (theirs win on the same keys), and the files of theirs that
/// didn't read.
#[must_use]
pub fn keymap(folder: Option<&Path>) -> (key_bindings::Profile, Vec<(String, String)>) {
    let (yours, unread) = folder.map(yours).unwrap_or_default();
    (factory().then(yours).profile(NAME), unread)
}

#[cfg(test)]
mod tests {
    use key_bindings::{Command, Context, CursorStep, Keys};

    use super::*;

    fn bound(profile: &key_bindings::Profile, keys: &str) -> Option<String> {
        let keys = Keys::parse(keys)?;
        profile
            .bindings
            .iter()
            .find(|binding| binding.keys == keys && binding.context == Context::Global)
            .map(|binding| binding.run.name.clone())
    }

    #[test]
    fn track_shortcuts_resolve_in_the_arrangement() {
        let profile = factory().profile(NAME);
        for (key, command) in [
            ("<C-A-S-d>", "command.duplicate_tracks"),
            ("<D-A-S-d>", "command.duplicate_tracks"),
            ("<C-A-S-g>", "command.wrap_tracks"),
            ("<D-A-S-g>", "command.wrap_tracks"),
        ] {
            let keys = Keys::parse(key).unwrap();
            let found: Vec<_> = profile
                .bindings
                .iter()
                .filter(|b| b.keys == keys && b.context == Context::Main)
                .map(|b| b.run.name.as_str())
                .collect();
            assert_eq!(found, [command]);
        }
    }

    #[test]
    fn region_and_section_keys_go_both_ways() {
        let profile = factory().profile(NAME);
        for (key, by, sections) in [("<A-[>", -1, false), ("<A-]>", 1, false), ("<C-[>", -1, true), ("<C-]>", 1, true)] {
            let keys = Keys::parse(key).expect("shortcut");
            let binding = profile
                .bindings
                .iter()
                .find(|b| b.keys == keys && b.context == Context::Global)
                .expect("bound");
            let command = Command::StepRegion { by, sections };
            assert_eq!(Command::of_call(&binding.run), Some(command), "{key}");
            assert_eq!(Command::of_call(&command.call()), Some(command));
        }
    }

    #[test]
    fn item_navigation_keys_step_in_both_directions() {
        let profile = factory().profile(NAME);
        for (keys, back) in [("<A-.>", false), ("<A-,>", true)] {
            let keys = Keys::parse(keys).expect("item shortcut");
            let binding = profile
                .bindings
                .iter()
                .find(|b| b.keys == keys && b.context == Context::Global)
                .expect("bound");
            assert_eq!(Command::of_call(&binding.run), Some(Command::SelectNextItem { back }));
        }
    }

    #[test]
    fn hit_keys_leave_the_arrangement_commands_in_place() {
        let profile = factory().profile(NAME);
        assert_eq!(bound(&profile, "<backspace>").as_deref(), Some("command.delete_selected_items"));
        assert_eq!(bound(&profile, "q").as_deref(), Some("edit.quantize_events"));
        let hits = Context::Custom("hits".into());
        for chord in ["q", "<S-q>", "<A-q>", "<backspace>", "<tab>", "<S-tab>"] {
            let keys = Keys::parse(chord).expect("a hit shortcut");
            assert!(profile.bindings.iter().any(|b| b.context == hits && b.keys == keys), "{chord}");
        }
    }

    #[test]
    fn every_factory_key_runs_something_studio_does() {
        let profile = factory().profile(NAME);
        assert!(profile.bindings.len() > 50, "the factory's keys: {}", profile.bindings.len());
        let unserved: Vec<String> = profile
            .bindings
            .iter()
            .filter(|binding| {
                Command::of_call(&binding.run).is_none()
                    && !actions::is_action(&binding.run.name)
                    && tuning_editor::TuningKey::named(&binding.run.name).is_none()
            })
            .map(|binding| format!("{} → {}", binding.keys, binding.run.name))
            .collect();
        assert!(unserved.is_empty(), "keys that run nothing: {unserved:#?}");
    }

    #[test]
    fn b_and_i_show_the_browser_and_the_inspector_and_z_is_the_zoom_menu() {
        let profile = factory().profile(NAME);
        assert_eq!(bound(&profile, "b").as_deref(), Some("command.toggle_browser"));
        assert_eq!(bound(&profile, "i").as_deref(), Some("command.toggle_inspector"));
        assert_eq!(bound(&profile, "z z").as_deref(), Some("command.zoom_all"));
        let z = Keys::parse("z").expect("z");
        assert!(
            profile.labels.iter().any(|label| label.keys == z && label.label == "Zoom"),
            "z opens the Zoom menu"
        );
        let screenset = profile
            .bindings
            .iter()
            .find(|binding| Some(&binding.keys) == Keys::parse("<D-2>").as_ref())
            .map(|binding| Command::of_call(&binding.run));
        assert_eq!(
            screenset,
            Some(Some(Command::RecallScreenset { slot: 2 })),
            "a command's arguments come through"
        );
    }

    #[test]
    fn the_midi_editors_keys_are_the_keymaps_in_its_context() {
        let keys = key_bindings::KeyBindings::from_profiles(vec![factory().profile(NAME)], Some(NAME.into()));
        let run = |keys_: &str| match keys.lookup(&Context::Midi, &Keys::parse(keys_).expect("keys")) {
            key_bindings::Lookup::Run(binding) => Command::of_call(&binding.run),
            _ => None,
        };
        assert_eq!(run("<C-a>"), Some(Command::MidiSelectAll));
        assert_eq!(run("<D-a>"), Some(Command::MidiSelectAll));
        assert_eq!(
            run("<delete>"),
            Some(Command::MidiDeleteNotes),
            "in the MIDI editor, not the arrangement's delete"
        );
        assert_eq!(run("<S-up>"), Some(Command::MidiTransposeNotes { semitones: 12 }));
        assert_eq!(run("<left>"), Some(Command::MidiNudgeNotes { cells: -1 }));
        assert_eq!(run("b"), Some(Command::MidiSpellFlats), "the editor's b, not the browser");
        assert_eq!(run("#"), Some(Command::MidiSpellSharps));
        assert_eq!(run("<escape>"), Some(Command::MidiSelectNone));
        let moved = |to, by, extend| Some(Command::MidiMoveCursor { to, by, extend });
        assert_eq!(run("<tab>"), moved(CursorStep::Note, 1, false), "not the arrangement's next attack");
        assert_eq!(run("["), moved(CursorStep::Chord, -1, false));
        assert_eq!(run("<S-pagedown>"), moved(CursorStep::Bar, 1, true));
        assert_eq!(
            run("<A-left>"),
            Some(Command::MidiLengthenNotes { cells: -1 }),
            "not the song before"
        );
        assert_eq!(run("<C-up>"), Some(Command::MidiChangeVelocity { by: 8 }));
        assert_eq!(run("i"), Some(Command::MidiInsertNote));
        assert_eq!(run("t"), Some(Command::MidiTieNotes));
    }

    /// Another set of keys is a file like the factory's: the same commands
    /// under other keys, the editor none the wiser.
    #[test]
    fn a_persons_own_keys_for_the_midi_editor_go_over_the_factorys() {
        let theirs = r#"bindings (
            {keys "<left>", action "command.midi_move_cursor to=beat by=-1 extend=false", context @Midi, desc "A beat back"}
            {keys "z c", action "command.midi_move_cursor to=chord by=1 extend=true", context @Midi, desc "The next chord too"}
            {keys "+", action "command.midi_change_velocity by=1", context @Midi, desc "A step louder"}
        )"#;
        let theirs = Definitions::of_section(theirs).expect("a keymap");
        let keys = key_bindings::KeyBindings::from_profiles(vec![factory().then(theirs).profile("Mine")], Some("Mine".into()));
        let run = |keys_: &str| match keys.lookup(&Context::Midi, &Keys::parse(keys_).expect("keys")) {
            key_bindings::Lookup::Run(binding) => Command::of_call(&binding.run),
            _ => None,
        };
        let moved = |to, by, extend| Some(Command::MidiMoveCursor { to, by, extend });
        assert_eq!(run("<left>"), moved(CursorStep::Beat, -1, false));
        assert_eq!(run("z c"), moved(CursorStep::Chord, 1, true));
        assert_eq!(run("+"), Some(Command::MidiChangeVelocity { by: 1 }));
        assert_eq!(run("<tab>"), moved(CursorStep::Note, 1, false), "the rest is the factory's");
    }

    #[test]
    fn every_key_of_the_note_editor_is_bound_in_its_context() {
        let context = Context::Custom("tuning".into());
        let profile = factory().profile(NAME);
        let bound: Vec<_> = profile
            .bindings
            .iter()
            .filter(|binding| binding.context == context)
            .filter_map(|binding| tuning_editor::TuningKey::named(&binding.run.name))
            .collect();
        for key in tuning_editor::TuningKey::ALL {
            assert!(bound.contains(&key), "{} has no key", key.name());
        }
    }

    #[test]
    fn the_audio_editors_keys_are_its_own_context_s() {
        let keys = key_bindings::KeyBindings::from_profiles(vec![factory().profile(NAME)], Some(NAME.into()));
        let run = |keys_: &str| match keys.lookup(&Context::Custom("audio".into()), &Keys::parse(keys_).expect("keys")) {
            key_bindings::Lookup::Run(binding) => Some(binding.run.name.clone()),
            _ => None,
        };
        assert_eq!(run("f").as_deref(), Some("audio_editor.fit_all"));
        assert_eq!(run("=").as_deref(), Some("audio_editor.zoom_in"));
        assert_eq!(
            run("<minus>").as_deref(),
            Some("audio_editor.zoom_out"),
            "the editor's, not the arrangement's zoom"
        );
    }

    #[test]
    fn the_charts_keys_are_its_own_context_s_named_actions() {
        let profile = factory().profile(NAME);
        let chart = Context::Custom("chart".into());
        let in_chart = |keys: &str| {
            let keys = Keys::parse(keys).expect("keys");
            profile
                .bindings
                .iter()
                .find(|binding| binding.keys == keys && binding.context == chart)
                .map(|binding| binding.run.clone())
        };
        assert_eq!(in_chart("n").map(|run| run.name), Some("chart_view.note_input_by_name".to_owned()));
        assert_eq!(in_chart("<C-k>").map(|run| run.name), Some("chart_view.type_chord".to_owned()));
        let step = in_chart("<left>").expect("← steps back");
        assert_eq!(key_profiles::bridge::said(&step), "chart_view.step_chart by=-1");
        assert_eq!(
            bound(&profile, "b").as_deref(),
            Some("command.toggle_browser"),
            "b stays the browser outside the chart"
        );
        assert!(profile.bindings.iter().filter(|binding| binding.context == chart).count() > 80);
    }

    #[test]
    fn the_stages_camera_keys_are_its_own_context_s_named_actions() {
        let profile = factory().profile(NAME);
        let stage = Context::Custom("stage".into());
        let in_stage = |keys: &str| {
            let keys = Keys::parse(keys).expect("keys");
            profile
                .bindings
                .iter()
                .find(|binding| binding.keys == keys && binding.context == stage)
                .map(|binding| key_profiles::bridge::said(&binding.run))
        };
        assert_eq!(in_stage("<escape>").as_deref(), Some("stage_camera.camera_back"));
        assert_eq!(in_stage("3").as_deref(), Some("stage_camera.recall_camera slot=3"));
        assert_eq!(in_stage("<A-4>").as_deref(), Some("stage_camera.save_camera slot=4"));
        assert_eq!(in_stage("<D-s>").as_deref(), Some("stage_camera.save_camera"));
        assert_eq!(in_stage("<D-2>"), None, "Cmd with a number stays a window set");
    }

    #[test]
    fn z_held_is_the_zoom_tool_beside_the_zoom_group_it_starts() {
        let keys = key_bindings::KeyBindings::from_profiles(vec![factory().profile(NAME)], Some(NAME.into()));
        let z = Keys::parse("z").expect("z").0[0].clone();
        let held = keys.held(&Context::Main, &z).expect("z is held in the arrangement");
        assert_eq!(key_profiles::bridge::said(&held.run), "arrangement.arm_tool tool=fts.zoom");
        assert_eq!(
            held.release.as_ref().map(key_profiles::bridge::said).as_deref(),
            Some("arrangement.arm_tool tool=fts.arrange")
        );
        assert_eq!(
            keys.lookup(&Context::Main, &Keys::parse("z").expect("z")),
            key_bindings::Lookup::Prefix,
            "still the zoom group's first key"
        );
        assert!(keys.held(&Context::Midi, &z).is_none(), "not in the MIDI editor");
    }

    #[test]
    fn a_midi_tools_letter_is_held_and_its_plain_binding_keeps_the_arrangements_off() {
        let keys = key_bindings::KeyBindings::from_profiles(vec![factory().profile(NAME)], Some(NAME.into()));
        for letter in ["d", "p", "e", "x", "g", "k", "v", "a"] {
            let pressed = Keys::parse(letter).expect("a letter");
            let held = keys.held(&Context::Midi, &pressed.0[0]).expect(letter);
            let release = held.release.as_ref().map(key_profiles::bridge::said);
            assert_eq!(release.as_deref(), Some("midi_editor.hold_midi_tool"), "{letter} let go");
            let key_bindings::Lookup::Run(plain) = keys.lookup(&Context::Midi, &pressed) else {
                panic!("{letter} runs nothing of the arrangement's");
            };
            assert_eq!(plain.run, held.run, "{letter}");
        }
    }

    #[test]
    fn a_persons_own_key_wins_over_the_factorys() {
        let theirs = Definitions::of_section(r#"bindings ({keys "b", action "command.toggle_mixer", desc "Mine"})"#).expect("reads");
        let profile = factory().then(theirs).profile(NAME);
        assert_eq!(bound(&profile, "b").as_deref(), Some("command.toggle_mixer"));
        assert_eq!(
            bound(&profile, "i").as_deref(),
            Some("command.toggle_inspector"),
            "the rest stay the factory's"
        );
    }

    /// Nothing else is on the multi-tool's keys or starts with them, in
    /// either map, and it's an ordinary binding: a map of yours can move it.
    #[test]
    fn the_multi_tool_has_one_key_of_its_own_in_both_maps() {
        use key_bindings::{Context, KeyBindings, Keys, Lookup};
        let keys = Keys::parse("<C-A-S-m>").unwrap();
        let ours = factory().profile(NAME);
        for profile in [ours.clone(), crate::reaper::layer(ours, &Default::default(), &Default::default())] {
            let on_it = profile
                .bindings
                .iter()
                .filter(|b| keys == b.keys || keys.starts(&b.keys) || b.keys.starts(&keys));
            assert_eq!(on_it.count(), 1, "{}", profile.name);
            let active = Some(profile.name.clone());
            let map = KeyBindings::from_profiles(vec![profile], active);
            for context in [Context::Main, Context::Midi] {
                let Lookup::Run(row) = map.lookup(&context, &keys) else {
                    panic!("on {context:?}")
                };
                assert_eq!(row.run.name, "command.toggle_multi_tool");
            }
        }
    }
}
