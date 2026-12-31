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
use timeline_view_model::editing_ui::EngineAsk;

use crate::studio::named;

/// `chord` as the chart's own table names its keys
/// (`notation_view::keys::action_for`): what the window reported it as.
pub(crate) fn charts(chord: &Chord) -> (String, notation_view::keys::Held) {
    let name = match chord.key.as_str() {
        "plus" => "+",
        "minus" => "-",
        "escape" => "Escape",
        "delete" => "Delete",
        "backspace" => "Backspace",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "home" => "Home",
        "end" => "End",
        other => other,
    };
    let Modifiers { ctrl, alt, shift, meta } = chord.modifiers;
    // With Ctrl or Alt a letter is its small one, its Shift held.
    let letter = shift && name.len() == 1 && name.is_ascii();
    let held = notation_view::keys::Held {
        shift,
        ctrl: ctrl || meta,
        alt,
    };
    (if letter { name.to_ascii_uppercase() } else { name.to_owned() }, held)
}

/// The keymap a window uses: the factory's, with the person's own files in
/// `folder` (their Keymaps folder) over it, then the changes they made by
/// action on this device (`changes`, [`key_bindings::YOURS`]) over both. A
/// file of theirs that doesn't read is left out, and said.
pub fn bindings(folder: Option<&std::path::Path>, changes: Option<&key_bindings::Profile>) -> KeyBindings {
    Profiles::read(folder).configured(changes, None)
}

/// A file edit replaces these two layers. Device edits can then be
/// applied immediately, without opening the folder again.
pub(crate) struct Profiles {
    base: key_bindings::Profile,
    personal: key_bindings::Profile,
}

impl Profiles {
    pub(crate) fn read(folder: Option<&std::path::Path>) -> Self {
        let (yours, unread) = folder.map(factory_settings::keymaps::yours).unwrap_or_default();
        for (file, why) in unread {
            tracing::warn!(%file, %why, "keys: a keymap file of yours didn't read; the factory's keys stand for it");
        }
        let personal = yours.profile("personal");
        let base = factory_settings::keymaps::factory()
            .then(yours)
            .profile(factory_settings::keymaps::NAME);
        Self { base, personal }
    }

    pub(crate) fn configured(&self, changes: Option<&key_bindings::Profile>, set: Option<&key_bindings::ReaperKeys>) -> KeyBindings {
        let mut profile = self.base.clone();
        if let Some(set) = set {
            profile = factory_settings::reaper::layer(profile, set, &self.personal);
        }
        let profile = key_bindings::over(profile, changes);
        let active = Some(profile.name.clone());
        KeyBindings::from_profiles(vec![profile], active)
    }
}

pub(crate) struct Files {
    pub profiles: Profiles,
    pub changed: Option<std::time::SystemTime>,
    updates: Option<Updates>,
}

struct Updates {
    ask: std::sync::mpsc::SyncSender<()>,
    made: std::sync::mpsc::Receiver<Update>,
}

enum Update {
    Keys(Option<std::time::SystemTime>, Profiles),
    Tools(Vec<String>, Vec<crate::your_tools::ToolFile>),
}

impl Files {
    pub(crate) fn open(folder: Option<&std::path::Path>) -> Self {
        let changed = files_changed(folder);
        let profiles = Profiles::read(folder);
        let updates = folder.and_then(|path| {
            let folder = path.to_owned();
            let (ask, requests) = std::sync::mpsc::sync_channel(1);
            let (send, made) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("keymap files".into())
                .spawn(move || {
                    let tools = crate::your_tools::folder(&folder);
                    let mut keys = changed;
                    let mut previous = None;
                    while requests.recv().is_ok() {
                        let stamp = files_changed(Some(&folder));
                        if keys != stamp {
                            keys = stamp;
                            if send.send(Update::Keys(stamp, Profiles::read(Some(&folder)))).is_err() {
                                break;
                            }
                        }
                        let stamp = crate::your_tools::changed(&tools);
                        if previous != stamp {
                            previous = stamp;
                            let files = crate::your_tools::read(&tools);
                            if send.send(Update::Tools(crate::your_tools::ids(&files), files)).is_err() {
                                break;
                            }
                        }
                    }
                })
                .ok()
                .map(|_| Updates { ask, made })
        });
        Self {
            profiles,
            changed,
            updates,
        }
    }

