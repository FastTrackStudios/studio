extern crate std;
use std::{collections::BTreeSet, string::String, vec, vec::Vec};

use mixer::{MixerAction, MixerError};
use track::{TrackError, TrackId};
use transport::TransportAction;

use super::*;

fn value(json: &str) -> Value {
    serde_json::from_str(json).expect("JSON")
}

fn action(json: &str) -> Result<Action, ActionError> {
    Action::from_value(value(json))
}

/// Every `"action"` constant in a schema: the names its enum reads. Not
/// its definitions: an action that carries another enum's (`song_chart`'s
/// `edit_chart_document`, a `ChartDocumentAction`) has that enum's names
/// there, and they aren't this contract's.
fn consts(schema: &serde_json::Value, into: &mut BTreeSet<String>) {
    match schema {
        serde_json::Value::Object(fields) => {
            if let Some(name) = fields
                .get("properties")
                .and_then(|p| p.get("action"))
                .and_then(|a| a.get("const"))
                .and_then(|c| c.as_str())
            {
                into.insert(name.into());
            }
            fields
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "$defs" | "definitions"))
                .for_each(|(_, value)| consts(value, into));
        }
        serde_json::Value::Array(values) => values.iter().for_each(|value| consts(value, into)),
        _ => {}
    }
}

#[test]
fn the_catalog_names_every_action_as_its_contract_reads_it() {
    let contracts: BTreeSet<&str> = CATALOG.iter().map(|entry| entry.name.contract).collect();
    for contract in contracts {
        let entries: Vec<&Entry> = CATALOG.iter().filter(|entry| entry.name.contract == contract).collect();
        let mut read = BTreeSet::new();
        consts(&serde_json::to_value((entries[0].schema)()).unwrap(), &mut read);
        let listed: BTreeSet<String> = entries.iter().map(|entry| entry.name.action.into()).collect();
        assert_eq!(listed, read, "{contract}: the table's names are the names its enum reads");
    }
}

#[test]
fn listen_compare_leaves_the_original_bare_name_with_editing() {
    assert_eq!(crate::resolve(CATALOG, "compare").unwrap().name.contract, "edit_read");
    assert_eq!(crate::resolve(CATALOG, "listen.compare").unwrap().name.contract, "listen");
}

#[test]
fn every_action_has_one_name_and_every_bare_name_one_contract() {
    let mut names = BTreeSet::new();
    let mut bare = BTreeSet::new();
    for entry in CATALOG {
        assert!(names.insert(entry.name), "{} twice", entry.name);
        // The keymap's commands are named whole only (`command.play`): a bare
        // name is never theirs (`resolve`).
        if !crate::qualified_only(entry.name) {
            assert!(bare.insert(entry.name.action), "{} is used by two contracts", entry.name.action);
        }
    }
    // And a bare name that's a command's too resolves to the other contract's.
    assert_eq!(crate::resolve(CATALOG, "play").map(|entry| entry.name.contract), Ok("transport"));
    assert_eq!(
        crate::resolve(CATALOG, "command.play").map(|entry| entry.name.contract),
        Ok("command")
    );
    assert!(CATALOG.len() >= 127, "{} actions", CATALOG.len());
}

