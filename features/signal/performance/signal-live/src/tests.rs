//! Every action's rule, and every refusal, with plain values.

extern crate std;

use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn songs() -> Vec<String> {
    vec!["Fire".to_string(), "Sleigh Ride".to_string(), "Gloria".to_string()]
}

fn patches() -> Vec<PatchName> {
    let patch = |stack: &str, id: &str, name: &str| PatchName {
        stack: stack.to_string(),
        id: format!("{stack}/{id}"),
        name: name.to_string(),
    };
    vec![
        patch("clean", "verb", "Clean Verb"),
        patch("drive", "lead", "Lead"),
        patch("drive", "crunch", "Crunch"),
    ]
}

fn cue(section: &str, patch: &str) -> Cue {
    Cue {
        alternate: None,
        section: section.to_string(),
        patch: patch.to_string(),
    }
}

/// Fire has four sections (Verse twice); the others none.
fn cues_of(title: &str) -> Vec<Cue> {
    match title {
        "Fire" => vec![
            cue("Intro", "Clean Verb"),
            cue("Verse", "Crunch"),
            cue("Chorus", "Lead"),
            cue("Verse", "Crunch"),
        ],
        _ => Vec::new(),
    }
}

fn playing() -> Rig {
    Rig::Playing {
        profile: "Worship Guitar".to_string(),
        device: "MiniFuse".to_string(),
    }
}

fn check(action: LiveAction, rig: &Rig, at: Option<At>) -> Result<Checked, LiveError> {
    let (songs, patches) = (songs(), patches());
    action.check(
        Window {
            songs: &songs,
            at,
            rig,
            patches: &patches,
            macros: &MACROS,
            ports: &ports(),
            interfaces: &interfaces(),
        },
        &cues_of,
    )
}

fn ports() -> Vec<String> {
    ["Stage 88 MIDI 1", "X-Touch INT"].map(String::from).to_vec()
}

fn interfaces() -> Vec<String> {
    ["Stage Box 8", "Built-in"].map(String::from).to_vec()
}

fn unloaded() -> Rig {
    Rig::Unloaded { failed: None }
}

fn name(text: &str) -> Pick {
    Pick::Name(text.to_string())
}

#[test]
fn reads_need_nothing_and_cues_default_to_the_song_the_set_is_on() {
    assert_eq!(check(LiveAction::GetState, &unloaded(), None), Ok(Checked::Read));
    assert_eq!(
        check(LiveAction::GetProfile { profile: None }, &unloaded(), None),
        Ok(Checked::Profile(None))
    );
    assert_eq!(
        check(LiveAction::GetCues { song: None }, &unloaded(), Some(At { song: 2, cue: 0 })),
        Ok(Checked::Cues(2))
    );
    assert_eq!(
        check(
            LiveAction::GetCues {
                song: Some(name("gloria"))
            },
            &unloaded(),
            None
        ),
        Ok(Checked::Cues(2))
    );
    let empty = LiveAction::GetCues { song: None }.check(
        Window {
            songs: &[],
            at: None,
            rig: &unloaded(),
            patches: &[],
            macros: &MACROS,
            ports: &ports(),
            interfaces: &interfaces(),
        },
        &cues_of,
    );
    assert_eq!(empty, Err(LiveError::NoSetOpen));
}