    pub(crate) fn refresh(&mut self) -> Option<(Vec<String>, Vec<crate::your_tools::ToolFile>)> {
        let mut tools = None;
        let updates = self.updates.as_ref()?;
        // At most one scan waiting. Closing the window drops the sender.
        let _ = updates.ask.try_send(());
        for update in updates.made.try_iter() {
            match update {
                Update::Keys(stamp, profiles) => {
                    self.changed = stamp;
                    self.profiles = profiles;
                }
                Update::Tools(ids, files) => tools = Some((ids, files)),
            }
        }
        tools
    }
}

/// When the keymap files in `folder` last changed: the newest of them
/// (none: no folder, or no files).
pub fn files_changed(folder: Option<&std::path::Path>) -> Option<std::time::SystemTime> {
    let read = std::fs::read_dir(folder?).ok()?;
    read.filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "styx"))
        .filter_map(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .max()
}

/// A read of the keymap as it stands (`key_bindings.list`, `for_action`,
/// `conflicts`), answered from `keys`; none for an action that changes it.
pub fn read(
    keys: &KeyBindings,
    mouse: &[key_bindings::MouseBinding],
    tools: &[String],
    asked: &key_bindings::KeyAction,
) -> Option<serde_json::Value> {
    use key_bindings::KeyAction;
    let row = |binding: &key_bindings::Binding| {
        serde_json::json!({
            "keys": binding.keys.to_string(),
            "context": binding.context,
            "run": binding.run,
            "description": binding.description,
        })
    };
    Some(match asked {
        KeyAction::List { asked } => serde_json::Value::Array(keys.listed(asked).into_iter().map(row).collect()),
        KeyAction::ForAction { name } => serde_json::Value::Array(
            keys.keys_for(name)
                .into_iter()
                .map(|bound| serde_json::Value::String(bound.to_string()))
                .collect(),
        ),
        KeyAction::Conflicts { keys: asked, context } => serde_json::Value::Array(
            keys.bound()
                .iter()
                .filter(|binding| {
                    binding.context == *context && (binding.keys == *asked || binding.keys.starts(asked) || asked.starts(&binding.keys))
                })
                .map(row)
                .collect(),
        ),
        KeyAction::ListMouse => serde_json::json!({
            "bindings": mouse,
            "places": mouse_places(tools).into_iter().map(|(place, offers)| serde_json::json!({ "place": place, "offers": offers })).collect::<Vec<_>>(),
        }),
        _ => return None,
    })
}

/// Every place the mouse map has, the arrangement's, then the value
/// controls', then the MIDI editor's, each with the behaviours it offers,
/// by name.
#[must_use]
pub fn mouse_places(tools: &[String]) -> Vec<(String, Vec<String>)> {
    use timeline_view_model::bindings::{Does, Place};
    let lanes = Place::ALL.iter().map(|place| {
        (
            place.name().to_owned(),
            place
                .offers()
                .into_iter()
                .map(|does| Does::name(does).to_owned())
                .chain(tools.iter().cloned())
                .collect::<Vec<_>>(),
        )
    });
    let extra = [
        ("ruler", vec!["drag.loop", "drag.loop_free", "drag.ignore"]),
        ("envelope_point", vec!["drag.point", "drag.point_free", "drag.delete_point"]),
        ("item_lower", vec!["drag.razor", "drag.razor_add"]),
        ("empty_lane.click", vec!["click.clear", "click.cursor", "click.cursor_free"]),
        ("item.click", vec!["click.extend_razor"]),
    ];
    lanes
        .map(|(place, mut options)| {
            if place == "empty_lane" {
                options.extend(["drag.draw_midi".into(), "drag.zoom".into()]);
            }
            (place, options)
        })
        .chain(
            extra
                .into_iter()
                .map(|(p, actions)| (p.into(), actions.into_iter().map(String::from).collect())),
        )
        .chain(value_drag::ValueBindings::places())
        .chain(midi_editor_view::model::mouse::MidiBindings::places())
        .collect()
}

