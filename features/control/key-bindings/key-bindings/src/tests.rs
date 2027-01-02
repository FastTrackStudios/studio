extern crate std;
use std::{string::ToString, vec};

use super::{KeyAction::*, *};

fn keys(notation: &str) -> Keys {
    Keys::parse(notation).expect("keys")
}

fn binding(notation: &str, context: Context, action: &str) -> Binding {
    Binding {
        keys: keys(notation),
        context,
        run: Call::new(action),
        description: None,
        release: None,
    }
}

fn known(name: &str) -> bool {
    ["transport.play", "stop", "set_zoom", "undo", "redo"].contains(&name)
}

fn after(bindings: &KeyBindings, action: KeyAction) -> KeyBindings {
    bindings.apply(&action, &known).expect("allowed")
}

/// A profile "Mine" in use: space plays, `g g` undoes, Ctrl-Z in the MIDI editor stops.
fn mine() -> KeyBindings {
    let bindings = after(&KeyBindings::default(), AddProfile { name: "Mine".into() });
    let bindings = after(&bindings, UseProfile { name: Some("Mine".into()) });
    let bind = |bindings: &KeyBindings, b| {
        after(
            bindings,
            BindKeys {
                profile: "Mine".into(),
                binding: b,
            },
        )
    };
    let bindings = bind(&bindings, binding("<space>", Context::Global, "transport.play"));
    let bindings = bind(&bindings, binding("g g", Context::Main, "undo"));
    bind(&bindings, binding("<C-z>", Context::Midi, "stop"))
}

#[test]
fn keys_read_and_write_old_studios_notation() {
    assert_eq!(
        keys("<C-S-s>"),
        Keys(vec![Chord {
            key: "s".into(),
            modifiers: Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            }
        }])
    );
    assert_eq!(keys("g g").0.len(), 2);
    assert_eq!(keys("gg"), keys("g g"));
    assert_eq!(keys("<CR>"), keys("<enter>"));
    assert!(keys("<D-z>").0[0].modifiers.meta);
    assert_eq!(keys("<C-->").0[0].key, "-");
    assert_eq!(keys("<S-j>"), keys("J"), "Shift and a letter is the capital the keyboard sends");
    assert_eq!(keys("<S-J>"), keys("J"));
    assert_eq!(keys("<C-S-j>").0[0].key, "j", "with Ctrl it stays the letter with Shift held");
    for notation in ["<C-S-s>", "g g", "<space>", "<A-left>", "?"] {
        assert_eq!(keys(notation).to_string(), notation, "round trip");
    }
    assert_eq!(Keys::parse("  "), None);
    assert_eq!(Keys::parse("<Q-x>"), None, "no such modifier");
}

#[test]
fn profiles_are_added_used_and_removed() {
    let bindings = mine();
    assert_eq!(bindings.active.as_deref(), Some("Mine"));
    assert_eq!(bindings.profile("Mine").map(|profile| profile.bindings.len()), Some(3));
    let none = after(&bindings, UseProfile { name: None });
    assert_eq!(none.lookup(&Context::Global, &keys("<space>")), Lookup::Miss);
    let gone = after(&bindings, RemoveProfile { name: "Mine".into() });
    assert!(gone.profiles().is_empty());
    assert_eq!(gone.active, None, "removing the profile in use uses none");
}

#[test]
fn profile_actions_are_refused_for_names_that_are_missing_taken_or_empty() {
    let bindings = mine();
    assert_eq!(
        bindings.apply(&AddProfile { name: "Mine".into() }, &known),
        Err(KeyError::ProfileExists { name: "Mine".into() })
    );
    assert_eq!(bindings.apply(&AddProfile { name: " ".into() }, &known), Err(KeyError::NoName));
    for action in [
        RemoveProfile { name: "Theirs".into() },
        UseProfile {
            name: Some("Theirs".into()),
        },
        BindKeys {
            profile: "Theirs".into(),
            binding: binding("x", Context::Global, "stop"),
        },
        UnbindKeys {
            profile: "Theirs".into(),
            keys: keys("x"),
            context: Context::Global,
        },
    ] {
        assert_eq!(
            bindings.apply(&action, &known),
            Err(KeyError::NoSuchProfile { name: "Theirs".into() }),
            "{action:?}"
        );
    }
}