#[test]
fn a_song_is_chosen_by_number_or_title_and_a_missing_one_names_the_set() {
    assert_eq!(
        check(LiveAction::ChooseSong { song: Pick::Number(2) }, &unloaded(), None),
        Ok(Checked::Song(1))
    );
    assert_eq!(
        check(LiveAction::ChooseSong { song: name("sleigh ride") }, &unloaded(), None),
        Ok(Checked::Song(1))
    );
    assert_eq!(
        check(LiveAction::ChooseSong { song: name("3") }, &unloaded(), None),
        Ok(Checked::Song(2)),
        "digits read as a number"
    );
    let missing = check(LiveAction::ChooseSong { song: Pick::Number(4) }, &unloaded(), None);
    assert_eq!(
        missing,
        Err(LiveError::NoSuchSong {
            song: "4".to_string(),
            songs: vec!["1 Fire".to_string(), "2 Sleigh Ride".to_string(), "3 Gloria".to_string()],
        })
    );
    assert!(matches!(
        check(LiveAction::ChooseSong { song: Pick::Number(0) }, &unloaded(), None),
        Err(LiveError::NoSuchSong { .. })
    ));
    assert_eq!(find_song(&[], &Pick::Number(1)), Err(LiveError::NoSetOpen));
}

#[test]
fn a_step_needs_a_set_and_says_which_way() {
    assert_eq!(
        check(LiveAction::StepSection { back: false }, &unloaded(), None),
        Ok(Checked::Step { back: false })
    );
    assert_eq!(
        check(LiveAction::StepSection { back: true }, &unloaded(), None),
        Ok(Checked::Step { back: true })
    );
    let none = LiveAction::StepSection { back: false }.check(
        Window {
            songs: &[],
            at: None,
            rig: &unloaded(),
            patches: &[],
            macros: &MACROS,
            ports: &ports(),
            interfaces: &interfaces(),
        },
        &cues_of,
    );
    assert_eq!(none, Err(LiveError::NoSetOpen));
}

#[test]
fn a_section_is_found_by_number_name_and_which_of_that_name() {
    let go = |song: Option<Pick>, section: Pick, nth: Option<u32>| {
        check(
            LiveAction::GoToSection { song, section, nth },
            &unloaded(),
            Some(At { song: 0, cue: 0 }),
        )
    };
    assert_eq!(go(None, Pick::Number(3), None), Ok(Checked::Section(At { song: 0, cue: 2 })));
    assert_eq!(
        go(Some(name("Fire")), name("verse"), None),
        Ok(Checked::Section(At { song: 0, cue: 1 }))
    );
    assert_eq!(go(None, name("Verse"), Some(2)), Ok(Checked::Section(At { song: 0, cue: 3 })));
    assert_eq!(
        go(None, name("Verse"), Some(3)),
        Err(LiveError::NoSuchSection {
            song: "Fire".to_string(),
            section: "Verse 3".to_string(),
            sections: vec![
                "1 Intro".to_string(),
                "2 Verse".to_string(),
                "3 Chorus".to_string(),
                "4 Verse".to_string()
            ],
        })
    );
    assert!(matches!(go(None, name("Bridge"), None), Err(LiveError::NoSuchSection { .. })));
    assert_eq!(
        go(Some(Pick::Number(2)), Pick::Number(1), None),
        Err(LiveError::NoSections {
            song: "Sleigh Ride".to_string()
        })
    );
}

#[test]
fn a_patch_plays_only_on_a_loaded_rig_and_by_a_name_it_has() {
    let play = |patch: &str, rig: &Rig| check(LiveAction::PlayPatch { patch: patch.to_string() }, rig, None);
    assert_eq!(play("lead", &playing()), Ok(Checked::Patch(1)));
    assert_eq!(play("drive/crunch", &playing()), Ok(Checked::Patch(2)));
    assert_eq!(play("verb", &playing()), Ok(Checked::Patch(0)), "a patch's own id");
    assert_eq!(
        play("Swells", &playing()),
        Err(LiveError::NoSuchPatch {
            patch: "Swells".to_string(),
            patches: vec!["Clean Verb".to_string(), "Lead".to_string(), "Crunch".to_string()],
        })
    );
    assert_eq!(play("Lead", &unloaded()), Err(LiveError::NoRig));
    assert_eq!(play("Lead", &Rig::Asked), Err(LiveError::Loading));
}