/// Every surface's mouse bindings as the contract writes them: the
/// arrangement's, the value controls', the MIDI editor's.
#[must_use]
pub fn mouse_rows(
    lanes: &timeline_view_model::bindings::Bindings,
    values: &value_drag::ValueBindings,
    midi: &midi_editor_view::model::mouse::MidiBindings,
) -> Vec<key_bindings::MouseBinding> {
    lanes.rows().into_iter().chain(values.rows()).chain(midi.rows()).collect()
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

/// What of `asked` needs the engine to listen to the recordings first (the
/// next attack, a split at the attacks), taken out of it: the window asks
/// the engine, off its own thread.
pub fn engine_asks(asked: &mut Vec<Asked>) -> Vec<EngineAsk> {
    let (listens, rest) = std::mem::take(asked)
        .into_iter()
        .partition::<Vec<Asked>, _>(|asked| matches!(asked, Asked::Edit(Edit::Engine(_))));
    *asked = rest;
    listens
        .into_iter()
        .flat_map(|asked| match asked {
            Asked::Edit(Edit::Engine(asks)) => asks,
            _ => Vec::new(),
        })
        .collect()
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
            Asked::Edit(Edit::Preset(action)) => out.push(Action::Presets(action)),
            // Taken out first, for the engine to listen: [`engine_asks`].
            Asked::Edit(Edit::Engine(_)) => {}
            Asked::History(action) => out.push(action.into()),
            Asked::Recorder(action) => out.push(action.into()),
            Asked::Screenset(slot) => out.push(
                workspace::WorkspaceAction::RecallScreenset {
                    screenset: workspace::ScreensetRef::Slot(slot),
                }
                .into(),
            ),
        }
    }
    out
}

/// Whether the window does what `binding` runs: a Studio command or a
/// named action (a REAPER id the profile still names is not served yet).
pub fn served(binding: &key_bindings::Binding) -> bool {
    let name = &binding.run.name;
    Command::of_call(&binding.run).is_some() || actions::is_action(name) || tuning_editor::TuningKey::named(name).is_some()
}

/// What runs from a key while a menu or a dialog is open over the window:
/// the song goes on playing and stopping.
const PLAYS: [&str; 6] = [
    "command.play_stop",
    "command.play_pause",
    "command.play",
    "command.stop",
    "command.toggle_recording",
    "transport.",
];

/// What else runs while a floating window is in front of the arrangement:
/// undo (of what was just done in it), the file, the window's own panels and
/// what of the song it shows. Anything not named here waits for a press in
/// the arrangement: a new command that cuts clips is safe before it's thought
/// of.
const BESIDE_A_WINDOW: [&str; 22] = [
    "command.undo",
    "command.redo",
    "command.go_to_",
    "command.move_cursor_",
    "command.step_marker",
    "command.zoom_",
    "command.toggle_",
    "command.open_",
    "command.new_project",
    "command.recall_screenset",
    "command.compare_inserts",
    "command.master_history",
    "command.mix_versions",
    "command.spill_mixer",
    "command.print_path",
    "arrangement.arm_tool",
    "audio_output.",
    "perform.",
    "project_file.",
    "project_history.",
    "stage_camera.",
    "workspace.",
];

/// Whether a key's action, `name`, bound in `context`, runs while something
/// `covers` the window ([`components::Over`]).
pub(crate) fn passes(covers: components::Covers, context: &key_bindings::Context, name: &str) -> bool {
    let named = |names: &[&str]| {
        names.iter().any(|one| {
            if one.ends_with(['.', '_']) {
                name.starts_with(one)
            } else {
                name == *one
            }
        })
    };
    let everywhere = matches!(context, key_bindings::Context::Global | key_bindings::Context::Main);
    match covers {
        components::Covers::Menu => named(&PLAYS),
        // A panel's own keys (the MIDI editor's) come from inside it.
        components::Covers::Window => !everywhere || named(&PLAYS) || named(&BESIDE_A_WINDOW),
    }
}