#[test]
fn a_context_binding_wins_over_a_global_one_and_a_prefix_waits() {
    let bindings = after(
        &mine(),
        BindKeys {
            profile: "Mine".into(),
            binding: binding("<space>", Context::Midi, "stop"),
        },
    );
    let run = |context, notation| match bindings.lookup(&context, &keys(notation)) {
        Lookup::Run(binding) => Some(binding.run.name.clone()),
        Lookup::Prefix | Lookup::Miss => None,
    };
    assert_eq!(
        run(Context::Main, "<space>").as_deref(),
        Some("transport.play"),
        "global, from the arrangement"
    );
    assert_eq!(run(Context::Midi, "<space>").as_deref(), Some("stop"), "the MIDI editor's own");
    assert_eq!(run(Context::Main, "g g").as_deref(), Some("undo"));
    assert_eq!(bindings.lookup(&Context::Main, &keys("g")), Lookup::Prefix);
    assert_eq!(
        bindings.lookup(&Context::Midi, &keys("g g")),
        Lookup::Miss,
        "the arrangement's, not the MIDI editor's"
    );
}

#[test]
fn binding_keys_already_held_or_overlapping_is_a_conflict_naming_the_holder() {
    let bindings = mine();
    let bind = |b| {
        bindings.apply(
            &BindKeys {
                profile: "Mine".into(),
                binding: b,
            },
            &known,
        )
    };
    assert_eq!(
        bind(binding("<space>", Context::Global, "stop")),
        Err(KeyError::Conflict {
            keys: "<space>".into(),
            context: Context::Global,
            bound_to: "transport.play".into()
        })
    );
    assert_eq!(
        bind(binding("g", Context::Main, "stop")),
        Err(KeyError::Conflict {
            keys: "g g".into(),
            context: Context::Main,
            bound_to: "undo".into()
        }),
        "g would start g g"
    );
    assert!(
        matches!(bind(binding("g g x", Context::Main, "stop")), Err(KeyError::Conflict { .. })),
        "g g would start it"
    );
    assert!(bind(binding("g", Context::Midi, "stop")).is_ok(), "another context is no conflict");
}

#[test]
fn binding_is_refused_with_no_keys_or_an_action_nobody_has() {
    let bindings = mine();
    let mut empty = binding("x", Context::Global, "stop");
    empty.keys = Keys(vec![]);
    assert_eq!(
        bindings.apply(
            &BindKeys {
                profile: "Mine".into(),
                binding: empty
            },
            &known
        ),
        Err(KeyError::NoKeys)
    );
    assert_eq!(
        bindings.apply(
            &BindKeys {
                profile: "Mine".into(),
                binding: binding("x", Context::Global, "fly")
            },
            &known
        ),
        Err(KeyError::UnknownAction { name: "fly".into() })
    );
}

#[test]
fn unbinding() {
    let bindings = after(
        &mine(),
        UnbindKeys {
            profile: "Mine".into(),
            keys: keys("g g"),
            context: Context::Main,
        },
    );
    assert_eq!(bindings.lookup(&Context::Main, &keys("g g")), Lookup::Miss);
    assert_eq!(
        bindings.apply(
            &UnbindKeys {
                profile: "Mine".into(),
                keys: keys("g g"),
                context: Context::Main
            },
            &known
        ),
        Err(KeyError::NotBound { keys: "g g".into() })
    );
}

#[test]
fn as_json() {
    let action: KeyAction = serde_json::from_str(
        r#"{"action": "bind_keys", "profile": "Mine", "binding": {"keys": [{"key": "s", "ctrl": true}], "run": {"action": "transport.play"}}}"#,
    )
    .unwrap();
    let KeyAction::BindKeys { binding, .. } = action else {
        panic!("bind_keys")
    };
    assert_eq!(
        (binding.keys.to_string(), binding.context, binding.run.name),
        ("<C-s>".into(), Context::Global, "transport.play".into())
    );
}