#[test]
fn load_and_unload_each_refuse_what_is_already_so() {
    assert_eq!(check(LiveAction::LoadRig, &unloaded(), None), Ok(Checked::Load));
    assert_eq!(
        check(LiveAction::LoadRig, &playing(), None),
        Err(LiveError::AlreadyLoaded {
            profile: "Worship Guitar".to_string()
        })
    );
    assert_eq!(check(LiveAction::LoadRig, &Rig::Asked, None), Err(LiveError::Loading));
    assert_eq!(check(LiveAction::UnloadRig, &playing(), None), Ok(Checked::Unload));
    assert_eq!(check(LiveAction::UnloadRig, &Rig::Asked, None), Ok(Checked::Unload));
    assert_eq!(
        check(
            LiveAction::UnloadRig,
            &Rig::Unloaded {
                failed: Some("no card".to_string())
            },
            None
        ),
        Err(LiveError::NoRig)
    );
}

#[test]
fn the_rig_is_played_from_an_input_that_is_there() {
    let play_from = |port: &str, rig: &Rig| {
        let port = port.to_string();
        check(LiveAction::PlayFrom { port, on: true }, rig, None)
    };
    let (port, on) = ("X-Touch INT".to_string(), true);
    assert_eq!(play_from("x-touch int", &playing()), Ok(Checked::PlayFrom { port, on }));
    assert_eq!(
        play_from("Organ", &playing()),
        Err(LiveError::NoSuchPort {
            port: "Organ".to_string(),
            ports: ports()
        })
    );
    assert_eq!(play_from("X-Touch INT", &unloaded()), Err(LiveError::NoRig));
    assert_eq!(play_from("X-Touch INT", &Rig::Asked), Err(LiveError::Loading));
}

/// With no rig too: that's when one is needed.
#[test]
fn an_interface_thats_there_is_played_through_with_a_rig_or_none() {
    let play_through = |interface: &str, rig: &Rig| {
        let interface = interface.to_string();
        check(LiveAction::PlayThrough { interface }, rig, None)
    };
    for rig in [playing(), unloaded(), Rig::Asked] {
        assert_eq!(
            play_through("stage box 8", &rig),
            Ok(Checked::PlayThrough("Stage Box 8".to_string()))
        );
    }
    assert_eq!(
        play_through("Stage", &playing()),
        Err(LiveError::NoSuchInterface {
            interface: "Stage".to_string(),
            interfaces: interfaces()
        })
    );
}

#[test]
fn a_songs_cues_are_trimmed_and_checked_against_the_profile() {
    let set = |cues: Vec<Cue>| {
        check(
            LiveAction::SetSongCues {
                song: name("Gloria"),
                cues,
            },
            &unloaded(),
            None,
        )
    };
    assert_eq!(
        set(vec![cue(" Intro ", "clean verb"), cue("Chorus", "drive/lead")]),
        Ok(Checked::SetCues {
            song: 2,
            edit: None,
            cues: vec![cue("Intro", "clean verb"), cue("Chorus", "drive/lead")],
        })
    );
    assert_eq!(
        set(Vec::new()),
        Ok(Checked::SetCues {
            song: 2,
            edit: None,
            cues: Vec::new()
        }),
        "no cues: one long section"
    );
    assert!(matches!(set(vec![cue("Intro", "Swells")]), Err(LiveError::NoSuchPatch { .. })));
    assert_eq!(
        set(vec![cue("Intro", "Lead"), cue(" ", "Lead")]),
        Err(LiveError::BadCues {
            why: "cue 2 needs a section and a patch".to_string()
        })
    );
    assert!(matches!(
        set((0..=MOST_CUES).map(|_| cue("Verse", "Lead")).collect()),
        Err(LiveError::BadCues { .. })
    ));
    assert!(matches!(
        check(
            LiveAction::SetSongCues {
                song: name("Nope"),
                cues: Vec::new()
            },
            &unloaded(),
            None
        ),
        Err(LiveError::NoSuchSong { .. })
    ));
    assert_eq!(
        check_cues(&[cue("Intro", "Anything")], &[]).map(|cues| cues.len()),
        Ok(1),
        "no profile known: any patch"
    );
}