/// Whether `name` moves what's picked a step at a time: with its key held
/// down, everything it moves is one undo.
pub(crate) fn nudges(name: &str) -> bool {
    const THESE: &[&str] = &[
        "command.nudge_items",
        "command.slip_items",
        "command.nudge_time_left",
        "command.nudge_time_right",
        "command.midi_nudge_notes",
        "command.midi_transpose_notes",
        "audio_editor.nudge_earlier",
        "audio_editor.nudge_later",
        "audio_editor.nudge_far_earlier",
        "audio_editor.nudge_far_later",
    ];
    THESE.contains(&name)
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
    fn under_what_is_open_a_key_plays_the_song_and_edits_no_clip() {
        use components::Covers::{Menu, Window};
        let runs = |covers, name: &str| super::passes(covers, &key_bindings::Context::Global, name);
        for name in [
            "command.delete_selected_items",
            "command.ripple_delete",
            "command.select_all_items",
            "command.clear_selection",
            "command.cut_items",
            "command.paste_items",
            "command.duplicate_items",
            "command.split_at_cursor",
            "command.nudge_items",
            "command.insert_track",
            "edit.quantize_events",
        ] {
            assert!(!runs(Menu, name) && !runs(Window, name), "{name}");
        }
        for name in ["command.play_stop", "command.toggle_recording"] {
            assert!(runs(Menu, name) && runs(Window, name), "{name}");
        }
        for name in ["command.undo", "command.zoom_in", "project_file.save_session"] {
            assert!(!runs(Menu, name) && runs(Window, name), "{name}");
        }
        let midi = key_bindings::Context::Midi;
        assert!(super::passes(Window, &midi, "midi_editor.delete"), "a panel's own, pressed in it");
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
        let bound = bindings(None, None);
        let run = |notation: &str| match bound.lookup(&Context::Main, &Keys::parse(notation).expect("keys")) {
            Lookup::Run(binding) => binding.run.clone(),
            _ => panic!("{notation} is bound"),
        };
        for held in ["C", "D"] {
            assert_eq!(run(&format!("<{held}-,>")), Command::OpenSettings.call());
            assert_eq!(run(&format!("<{held}-S-,>")), Command::OpenAudioSettings.call());
            assert_eq!(run(&format!("<{held}-n>")), Command::NewProject.call());
            assert_eq!(run(&format!("<{held}-o>")), Command::OpenProject.call());
            assert_eq!(run(&format!("<{held}-s>")), action_call::Call::new("project_file.save_session"));
            assert_eq!(run(&format!("<{held}-S-l>")), Command::ToggleLightsManual.call());
            for slot in 1..=9u8 {
                assert_eq!(run(&format!("<{held}-{slot}>")), Command::RecallScreenset { slot }.call());
            }
        }
    }

    /// Your changes on this device go over the factory's keymap, and the
    /// window answers what's bound from the result.
    #[test]
    fn your_changes_are_the_keymap_and_it_answers_whats_bound() {
        use key_bindings::KeyAction;
        let is_action = |name: &str| actions::is_action(name);
        let changes = KeyBindings::default()
            .apply(
                &KeyAction::Bind {
                    binding: Binding {
                        keys: Keys::parse("<C-,>").unwrap(),
                        context: Context::Global,
                        run: Command::ToggleMixer.call(),
                        description: None,
                        release: None,
                    },
                },
                &is_action,
            )
            .and_then(|changed| {
                changed.apply(
                    &KeyAction::Unbind {
                        keys: Keys::parse("<D-,>").unwrap(),
                        context: Context::Global,
                    },
                    &is_action,
                )
            })
            .expect("allowed");
        let keymap = bindings(None, changes.yours());
        let Lookup::Run(binding) = keymap.lookup(&Context::Main, &Keys::parse("<C-,>").unwrap()) else {
            panic!("bound")
        };
        assert_eq!(binding.run, Command::ToggleMixer.call(), "rebound");
        assert_eq!(
            keymap.lookup(&Context::Main, &Keys::parse("<D-,>").unwrap()),
            Lookup::Miss,
            "taken away"
        );

        let settings = read(
            &keymap,
            &factory_rows(),
            &[],
            &KeyAction::ForAction {
                name: "command.open_audio_settings".into(),
            },
        )
        .expect("a read");
        assert_eq!(settings, serde_json::json!(["<S-D-,>", "<C-S-,>"]), "as the keymap writes them");
        let clash = read(
            &keymap,
            &factory_rows(),
            &[],
            &KeyAction::Conflicts {
                keys: Keys::parse("<C-,>").unwrap(),
                context: Context::Global,
            },
        )
        .expect("a read");
        assert_eq!(clash[0]["run"]["action"], "command.toggle_mixer");
        assert!(
            read(&keymap, &factory_rows(), &[], &KeyAction::ResetAll).is_none(),
            "a change isn't a read"
        );
        let mouse = read(&keymap, &factory_rows(), &[], &KeyAction::ListMouse).expect("a read");
        assert!(
            mouse["bindings"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["place"] == "empty_lane" && row["does"] == "drag.marquee"))
        );
        assert!(mouse["places"].as_array().is_some_and(|places| places.iter().any(|place| {
            place["place"] == "fade_handle"
                && place["offers"]
                    .as_array()
                    .is_some_and(|offers| offers.contains(&serde_json::json!("drag.fade")))
        })));
        assert!(
            mouse["bindings"].as_array().is_some_and(|rows| rows
                .iter()
                .any(|row| row["place"] == "mixer.fader.double_click" && row["does"] == "double_click.reset")),
            "the value controls' with the arrangement's"
        );
        assert!(
            mouse["places"]
                .as_array()
                .is_some_and(|places| places.iter().any(|place| place["place"] == "title.tempo"))
        );
        assert!(
            mouse["bindings"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["place"] == "midi.empty" && row["does"] == "midi.marquee")),
            "and the MIDI editor's"
        );
        assert!(mouse["places"].as_array().is_some_and(|places| places.iter().any(|place| {
            place["place"] == "midi.note"
                && place["offers"]
                    .as_array()
                    .is_some_and(|offers| offers.contains(&serde_json::json!("midi.copy_note")))
        })));
    }

    /// Every surface's factory mouse bindings.
    fn factory_rows() -> Vec<key_bindings::MouseBinding> {
        mouse_rows(
            &timeline_view_model::bindings::Bindings::default(),
            &value_drag::ValueBindings::default(),
            &midi_editor_view::model::mouse::MidiBindings::default(),
        )
    }

    #[test]
    fn a_command_runs_as_the_actions_it_asks_for() {
        let project = project::ProjectState::default();
        let timeline = timeline::Timeline::default();
        let now = Now {
            project: &project,
            timeline: &timeline,
            playing: true,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
            held: &[],
            held_from: None,
        };
        assert_eq!(
            command_actions(&Command::PlayStop.call(), &now),
            Some(vec![transport::TransportAction::Stop.into()])
        );
        assert_eq!(
            command_actions(&Command::Undo.call(), &now),
            Some(vec![project::HistoryAction::Undo.into()])
        );
        assert_eq!(
            command_actions(&Command::ToggleRecording.call(), &now),
            Some(vec![recording::RecorderAction::ToggleRecording.into()])
        );
        assert_eq!(
            command_actions(&Command::RecallScreenset { slot: 2 }.call(), &now),
            Some(vec![
                workspace::WorkspaceAction::RecallScreenset {
                    screenset: workspace::ScreensetRef::Slot(2)
                }
                .into()
            ])
        );
        assert_eq!(
            command_actions(&action_call::Call::new("transport.play"), &now),
            None,
            "an action runs as named"
        );
    }

    #[test]
    fn what_the_engine_listens_for_is_asked_of_it_and_the_rest_run() {
        let next = EngineAsk::NextAttack {
            tracks: vec![track::TrackId(1)],
            at: 1.0,
            back: false,
        };
        let mut asked = vec![
            Asked::Edit(Edit::Engine(vec![next.clone()])),
            Asked::History(project::HistoryAction::Undo),
        ];
        assert_eq!(engine_asks(&mut asked), [next]);
        assert_eq!(actions(asked), [project::HistoryAction::Undo.into()]);
    }

    #[test]
    fn a_project_edit_of_several_actions_runs_as_its_actions() {
        let removed = actions(vec![Asked::Edit(Edit::Together(vec![
            item::ItemAction::RemoveItem { id: item::ItemId(1) }.into(),
            item::ItemAction::RemoveItem { id: item::ItemId(2) }.into(),
        ]))]);
        assert_eq!(
            removed,
            [
                item::ItemAction::RemoveItem { id: item::ItemId(1) }.into(),
                item::ItemAction::RemoveItem { id: item::ItemId(2) }.into()
            ]
        );
    }

    #[test]
    fn the_window_serves_commands_and_named_actions_and_not_unread_ids() {
        let bind = |name: &str| Binding {
            keys: Keys::parse("x").expect("keys"),
            context: Context::Global,
            run: action_call::Call::new(name),
            description: None,
            release: None,
        };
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
        let keys = bindings(None, None);
        for (notation, by) in [("j", 1), ("k", -1)] {
            let Lookup::Run(binding) = keys.lookup(&Context::Main, &Keys::parse(notation).expect("keys")) else {
                panic!("{notation} is bound")
            };
            assert_eq!(
                Command::of_call(&binding.run),
                Some(Command::StepTrack { by, extend: false }),
                "{notation}"
            );
        }
    }
}

#[test]
fn ctrl_t_in_the_arrangement_inserts_a_track() {
    let keys = bindings(None, None);
    let key = key_bindings::Keys::parse("<C-t>").unwrap();
    let key_bindings::Lookup::Run(binding) = keys.lookup(&key_bindings::Context::Main, &key) else {
        panic!("unbound")
    };
    assert_eq!(
        key_bindings::Command::of_call(&binding.run),
        Some(key_bindings::Command::InsertTrack)
    );
}