/// `mine()` with a zoom group: `z t` and `z x` global, `z t v` deeper, the
/// arrangement's own `z x`, and labels for `z` and `z t`.
fn zooming() -> KeyBindings {
    let mut bindings = mine();
    let profile = &mut bindings.profiles[0];
    for (notation, context, action, description) in [
        ("z t", Context::Global, "transport.play", Some("Toggle tracks")),
        ("z t v", Context::Global, "stop", None),
        ("z x", Context::Global, "undo", Some("Zoom out")),
        ("z x", Context::Main, "redo", Some("The arrangement's own")),
        ("z p", Context::Global, "set_zoom", None),
    ] {
        profile.bindings.push(Binding {
            description: description.map(Into::into),
            ..binding(notation, context, action)
        });
    }
    profile.labels = vec![
        Label {
            keys: keys("z"),
            label: "Zoom".into(),
        },
        Label {
            keys: keys("z t"),
            label: "Tracks".into(),
        },
    ];
    bindings
}

/// What follows `notation` in `context`: each chord, its label, and what it runs (none for a group).
fn shown(bindings: &KeyBindings, context: Context, notation: &str) -> Vec<(String, Option<String>, Option<String>)> {
    bindings
        .continuations(&context, &keys(notation))
        .into_iter()
        .map(|next| {
            let runs = match next.next {
                Next::Group => None,
                Next::Binding(binding) => Some(binding.run.name.clone()),
            };
            (Keys(vec![next.chord]).to_string(), next.label.map(ToString::to_string), runs)
        })
        .collect()
}

#[test]
fn continuations_list_each_next_chord_once_as_a_group_or_a_binding() {
    let bindings = zooming();
    let row = |chord: &str, label: Option<&str>, runs: &str| (chord.to_string(), label.map(ToString::to_string), Some(runs.to_string()));
    assert_eq!(
        shown(&bindings, Context::Global, "z"),
        [
            row("p", None, "set_zoom"),
            row("t", Some("Toggle tracks"), "transport.play"),
            row("x", Some("Zoom out"), "undo")
        ],
        "z t both runs and starts z t v: it runs, as lookup does"
    );
    let main = shown(&bindings, Context::Main, "z");
    assert_eq!(
        main.iter()
            .find(|(chord, ..)| chord == "x")
            .and_then(|(_, _, runs)| runs.as_deref()),
        Some("redo"),
        "the arrangement's own z x wins"
    );
    assert_eq!(main.len(), 3, "and the global ones it doesn't hold are there too");
    assert_eq!(shown(&bindings, Context::Global, "z t"), [row("v", None, "stop")]);
    assert!(
        shown(&bindings, Context::Global, "z t v").is_empty(),
        "nothing follows a whole binding"
    );
    assert!(shown(&bindings, Context::Midi, "q").is_empty());
}

#[test]
fn a_group_is_named_by_its_label() {
    let mut bindings = zooming();
    bindings.profiles[0].bindings.retain(|binding| binding.keys != keys("z t"));
    let next = bindings.continuations(&Context::Global, &keys("z"));
    let t = next.iter().find(|next| next.chord.key == "t").expect("t follows z");
    assert_eq!((t.next, t.label), (Next::Group, Some("Tracks")), "only z t v under it now: a group");
    assert_eq!(bindings.label(&keys("z")), Some("Zoom"));
    assert_eq!(bindings.label(&keys("q")), None);
    let first = bindings.continuations(&Context::Main, &Keys(vec![]));
    assert!(
        first.iter().any(|next| next.chord.key == "g" && next.next == Next::Group),
        "g opens g g"
    );
    assert!(
        after(&bindings, UseProfile { name: None })
            .continuations(&Context::Global, &keys("z"))
            .is_empty(),
        "no profile in use"
    );
}

#[test]
fn every_zoom_command_is_called_by_its_name_and_names_its_frame() {
    use crate::Zoom;
    for (command, zoom) in [
        (Command::ZoomAll, Some(Zoom::All)),
        (Command::ZoomToggleHorizontal, Some(Zoom::ToggleHorizontal)),
        (Command::ZoomSong, Some(Zoom::Song)),
        (Command::ZoomFitTracks, Some(Zoom::FitTracks)),
        (Command::ZoomToggleTracks, Some(Zoom::ToggleTracks)),
        (Command::ZoomSelection, Some(Zoom::Selection)),
        (Command::ZoomItems, Some(Zoom::Items)),
        (Command::ZoomBack, Some(Zoom::Back)),
        (Command::ZoomForward, Some(Zoom::Forward)),
        (Command::ZoomRowsIn, None),
        (Command::ZoomRowsOut, None),
        (Command::ZoomIn, None),
    ] {
        let call = command.call();
        assert_eq!(Command::of_call(&call), Some(command), "{}", call.name);
        assert_eq!(command.zoom(), zoom, "{}", call.name);
    }
    assert_eq!(Command::ZoomSong.call().name, "command.zoom_song");
    assert_eq!(Command::ZoomFitTracks.call().name, "command.zoom_fit_tracks");
}