#[test]
fn actions_and_refusals_read_back_as_written() {
    let actions = [
        r#"{"action": "get_state"}"#,
        r#"{"action": "get_profile"}"#,
        r#"{"action": "get_cues"}"#,
        r#"{"action": "get_cues", "song": 2}"#,
        r#"{"action": "choose_song", "song": "Fire"}"#,
        r#"{"action": "step_section"}"#,
        r#"{"action": "step_section", "back": true}"#,
        r#"{"action": "go_to_section", "section": "Verse", "nth": 2}"#,
        r#"{"action": "play_patch", "patch": "Lead"}"#,
        r#"{"action": "load_rig"}"#,
        r#"{"action": "unload_rig"}"#,
        r#"{"action": "play_from", "port": "X-Touch INT", "on": true}"#,
        r#"{"action": "get_interfaces"}"#,
        r#"{"action": "play_through", "interface": "Stage Box 8"}"#,
        r#"{"action": "edit_cues", "song": "Fire", "edit": {"edit": "set_patch", "section": 2, "patch": "Lead"}}"#,
        r#"{"action": "edit_cues", "song": 1, "edit": {"edit": "add", "section": "Bridge", "patch": "Lead"}}"#,
        r#"{"action": "edit_cues", "song": 1, "edit": {"edit": "move", "section": 4, "to": 1}}"#,
        r#"{"action": "set_song_cues", "song": 1, "cues": [{"section": "Intro", "patch": "Lead"}]}"#,
    ];
    for text in actions {
        let action: LiveAction = serde_json::from_str(text).unwrap_or_else(|why| panic!("{text}: {why}"));
        let again: LiveAction = serde_json::from_value(serde_json::to_value(&action).expect("written")).expect("read");
        assert_eq!(action, again, "{text}");
    }
    assert_eq!(
        serde_json::from_str::<LiveAction>(r#"{"action": "step_section"}"#).expect("read"),
        LiveAction::StepSection { back: false }
    );
    let refused = LiveError::NoSuchPatch {
        patch: "Swells".to_string(),
        patches: vec!["Lead".to_string()],
    };
    let json = serde_json::to_value(&refused).expect("written");
    assert_eq!(json["error"], "no_such_patch");
    assert_eq!(serde_json::from_value::<LiveError>(json).expect("read"), refused);
    assert_eq!(refused.to_string(), "the profile has no patch Swells; its patches: Lead");
}

#[test]
fn an_edit_changes_one_section_and_is_checked_like_a_whole_song() {
    let edit = |edit: CueEdit| {
        check(
            LiveAction::EditCues {
                song: name("Fire"),
                edit: edit.clone(),
            },
            &unloaded(),
            None,
        )
        .map(|checked| match checked {
            Checked::SetCues {
                song: 0,
                edit: Some(made),
                cues,
            } if made == edit => cues
                .into_iter()
                .map(|cue| format!("{} {}", cue.section, cue.patch))
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        })
    };
    let sections = |cues: Vec<String>| cues.join(", ");
    assert_eq!(
        edit(CueEdit::SetPatch {
            section: 2,
            patch: "Lead".to_string()
        })
        .map(sections),
        Ok("Intro Clean Verb, Verse Lead, Chorus Lead, Verse Crunch".to_string())
    );
    assert_eq!(
        edit(CueEdit::Rename {
            section: 1,
            name: " Pre ".to_string()
        })
        .map(sections),
        Ok("Pre Clean Verb, Verse Crunch, Chorus Lead, Verse Crunch".to_string())
    );
    assert_eq!(
        edit(CueEdit::Add {
            at: Some(1),
            section: "Count".to_string(),
            patch: "Lead".to_string()
        })
        .map(sections),
        Ok("Count Lead, Intro Clean Verb, Verse Crunch, Chorus Lead, Verse Crunch".to_string())
    );
    assert_eq!(
        edit(CueEdit::Add {
            at: None,
            section: "Outro".to_string(),
            patch: "Lead".to_string()
        })
        .map(|cues| cues.len()),
        Ok(5)
    );
    assert_eq!(
        edit(CueEdit::Delete { section: 4 }).map(sections),
        Ok("Intro Clean Verb, Verse Crunch, Chorus Lead".to_string())
    );
    assert_eq!(
        edit(CueEdit::Move { section: 3, to: 1 }).map(sections),
        Ok("Chorus Lead, Intro Clean Verb, Verse Crunch, Verse Crunch".to_string())
    );
    assert!(matches!(edit(CueEdit::Delete { section: 5 }), Err(LiveError::NoSuchSection { .. })));
    assert!(matches!(
        edit(CueEdit::SetPatch {
            section: 0,
            patch: "Lead".to_string()
        }),
        Err(LiveError::NoSuchSection { .. })
    ));
    assert!(matches!(edit(CueEdit::Move { section: 1, to: 5 }), Err(LiveError::BadCues { .. })));
    assert!(matches!(
        edit(CueEdit::Add {
            at: Some(6),
            section: "X".to_string(),
            patch: "Lead".to_string()
        }),
        Err(LiveError::BadCues { .. })
    ));
    assert!(matches!(
        edit(CueEdit::SetPatch {
            section: 1,
            patch: "Swells".to_string()
        }),
        Err(LiveError::NoSuchPatch { .. })
    ));
    assert!(matches!(
        edit(CueEdit::Rename {
            section: 1,
            name: " ".to_string()
        }),
        Err(LiveError::BadCues { .. })
    ));
    // A song with no cues yet takes an add.
    let added = check(
        LiveAction::EditCues {
            song: name("Gloria"),
            edit: CueEdit::Add {
                at: None,
                section: "Intro".to_string(),
                patch: "Lead".to_string(),
            },
        },
        &unloaded(),
        None,
    );
    assert!(matches!(added, Ok(Checked::SetCues { song: 2, .. })), "{added:?}");
}

#[test]
fn auto_patches_are_read_or_switched_with_no_rig_or_set() {
    let auto = |on, now| check(LiveAction::AutoPatches { on, now }, &unloaded(), None);
    assert_eq!(auto(None, false), Ok(Checked::Auto { on: None, now: false }));
    assert_eq!(
        auto(Some(false), false),
        Ok(Checked::Auto {
            on: Some(false),
            now: false
        })
    );
    assert_eq!(auto(Some(true), true), Ok(Checked::Auto { on: Some(true), now: true }));
    let parsed: LiveAction = serde_json::from_str(r#"{"action":"auto_patches","on":false}"#).expect("parses");
    assert_eq!(
        parsed,
        LiveAction::AutoPatches {
            on: Some(false),
            now: false
        }
    );
}

#[test]
fn a_songs_changes_are_read_for_it_or_the_song_the_set_is_on() {
    assert_eq!(
        check(LiveAction::GetChanges { song: None }, &unloaded(), Some(At { song: 1, cue: 0 })),
        Ok(Checked::Changes(1))
    );
    assert_eq!(
        check(LiveAction::GetChanges { song: Some(name("fire")) }, &unloaded(), None),
        Ok(Checked::Changes(0))
    );
}

#[test]
fn a_section_alternates_patches_every_n_bars_and_a_bad_alternation_is_refused() {
    let edit = |every, with: &[&str]| LiveAction::EditCues {
        song: name("Fire"),
        edit: CueEdit::Alternate {
            section: 2,
            every,
            with: with.iter().map(|each| each.to_string()).collect(),
        },
    };
    let Ok(Checked::SetCues { cues, .. }) = check(edit(Some(2), &["Clean Verb"]), &playing(), None) else {
        panic!("an alternation")
    };
    assert_eq!(
        cues[1].alternate,
        Some(Alternate {
            every: 2,
            with: vec!["Clean Verb".to_string()]
        })
    );
    assert!(cues[0].alternate.is_none());
    let Ok(Checked::SetCues { cues, .. }) = check(edit(None, &[]), &playing(), None) else {
        panic!("cleared")
    };
    assert!(cues[1].alternate.is_none());
    assert!(
        matches!(check(edit(Some(0), &["Lead"]), &playing(), None), Err(LiveError::BadCues { .. })),
        "every bar at least"
    );
    assert!(
        matches!(check(edit(Some(2), &[]), &playing(), None), Err(LiveError::BadCues { .. })),
        "another patch"
    );
    assert!(
        matches!(
            check(edit(Some(2), &["Nope"]), &playing(), None),
            Err(LiveError::NoSuchPatch { .. })
        ),
        "a patch the profile has"
    );
}

const MACROS: [String; 0] = [];

#[test]
fn a_macro_is_turned_by_its_name_from_0_to_1() {
    let macros = ["Gate".to_string(), "Delay".to_string()];
    let window = Window {
        songs: &[],
        at: None,
        rig: &unloaded(),
        patches: &[],
        macros: &macros,
        ports: &[],
        interfaces: &interfaces(),
    };
    let none = |_: &str| Vec::new();
    assert_eq!(LiveAction::GetMacros.check(window, &none), Ok(Checked::Macros));
    assert_eq!(
        LiveAction::SetMacro {
            name: "delay".into(),
            value: 0.75
        }
        .check(window, &none),
        Ok(Checked::Macro(1, 0.75))
    );
    assert!(
        matches!(LiveAction::SetMacro { name: "Width".into(), value: 0.5 }.check(window, &none), Err(LiveError::NoSuchMacro { macros, .. }) if macros == ["Gate", "Delay"])
    );
    assert!(matches!(
        LiveAction::SetMacro {
            name: "Gate".into(),
            value: 1.5
        }
        .check(window, &none),
        Err(LiveError::MacroValue { .. })
    ));
    let asked: LiveAction = serde_json::from_str(r#"{"action": "set_live_macro", "name": "Delay", "value": 0.25}"#).unwrap();
    assert_eq!(
        asked,
        LiveAction::SetMacro {
            name: "Delay".into(),
            value: 0.25
        }
    );
}

#[test]
fn a_profile_edit_needs_a_profile_and_reads_as_the_build_views_edit() {
    let edit = LiveAction::ProfileEdit {
        profile: "Sunday".into(),
        edit: StackEdit::NewPatch {
            stack: "Clean".into(),
            name: "Clean 2".into(),
            copy_of: Some("Clean/Clean".into()),
        },
    };
    assert_eq!(check(edit.clone(), &unloaded(), None), Ok(Checked::EditProfile(edit.clone())));
    let nameless = LiveAction::ProfileEdit {
        profile: " ".into(),
        edit: StackEdit::DeleteStack { stack: "Lead".into() },
    };
    assert!(matches!(check(nameless, &unloaded(), None), Err(LiveError::BadProfile { .. })));
    let text = r#"{"edit": "move_patch", "stack": "Clean", "patch": "Verb", "into": "Lead", "to": 0}"#;
    assert_eq!(
        serde_json::from_str::<StackEdit>(text).expect("read"),
        StackEdit::MovePatch {
            stack: "Clean".into(),
            patch: "Verb".into(),
            into: "Lead".into(),
            to: 0,
            copy: false
        }
    );
}

#[test]
fn a_new_profile_and_a_module_presets_rename_and_delete_need_their_names() {
    let new = LiveAction::ProfileNew {
        profile: "Sunday".into(),
        from: NewProfileFrom::CopyOf { profile: "Worship".into() },
    };
    assert_eq!(check(new.clone(), &unloaded(), None), Ok(Checked::EditProfile(new)));
    let copy_of_nothing = LiveAction::ProfileNew {
        profile: "Sunday".into(),
        from: NewProfileFrom::CopyOf { profile: " ".into() },
    };
    assert!(matches!(
        check(copy_of_nothing, &unloaded(), None),
        Err(LiveError::BadProfile { .. })
    ));
    let rename = LiveAction::ModulePresetRename {
        module: "Time".into(),
        preset: "Hall".into(),
        to: "".into(),
    };
    assert!(
        matches!(check(rename, &unloaded(), None), Err(LiveError::BadProfile { .. })),
        "a new name needed"
    );
    let delete = LiveAction::ModulePresetDelete {
        module: "Time".into(),
        preset: "Hall".into(),
    };
    assert_eq!(check(delete.clone(), &unloaded(), None), Ok(Checked::EditProfile(delete)));
    let text = r#"{"profile": "Sunday", "from": "factory"}"#;
    assert!(serde_json::from_str::<serde_json::Value>(text).is_ok());
    assert_eq!(
        serde_json::from_str::<NewProfileFrom>(r#""empty""#).expect("read"),
        NewProfileFrom::Empty
    );
}

#[test]
fn a_song_override_finds_its_song_and_scene() {
    let set = |scene: Option<&str>| OverrideChange::Set {
        scene: scene.map(Into::into),
        block: "dly1".into(),
        param: "mix".into(),
        value: 0.3,
    };
    let action = |song: Option<Pick>, change: OverrideChange| LiveAction::SongOverride { song, change };
    // Song-wide, on the song the set is on.
    assert_eq!(
        check(action(None, set(None)), &unloaded(), Some(At { song: 1, cue: 0 })),
        Ok(Checked::Overrides {
            song: 1,
            scene: None,
            change: set(None)
        })
    );
    // One scene, by its name, on a song by name.
    assert_eq!(
        check(action(Some(name("gloria")), set(Some("lead"))), &unloaded(), None),
        Ok(Checked::Overrides {
            song: 2,
            scene: Some(1),
            change: set(Some("lead"))
        })
    );
    // A scene the profile hasn't.
    assert!(matches!(
        check(action(None, set(Some("Ambient"))), &unloaded(), None),
        Err(LiveError::NoSuchPatch { .. })
    ));
    // A list needs nothing but a set.
    assert!(matches!(
        check(action(None, OverrideChange::List), &unloaded(), None),
        Ok(Checked::Overrides { song: 0, scene: None, .. })
    ));
}

#[test]
fn a_song_override_refuses_no_name_no_number_and_a_param_without_its_block() {
    let action = |change: OverrideChange| LiveAction::SongOverride { song: None, change };
    let nan = OverrideChange::Set {
        scene: None,
        block: "dly1".into(),
        param: "mix".into(),
        value: f64::NAN,
    };
    assert!(matches!(check(action(nan), &unloaded(), None), Err(LiveError::BadProfile { .. })));
    let nameless = OverrideChange::Bypass {
        scene: None,
        block: " ".into(),
        on: Some(true),
    };
    assert!(matches!(
        check(action(nameless), &unloaded(), None),
        Err(LiveError::BadProfile { .. })
    ));
    let loose = OverrideChange::Revert {
        scene: None,
        block: None,
        param: Some("mix".into()),
    };
    assert!(matches!(check(action(loose), &unloaded(), None), Err(LiveError::BadProfile { .. })));
    let text =
        r#"{"action":"song_override","song":"Fire","change":{"change":"set","scene":"lead","block":"dly1","param":"mix","value":0.4}}"#;
    assert!(matches!(
        serde_json::from_str::<LiveAction>(text),
        Ok(LiveAction::SongOverride { .. })
    ));
}