#[test]
fn an_action_is_read_by_its_full_name_its_bare_name_or_with_its_contract_beside_it() {
    let expected = Action::Mixer(MixerAction::SetVolume {
        id: TrackId(2).into(),
        gain: 0.5,
    });
    assert_eq!(
        action(r#"{"action": "mixer.set_volume", "id": 2, "gain": 0.5}"#),
        Ok(expected.clone())
    );
    assert_eq!(action(r#"{"action": "set_volume", "id": 2, "gain": 0.5}"#), Ok(expected.clone()));
    assert_eq!(
        action(r#"{"contract": "mixer", "action": "set_volume", "id": 2, "gain": 0.5}"#),
        Ok(expected.clone())
    );
    assert_eq!(expected.name().to_string(), "mixer.set_volume");
    // Written back, it reads the same.
    let written = serde_json::to_value(&expected).unwrap();
    assert_eq!(
        written,
        serde_json::json!({"contract": "mixer", "action": "set_volume", "id": 2, "gain": 0.5})
    );
    assert_eq!(serde_json::from_value::<Action>(written).unwrap(), expected);
}

#[test]
fn an_unknown_action_is_refused_by_name() {
    assert_eq!(
        action(r#"{"action": "set_volumee", "id": 2}"#),
        Err(ActionError::UnknownAction {
            name: "set_volumee".into()
        })
    );
    assert_eq!(
        action(r#"{"action": "transport.set_volume"}"#),
        Err(ActionError::UnknownAction {
            name: "transport.set_volume".into()
        }),
        "a real action, under the wrong contract"
    );
    assert_eq!(
        action(r#"{"action": "nonsense.play"}"#),
        Err(ActionError::UnknownAction {
            name: "nonsense.play".into()
        })
    );
    let said = serde_json::from_str::<Action>(r#"{"action": "fly"}"#).unwrap_err().to_string();
    assert!(said.contains("there's no action called fly"), "{said}");
}

#[test]
fn an_action_that_isnt_an_object_or_has_no_name_is_refused() {
    assert_eq!(action("[1]"), Err(ActionError::NotAnObject));
    assert_eq!(action(r#"{"id": 2}"#), Err(ActionError::NoName));
}

#[test]
fn bad_arguments_are_refused_naming_the_action_and_why() {
    let Err(ActionError::BadArguments { name, why }) = action(r#"{"action": "set_volume", "id": 2}"#) else {
        panic!("refused")
    };
    assert_eq!(name, "mixer.set_volume");
    assert!(why.contains("gain"), "{why}");
}

#[test]
fn a_bare_name_two_contracts_had_would_be_refused_as_ambiguous() {
    let entry = |contract, action| Entry {
        name: ActionName { contract, action },
        effect: Effect::Changes,
        schema: schema_of::<TransportAction>,
        needs: None,
    };
    let catalog = [entry("one", "go"), entry("two", "go"), entry("two", "stay")];
    assert_eq!(
        resolve(&catalog, "go").map(|entry| entry.name),
        Err(ActionError::Ambiguous {
            name: "go".into(),
            candidates: vec!["one.go".into(), "two.go".into()]
        })
    );
    assert_eq!(resolve(&catalog, "two.go").map(|entry| entry.name.contract), Ok("two"));
    assert_eq!(resolve(&catalog, "stay").map(|entry| entry.name.contract), Ok("two"));
}

#[test]
fn a_refusal_read_back_is_its_own_contracts() {
    let mixer = Refusal::Mixer(MixerError::NoSuchTrack { id: TrackId(4) });
    let track = Refusal::Track(TrackError::NoSuchTrack { id: TrackId(4) });
    let (mixer_json, track_json) = (serde_json::to_value(&mixer).unwrap(), serde_json::to_value(&track).unwrap());
    assert_eq!(
        mixer_json,
        serde_json::json!({"contract": "mixer", "error": "no_such_track", "id": 4})
    );
    assert_eq!(serde_json::from_value::<Refusal>(mixer_json).unwrap(), mixer);
    assert_eq!(
        serde_json::from_value::<Refusal>(track_json).unwrap(),
        track,
        "the same word, the other contract"
    );
    let unknown = Refusal::from(ActionError::UnknownAction { name: "fly".into() });
    assert_eq!(
        serde_json::to_value(&unknown).unwrap(),
        serde_json::json!({"contract": "actions", "error": "unknown_action", "name": "fly"})
    );
    assert_eq!(
        Refusal::from(project::ProjectError::Mixer(MixerError::NoSuchTrack { id: TrackId(4) })),
        mixer,
        "a project error keeps its contract"
    );
}

/// A contract that passes on another's refusal (a listen's render, a
/// chain's block) writes one `error`, the inner one, and reads it back.
#[test]
fn a_refusal_inside_a_refusal_reads_back() {
    let outside = Refusal::Listen(render::ListenError::Render(render::RenderError::FolderOutside));
    let layer = Refusal::Effects(effect_chains::EffectsError::Signal(signal::SignalError::NoSuchLayer {
        layer: "Tone".into(),
    }));
    for refusal in [outside, layer] {
        let sent = serde_json::to_string(&refusal).unwrap();
        assert_eq!(sent.matches("\"error\"").count(), 1, "{sent}");
        assert_eq!(serde_json::from_str::<Refusal>(&sent).unwrap(), refusal, "{sent}");
    }
}

#[test]
fn each_action_says_what_it_does() {
    let effect = |json: &str| action(json).map(|action| action.effect());
    assert_eq!(effect(r#"{"action": "get_project"}"#), Ok(Effect::Reads));
    assert_eq!(effect(r#"{"action": "remove_track", "id": 1}"#), Ok(Effect::Destroys));
    assert_eq!(effect(r#"{"action": "play"}"#), Ok(Effect::Changes));
    assert!(
        CATALOG
            .iter()
            .filter(|entry| entry.name.contract == "read")
            .all(|entry| entry.effect == Effect::Reads)
    );
}

#[test]
fn each_action_says_what_permission_it_needs() {
    let needs = |json: &str| action(json).map(|action| action.needs());
    let clip = |name: &str| needs(&std::format!(r#"{{"action":"{name}","track":1,"scene":1}}"#)).unwrap();
    assert_eq!(clip("clip_launch.launch_clip"), Some(Permission::Transport));
    assert_eq!(clip("clip_launch.record_clip"), Some(Permission::Edit), "its take is in the song");
    assert_eq!(needs(r#"{"action": "undo"}"#), Ok(Some(Permission::Edit)));
    let revert = r#"{"action": "revert_step", "step": "18446744073709551615-47"}"#;
    assert_eq!(needs(revert), Ok(Some(Permission::Edit)));
    assert_eq!(needs(r#"{"action": "list_steps"}"#), Ok(None));
    assert_eq!(
        needs(r#"{"action": "set_mute", "id": 1, "muted": true}"#),
        Ok(Some(Permission::Edit))
    );
    assert_eq!(needs(r#"{"action": "play"}"#), Ok(Some(Permission::Transport)));
    assert_eq!(needs(r#"{"action": "share"}"#), Ok(Some(Permission::Load)));
    assert_eq!(needs(r#"{"action": "set_zoom", "zoom": 50}"#), Ok(None), "your own view");
    assert_eq!(needs(r#"{"action": "lock"}"#), Ok(None), "this device's");
    assert_eq!(needs(r#"{"action": "get_transport"}"#), Ok(None));
}

#[test]
fn a_document_action_is_the_projects_and_nothing_else_is() {
    let mute = action(r#"{"action": "set_mute", "id": 1, "muted": true}"#).unwrap();
    assert!(matches!(
        mute.project(),
        Some(project::ProjectAction::Mixer(MixerAction::SetMute { muted: true, .. }))
    ));
    assert_eq!(
        action(r#"{"action": "redo"}"#).unwrap().project(),
        Some(project::ProjectAction::History(project::HistoryAction::Redo))
    );
    assert_eq!(Action::from(TransportAction::Play).project(), None);
}

#[test]
fn a_request_carries_who_it_is_by() {
    let request = Request::from_value(value(r#"{"action": "undo", "by": {"person": 2, "device": 20}}"#)).unwrap();
    assert_eq!(
        request.by,
        Author {
            person: session::PersonId(2),
            device: session::DeviceId(20)
        }
    );
    assert_eq!(request.action, Action::History(project::HistoryAction::Undo));
    let anyone = Request::from_value(value(r#"{"action": "undo"}"#)).unwrap();
    assert_eq!(anyone.by, Author::LOCAL);
    assert!(matches!(
        Request::from_value(value(r#"{"action": "undo", "by": "me"}"#)),
        Err(ActionError::BadArguments { .. })
    ));
}

#[test]
fn every_contracts_action_reads_back_as_written() {
    for json in [
        r#"{"action": "seek", "seconds": 2.0}"#,
        r#"{"action": "add_track", "track": {"id": 4, "name": "Keys"}}"#,
        r#"{"action": "set_time_selection", "range": {"start": 1.0, "end": 2.0}}"#,
        r#"{"action": "follow", "whom": 2}"#,
        r#"{"action": "lock"}"#,
        r#"{"action": "connect", "invite": "fts-session:a/b/c"}"#,
        r#"{"action": "follow_clock", "source": {"kind": "art_net"}}"#,
        r#"{"action": "list_actions"}"#,
    ] {
        let read = action(json).unwrap_or_else(|why| panic!("{json}: {why}"));
        let again: Action = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(again, read, "{json}");
    }
}

#[test]
fn key_bindings_and_surfaces_ask_the_catalog_whether_an_action_exists() {
    use key_bindings::{Binding, Context, KeyAction, KeyBindings, KeyError, Keys};
    let bindings = KeyBindings::default()
        .apply(&KeyAction::AddProfile { name: "Mine".into() }, &is_action)
        .unwrap();
    let bind = |name: &str| {
        bindings.apply(
            &KeyAction::BindKeys {
                profile: "Mine".into(),
                binding: Binding {
                    keys: Keys::parse("<space>").unwrap(),
                    context: Context::Global,
                    run: Call::new(name),
                    description: None,
                    release: None,
                },
            },
            &is_action,
        )
    };
    assert!(bind("transport.play").is_ok());
    assert!(bind("play").is_ok());
    assert_eq!(
        bind("transport.fly"),
        Err(KeyError::UnknownAction {
            name: "transport.fly".into()
        })
    );
    let refusal = Refusal::from(KeyError::NoKeys);
    assert_eq!(
        serde_json::to_value(&refusal).unwrap(),
        serde_json::json!({"contract": "key_bindings", "error": "no_keys"})
    );
}

#[test]
fn a_grouped_gesture_has_a_name_and_is_the_projects_grouped_action() {
    let gang = action(r#"{"action": "gang", "grouped": {"action": "set_volume", "id": 2, "gain": 0.5}}"#).expect("read by its bare name");
    assert_eq!(gang.name().to_string(), "grouped.gang");
    let set = MixerAction::SetVolume {
        id: TrackId(2).into(),
        gain: 0.5,
    };
    assert_eq!(gang.project(), Some(project::ProjectAction::Grouped { grouped: set }));
    assert_eq!(gang.needs(), Some(Permission::Edit));
}

#[test]
fn video_capture_is_named_apart_from_the_transport() {
    let stop = action(r#"{"action": "stop_video_capture"}"#).expect("its own name");
    assert_eq!(stop.name().to_string(), "video_capture.stop_video_capture");
    assert_eq!(action(r#"{"action": "stop"}"#).unwrap().name().to_string(), "transport.stop");
    assert_eq!(stop.project(), None, "a capture device's, not the document's");
}

#[test]
fn a_batch_is_document_edits_one_to_sixty_four_and_reads_as_sent() {
    let batch = Batch::from_value(value(
        r#"{"actions": [{"action": "add_track", "track": {"id": 1, "name": "Kick"}}, {"action": "set_volume", "id": 1, "gain": 0.5}], "label": "Drum setup", "if_revision": 4}"#,
    ))
    .expect("reads");
    assert_eq!(
        (batch.actions.len(), batch.label.as_deref(), batch.if_revision),
        (2, Some("Drum setup"), Some(4))
    );
    assert_eq!(batch.check(), Ok(()));
    let with = |json: &str| Batch::from_value(value(json));
    assert_eq!(with(r#"{"actions": []}"#).unwrap().check(), Err(BatchError::Empty));
    assert_eq!(
        with(r#"{"actions": [{"action": "add_track", "track": {"id": 1, "name": "Kick"}}, {"action": "play"}]}"#)
            .unwrap()
            .check(),
        Err(BatchError::NotADocumentEdit {
            step: 1,
            name: "transport.play".into()
        })
    );
    assert!(matches!(
        with(r#"{"actions": [{"action": "undo"}]}"#).unwrap().check(),
        Err(BatchError::NotADocumentEdit { step: 0, .. })
    ));
    assert!(matches!(
        with(r#"{"actions": [{"action": "nonsense"}]}"#),
        Err(BatchError::NotAnAction { step: 0, .. })
    ));
    let many = Batch {
        actions: vec![batch.actions[0].clone(); MAX_BATCH + 1],
        ..batch
    };
    assert_eq!(many.check(), Err(BatchError::TooMany { count: MAX_BATCH + 1 }));
}

#[test]
fn a_wrapped_action_is_called_by_its_name_with_what_it_is_on() {
    let held = action(r#"{"action": "keep_comp_stretch", "group": 3, "start": 1.0, "end": 2.0, "take": "2"}"#).expect("comp holds by name");
    assert_eq!(held.name().to_string(), "comp_holds.keep_comp_stretch");
    let bypass = action(r#"{"action": "bypass_block", "owner": {"track": 1}, "layer": "Main", "block": "7", "bypass": true}"#)
        .expect("effects by name");
    assert_eq!(bypass.name().to_string(), "effects.bypass_block");
}

mod coverage;

/// Every refusal has its row (the table's `match` has no wildcard: one
/// without doesn't compile), and every read a row names is a read there is.
#[test]
fn every_read_a_refusal_names_is_a_read_in_the_catalog() {
    for read in crate::refusals::READS {
        let entry = crate::resolve(CATALOG, read).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!((entry.effect, entry.name.to_string().as_str()), (Effect::Reads, *read));
    }
}

#[test]
fn a_refusal_says_what_kind_it_is_whether_to_try_again_and_what_to_read() {
    let reason = |refusal: Refusal| refusal.reason();
    let missing = reason(Refusal::Mixer(MixerError::NoSuchTrack { id: TrackId(4) }));
    assert_eq!(
        (missing.class, missing.retry, missing.see),
        (Class::NotFound, Retry::AfterReading, ["read.get_project"].as_slice())
    );
    assert_eq!(
        reason(Refusal::Track(TrackError::TrackExists { id: TrackId(4) })).class,
        Class::Conflict
    );
    assert_eq!(
        reason(Refusal::Transport(transport::TransportError::Busy)).retry,
        Retry::Later { after_ms: 50 }
    );
    // One contract's inside another's is classed as itself, read where the one asked is.
    let inside = reason(Refusal::Effects(effect_chains::EffectsError::Signal(
        signal::SignalError::NoSuchLayer { layer: "Nope".into() },
    )));
    assert_eq!(
        (inside.class, inside.see),
        (Class::NotFound, ["effects_read.list_chains"].as_slice())
    );
    // A batch's: the step's, or its own.
    let step = BatchError::Refused {
        step: 2,
        why: alloc::boxed::Box::new(Refusal::Mixer(MixerError::NoSuchTrack { id: TrackId(4) })),
    };
    assert_eq!((step.reason(), step.step()), (missing, Some(2)));
    assert_eq!(BatchError::TooMany { count: 65 }.reason().class, Class::Limit);
    assert_eq!(
        BatchError::Stale {
            expected: 1,
            now: 2,
            changed: Vec::new()
        }
        .step(),
        None
    );
}

/// A refusal crosses a wire as JSON (an attached agent reads the app's):
/// one contract's inside another's must read back as itself.
#[test]
fn a_refusal_holding_another_contracts_reads_back_as_itself() {
    use automation::{AutomationError, AutomationItemError};
    let refusals = [
        Refusal::Effects(effect_chains::EffectsError::Signal(signal::SignalError::NoSuchLayer {
            layer: "Nope".into(),
        })),
        Refusal::Patch(patch::PatchError::Fixture(fixture::FixtureError::NoSuchType { name: "Par".into() })),
        Refusal::AutomationItems(AutomationItemError::Point(AutomationError::OutOfOrder)),
        Refusal::Edit(editing::RequestError::Editing(editing::EditingError::BadGrid { grid: 3 })),
        Refusal::Listen(render::ListenError::Render(render::RenderError::NoRegions)),
        Refusal::Setlist(setlist::SetlistError::Song(song::SongError::NoTitle)),
        Refusal::Perform(setlist::PerformError::Setlist(setlist::SetlistError::Song(
            song::SongError::NoTitle,
        ))),
        Refusal::SongChart(song_chart::SongChartError::Document(chart_document::ChartDocumentError::NoSymbol)),
        Refusal::MidiDevice(midi_device::MidiDeviceError::Driver { why: "gone".into() }),
    ];
    for refusal in refusals {
        let written = serde_json::to_value(&refusal).unwrap();
        assert!(written["error"].is_string(), "{written}");
        assert_eq!(serde_json::from_value::<Refusal>(written.clone()).unwrap(), refusal, "{written}");
    }
}

/// The version's own lists name actions there are, each once, and never
/// one that's going away with nothing said about when.
#[test]
fn what_the_api_says_of_actions_is_said_of_actions_there_are() {
    let known = |name: &str| CATALOG.iter().any(|entry| entry.name.to_string() == name);
    for (name, since) in ARRIVED {
        assert!(known(name), "{name} arrived in {since}, and isn't an action");
        assert!(*since <= API_VERSION, "{name} arrives in {since}, after {API_VERSION}");
    }
    for going in DEPRECATED {
        assert!(known(going.name), "{} isn't an action", going.name);
        assert!(
            going.replaced_by.is_none_or(known),
            "{} is replaced by {:?}, which isn't an action",
            going.name,
            going.replaced_by
        );
        assert!(
            going.removed_in > API_VERSION.major,
            "{} was to be gone in {}",
            going.name,
            going.removed_in
        );
    }
    for alias in ALIASES {
        assert!(!known(alias.old), "{} is an action again: its alias is never asked", alias.old);
        assert!(
            known(alias.new),
            "{} is an alias of {}, which isn't an action",
            alias.old,
            alias.new
        );
        assert!(
            alias.removed_in > API_VERSION.major,
            "the old name {} was to be gone in {}",
            alias.old,
            alias.removed_in
        );
    }
}

#[test]
fn volume_lock_is_a_named_mcp_action() {
    let lock = action(r#"{"action":"mixer.set_volume_locked","id":2,"locked":true}"#).unwrap();
    assert_eq!(
        lock,
        Action::Mixer(MixerAction::SetVolumeLocked {
            id: TrackId(2).into(),
            locked: true,
            level: None,
        })
    );
    assert_eq!(lock.name().to_string(), "mixer.set_volume_locked");
}

#[test]
fn a_song_marker_and_an_event_marker_have_distinct_names() {
    let preview =
        action(r#"{"action":"edit_read.preview","request":{"action":"move_marker","group":1,"id":"a","to":{"by":{"ms":5}}}}"#).unwrap();
    assert_eq!(preview.name().to_string(), "edit_read.preview");
    let mark = action(r#"{"action":"move_marker","id":1,"at":2}"#).unwrap();
    assert_eq!(mark.name().to_string(), "marker.move_marker");
    let event = action(r#"{"action":"move_event_marker","group":1,"id":"a","to":{"by":{"ms":5}}}"#).unwrap();
    assert_eq!(event.name().to_string(), "edit.move_event_marker");
    assert_eq!(
        action(r#"{"action":"edit.move_marker","group":1,"id":"a","to":{"by":{"ms":5}}}"#),
        Ok(event)
    );
}

#[test]
fn carrying_a_chord_and_carrying_automation_have_distinct_names() {
    let chord = action(r#"{"action":"carry_over","bar":1,"beat":3}"#).unwrap();
    assert_eq!(chord.name().to_string(), "chart.carry_over");
    let rides = action(r#"{"action":"carry_automation","rides":[]}"#).unwrap();
    assert_eq!(rides.name().to_string(), "automation.carry_automation");
    assert_eq!(action(r#"{"action":"automation.carry_over","rides":[]}"#), Ok(rides));
}