#[test]
fn a_command_is_called_by_its_name_and_read_back_from_the_call() {
    for command in [
        Command::PlayStop,
        Command::StepTrack { by: -1, extend: true },
        Command::MoveCursorBars { by: 2 },
        Command::GoToMarker { number: 3 },
        Command::RecallScreenset { slot: 4 },
        Command::ToggleSnap,
        Command::ToggleMixer,
        Command::ToggleStage3d,
        Command::ToggleBrowser,
        Command::StepBrowser { by: -1 },
        Command::ToggleInspector,
        Command::PlayPause,
        Command::GoToEnd,
        Command::GoToLoopStart,
        Command::GoToLoopEnd,
        Command::ToggleFollow,
        Command::SelectItemsOnSelectedTracks,
        Command::SelectItemsInTimeSelection,
        Command::TimeSelectionToItems,
    ] {
        let call = command.call();
        assert!(call.name.starts_with(command::PREFIX), "{}", call.name);
        assert_eq!(Command::of_call(&call), Some(command), "{}", call.name);
    }
    assert_eq!(Command::StepTrack { by: 1, extend: false }.call().to_value(), {
        let call: Call = serde_json::from_str(r#"{"action": "command.step_track", "by": 1, "extend": false}"#).unwrap();
        call.to_value()
    });
    let by_default: Call = serde_json::from_str(r#"{"action": "command.step_track", "by": 1}"#).unwrap();
    assert_eq!(
        Command::of_call(&by_default),
        Some(Command::StepTrack { by: 1, extend: false }),
        "extend left out"
    );
    assert_eq!(Command::ToggleMixer.call().name, "command.toggle_mixer");
    assert_eq!(
        Command::ToggleMixer.panel(),
        Some("mixer"),
        "the mixer is the window's to show or hide"
    );
    assert_eq!(Command::ToggleStage3d.call().name, "command.toggle_stage_3d");
    assert_eq!(Command::ToggleStage3d.panel(), Some("3d stage"), "so is the 3D stage");
    assert_eq!(Command::ToggleBrowser.call().name, "command.toggle_browser");
    assert_eq!(Command::ToggleBrowser.panel(), Some("browser"), "and the browser (B)");
    assert_eq!(Command::ToggleInspector.panel(), Some("inspector"), "and the inspector (I)");
    for (command, name, kind) in [
        (Command::ToggleMediaBay, "command.toggle_media_bay", "media bay"),
        (Command::ToggleFxBay, "command.toggle_fx_bay", "fx bay"),
        (Command::ToggleEffectChain, "command.toggle_effect_chain", "fx-row"),
        (Command::ToggleReview, "command.toggle_review", "review"),
        (Command::ToggleTrackManager, "command.toggle_track_manager", "track manager"),
        (Command::ToggleMarkManager, "command.toggle_mark_manager", "mark manager"),
        (Command::ToggleTrackOrganizer, "command.toggle_track_organizer", "track organizer"),
        (Command::ToggleBigClock, "command.toggle_big_clock", "big clock"),
        (Command::TogglePerformance, "command.toggle_performance", "performance"),
        (Command::TogglePerformer, "command.toggle_performer", "performer"),
        (Command::ToggleCollect, "command.toggle_collect", "collect"),
        (Command::TogglePlayers, "command.toggle_players", "players"),
        (Command::ToggleClips, "command.toggle_clips", "clips"),
        (Command::ToggleKeyboard, "command.toggle_keyboard", "keyboard"),
        (Command::ToggleShowButtons, "command.toggle_show_buttons", "show buttons"),
        (Command::ToggleShow, "command.toggle_show", "show"),
        (Command::ToggleTakesPanel, "command.toggle_takes_panel", "takes"),
        (
            Command::ToggleEnvelopeManager,
            "command.toggle_envelope_manager",
            "envelope manager",
        ),
        (Command::ToggleRoutingMatrix, "command.toggle_routing_matrix", "routing matrix"),
        (Command::ToggleMixCheck, "command.toggle_mix_check", "mix check"),
    ] {
        assert_eq!(command.call().name, name);
        assert_eq!(Command::of_call(&command.call()), Some(command), "{name} reads back");
        assert_eq!(
            command.panel(),
            Some(kind),
            "the bays and the track manager are the window's to show or hide"
        );
    }
    assert_eq!(Command::ToggleSnap.panel(), None);
    assert_eq!(Command::of_call(&Call::new("transport.play")), None, "an action is no command");
    assert_eq!(Command::of_call(&Call::new("command.fly")), None);
    assert_eq!(Command::of_call(&Call::new("command.step_track")), None, "missing its step");
}

#[test]
fn every_kind_of_new_tracks_is_a_command_read_back_from_its_call_and_its_reaper_id() {
    for kind in NewTracks::ALL {
        let command = Command::CreateNewTracks { tracks: kind };
        let call = command.call();
        assert_eq!(call.name, "command.create_new_tracks");
        assert_eq!(Command::of_call(&call), Some(command), "{}", kind.slug());
        assert_eq!(NewTracks::of_reaper_command(kind.reaper_command()), Some(kind));
        assert!(kind.reaper_command().starts_with("_FTS_SESSION_CREATE_NEW_"));
    }
    let json: Call = serde_json::from_str(r#"{"action": "command.create_new_tracks", "tracks": "drum_kit"}"#).unwrap();
    assert_eq!(
        Command::of_call(&json),
        Some(Command::CreateNewTracks {
            tracks: NewTracks::DrumKit
        })
    );
    assert_eq!(
        Command::of_call(&Call::new("command.create_new_tracks")),
        None,
        "which tracks, missing"
    );
    let slugs: std::collections::BTreeSet<&str> = NewTracks::ALL.iter().map(|kind| kind.slug()).collect();
    assert_eq!(slugs.len(), NewTracks::ALL.len(), "each its own name");
}

#[test]
fn a_command_can_be_bound_like_an_action() {
    let bound = mine().apply(
        &BindKeys {
            profile: "Mine".into(),
            binding: Binding {
                run: Command::StepTrack { by: 1, extend: false }.call(),
                ..binding("j", Context::Main, "x")
            },
        },
        &known,
    );
    let bound = bound.expect("a command binds");
    let Lookup::Run(found) = bound.lookup(&Context::Main, &keys("j")) else {
        panic!("j runs")
    };
    assert_eq!(Command::of_call(&found.run), Some(Command::StepTrack { by: 1, extend: false }));
    assert_eq!(
        mine().apply(
            &BindKeys {
                profile: "Mine".into(),
                binding: binding("j", Context::Main, "command.fly")
            },
            &known
        ),
        Err(KeyError::UnknownAction {
            name: "command.fly".into()
        })
    );
}

#[test]
fn profiles_saved_before_labels_read_with_none() {
    let profile: Profile = serde_json::from_str(r#"{"name": "Old", "bindings": []}"#).expect("an old profile");
    assert!(profile.labels.is_empty());
}

/// The keymap's files: space plays, `u` undoes, `x` redoes.
fn files() -> Profile {
    Profile {
        name: "Studio".into(),
        bindings: vec![
            binding("<space>", Context::Global, "transport.play"),
            binding("u", Context::Global, "undo"),
            binding("x", Context::Global, "redo"),
        ],
        labels: Vec::new(),
    }
}

fn run_of(profile: &Profile, notation: &str) -> Option<String> {
    profile
        .bindings
        .iter()
        .find(|binding| binding.keys == keys(notation))
        .map(|binding| binding.run.name.clone())
}

#[test]
fn your_changes_bind_over_the_files_take_keys_away_and_reset() {
    let changed = after(
        &KeyBindings::default(),
        Bind {
            binding: binding("u", Context::Global, "stop"),
        },
    );
    let changed = after(
        &changed,
        Unbind {
            keys: keys("x"),
            context: Context::Global,
        },
    );
    let changed = after(
        &changed,
        Bind {
            binding: binding("s", Context::Global, "stop"),
        },
    );
    let now = over(files(), changed.yours());
    assert_eq!(run_of(&now, "u").as_deref(), Some("stop"), "yours replaces the file's");
    assert_eq!(run_of(&now, "x"), None, "unbound: taken away");
    assert_eq!(run_of(&now, "s").as_deref(), Some("stop"), "a new key");
    assert_eq!(
        run_of(&now, "<space>").as_deref(),
        Some("transport.play"),
        "the rest as the files say"
    );

    let reset = after(
        &changed,
        Reset {
            keys: keys("u"),
            context: Context::Global,
        },
    );
    assert_eq!(
        run_of(&over(files(), reset.yours()), "u").as_deref(),
        Some("undo"),
        "reset: the file's again"
    );
    let all = after(&changed, ResetAll);
    assert_eq!(over(files(), all.yours()), files(), "every change undone");
}

#[test]
fn a_change_of_yours_needs_keys_and_an_action() {
    let none = KeyBindings::default();
    assert_eq!(
        none.apply(
            &Bind {
                binding: binding("s", Context::Global, "no.such")
            },
            &known
        ),
        Err(KeyError::UnknownAction { name: "no.such".into() })
    );
    assert_eq!(
        none.apply(
            &Bind {
                binding: Binding {
                    keys: Keys(Vec::new()),
                    ..binding("s", Context::Global, "stop")
                }
            },
            &known
        ),
        Err(KeyError::NoKeys)
    );
    assert_eq!(
        none.apply(
            &Reset {
                keys: keys("q"),
                context: Context::Global
            },
            &known
        ),
        Err(KeyError::NotBound { keys: "q".into() })
    );
}

#[test]
fn the_keymap_lists_its_bindings_by_context_and_action() {
    let keymap = KeyBindings::from_profiles(vec![files()], Some("Studio".into()));
    assert_eq!(keymap.listed(&Listed::default()).len(), 3);
    let undo = keymap.listed(&Listed {
        action: Some("undo".into()),
        ..Listed::default()
    });
    assert_eq!(undo.iter().map(|binding| binding.keys.to_string()).collect::<Vec<_>>(), ["u"]);
    assert!(
        keymap
            .listed(&Listed {
                context: Some(Context::Midi),
                ..Listed::default()
            })
            .is_empty()
    );
}

/// `g` held in the arrangement runs `set_zoom`, let go `stop`.
fn held(notation: &str) -> Binding {
    Binding {
        release: Some(Call::new("stop")),
        ..binding(notation, Context::Main, "set_zoom")
    }
}

#[test]
fn a_held_key_runs_as_it_goes_down_and_up_and_takes_no_key_from_a_sequence() {
    let bindings = after(
        &mine(),
        BindKeys {
            profile: "Mine".into(),
            binding: held("g"),
        },
    );
    let g = keys("g").0[0].clone();
    let bound = bindings.held(&Context::Main, &g).expect("g is held in the arrangement");
    assert_eq!(
        (bound.run.name.as_str(), bound.release.as_ref().map(|call| call.name.as_str())),
        ("set_zoom", Some("stop"))
    );
    assert_eq!(
        bindings.lookup(&Context::Main, &keys("g")),
        Lookup::Prefix,
        "still the start of `g g`"
    );
    assert!(matches!(bindings.lookup(&Context::Main, &keys("g g")), Lookup::Run(binding) if binding.run.name == "undo"));
    assert!(
        bindings
            .continuations(&Context::Main, &keys("g"))
            .iter()
            .all(|next| next.chord.key == "g"),
        "which-key lists no held key"
    );
    assert_eq!(bindings.held(&Context::Midi, &g), None, "not in the MIDI editor");
    assert_eq!(bindings.held(&Context::Main, &keys("<space>").0[0]), None, "space isn't held");
}

#[test]
fn a_held_binding_is_one_known_key_and_conflicts_only_with_another_held_one() {
    let mine = mine();
    let bind = |binding| {
        mine.apply(
            &BindKeys {
                profile: "Mine".into(),
                binding,
            },
            &known,
        )
    };
    assert_eq!(bind(held("g g")), Err(KeyError::HeldIsOneKey));
    assert_eq!(
        bind(Binding {
            release: Some(Call::new("explode")),
            ..held("h")
        }),
        Err(KeyError::UnknownAction { name: "explode".into() })
    );
    let twice = after(
        &mine,
        BindKeys {
            profile: "Mine".into(),
            binding: held("h"),
        },
    );
    assert!(matches!(
        twice.apply(
            &BindKeys {
                profile: "Mine".into(),
                binding: held("h")
            },
            &known
        ),
        Err(KeyError::Conflict { .. })
    ));
    // Yours over the keymap's: a held `g` beside its `g g`, and an
    // unbinding of `g` taking it away again.
    let base = Profile {
        name: "Keymap".into(),
        bindings: vec![binding("g g", Context::Main, "undo")],
        labels: Vec::new(),
    };
    let yours = after(&mine, Bind { binding: held("g") });
    let over_it = over(base.clone(), yours.yours());
    assert_eq!(over_it.bindings.len(), 2, "both: {:?}", over_it.bindings);
    let unbound = after(
        &yours,
        Unbind {
            keys: keys("g"),
            context: Context::Main,
        },
    );
    let left = over(base, unbound.yours());
    assert!(
        left.bindings.iter().all(|binding| !binding.is_held()) && left.bindings.len() == 1,
        "the held `g` gone, `g g` kept: {:?}",
        left.bindings
    );
}

#[test]
fn a_held_binding_reads_and_writes_its_release() {
    let written = serde_json::to_value(held("z")).expect("writes");
    assert!(!written["release"].is_null(), "{written}");
    let back: Binding = serde_json::from_value(written).expect("reads");
    assert_eq!(back, held("z"));
    let plain = serde_json::to_value(binding("z", Context::Main, "stop")).expect("writes");
    assert!(plain.get("release").is_none(), "only a held binding says it");
    let read: Binding = serde_json::from_value(plain).expect("reads");
    assert!(!read.is_held());
}

#[test]
fn page_up_and_page_down_are_keys_a_binding_can_name() {
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert_eq!(
        Chord::from_key("PageUp", Modifiers::default()),
        Some(Chord {
            key: "pageup".into(),
            modifiers: Modifiers::default()
        })
    );
    assert_eq!(
        Chord::from_key("PageDown", shift),
        Some(Chord {
            key: "pagedown".into(),
            modifiers: shift
        })
    );
    assert_eq!(
        Keys::parse("<S-pagedown>"),
        Some(Keys(vec![Chord {
            key: "pagedown".into(),
            modifiers: shift
        }]))
    );
}

#[test]
fn a_held_key_repeats_a_step_and_never_a_start_a_stop_a_toggle_or_a_song() {
    let repeats = |action: &str| binding("x", Context::Global, action).repeats();
    for once in [
        "command.play_stop",
        "transport.stop",
        "command.toggle_recording",
        "command.midi_mute_notes",
        "perform.next_song",
        "perform.previous_song",
        "command.new_project",
    ] {
        assert!(!repeats(once), "{once}");
    }
    for again in ["command.move_cursor_bars", "command.zoom_in", "command.step_track", "command.undo"] {
        assert!(repeats(again), "{again}");
    }
}

#[test]
fn reaper_is_one_reversible_change_and_does_not_replace_personal_keys() {
    let before = after(
        &mine(),
        Bind {
            binding: binding("x", Context::Global, "stop"),
        },
    );
    let mut set = ReaperKeys::default();
    set.bindings.push(binding("x", Context::Global, "undo"));
    let applied = after(
        &before,
        SetReaperKeys {
            bindings: Some(set.clone()),
        },
    );
    assert_eq!(applied.yours(), before.yours());
    assert_eq!(after(&applied, SetReaperKeys { bindings: None }), before);
    set.bindings.push(binding("a", Context::Global, "bad"));
    assert!(matches!(
        before.apply(&SetReaperKeys { bindings: Some(set) }, &known),
        Err(KeyError::UnknownAction { .. })
    ));
    assert!(before.reaper.is_none());
}
