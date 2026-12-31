extern crate std;

use super::*;

fn keys() -> PortInfo {
    PortInfo::input("hw:1,0", "Keystation 61 MIDI 1")
}

fn synth() -> PortInfo {
    PortInfo::output("hw:2,0", "Synth Out")
}

fn plugged() -> MidiState {
    MidiState::default().plugged(keys()).plugged(synth())
}

fn on(port: &PortInfo) -> MidiState {
    plugged()
        .apply(&MidiDeviceAction::EnableInput {
            port: port.id.clone(),
            enabled: true,
        })
        .unwrap()
}

#[test]
fn a_selector_matches_names_as_the_old_backends_did() {
    let name = "Keystation 61 MIDI 1";
    assert!(PortSelector::All.matches(name) && PortSelector::Default.matches(name));
    assert!(PortSelector::NameContains("keystation".into()).matches(name));
    assert!(PortSelector::NameContains(String::new()).matches(name));
    assert!(!PortSelector::NameContains("launchpad".into()).matches(name));
    assert!(PortSelector::Id(PortId(name.into())).matches(name));
    assert!(
        !PortSelector::Id(PortId("Keystation".into())).matches(name),
        "an id is the whole name"
    );
    assert!(
        !PortSelector::Virtual(name.into()).matches(name),
        "a virtual port is made, not found"
    );
}

#[test]
fn select_chooses_ports_of_one_direction() {
    let state = plugged().plugged(PortInfo::input("hw:3,0", "Launchpad"));
    let ids = |selector: PortSelector, direction| -> std::vec::Vec<String> {
        state.select(&selector, direction).map(|port| port.id.0.clone()).collect()
    };
    assert_eq!(ids(PortSelector::Default, Direction::Input), ["hw:1,0"]);
    assert_eq!(ids(PortSelector::All, Direction::Input), ["hw:1,0", "hw:3,0"]);
    assert_eq!(ids(PortSelector::NameContains("launch".into()), Direction::Input), ["hw:3,0"]);
    assert_eq!(ids(PortSelector::Id("hw:2,0".into()), Direction::Output), ["hw:2,0"]);
    assert_eq!(
        ids(PortSelector::Id("hw:2,0".into()), Direction::Input),
        std::vec::Vec::<String>::new()
    );
}

#[test]
fn a_port_appears_and_disappears_and_its_settings_wait_for_it() {
    let state = on(&keys());
    let gone = state.unplugged(&keys().id).unwrap();
    assert!(gone.port(&keys().id).is_none());
    assert!(gone.input(&keys().id).enabled, "settings kept while unplugged");
    let back = gone.plugged(keys());
    assert_eq!(back.port(&keys().id), Some(&keys()));
    assert!(back.input(&keys().id).enabled);
}

#[test]
fn a_port_appearing_again_is_listed_once_with_its_new_name() {
    let renamed = PortInfo {
        name: "Keystation 61 MK3".into(),
        ..keys()
    };
    let state = plugged().plugged(renamed.clone());
    assert_eq!(state.ports.len(), 2);
    assert_eq!(state.port(&keys().id), Some(&renamed));
}

#[test]
fn unplugging_a_port_that_isnt_there_is_refused() {
    assert_eq!(
        MidiState::default().unplugged(&"hw:9,0".into()),
        Err(MidiDeviceError::NoSuchPort { port: "hw:9,0".into() })
    );
}

#[test]
fn each_action_sets_what_it_says() {
    let port = keys().id;
    let out = synth().id;
    let state = plugged()
        .apply(&MidiDeviceAction::EnableInput {
            port: port.clone(),
            enabled: true,
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::SetInputChannels {
                port: port.clone(),
                channels: Channels::only(10)?,
            })
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::MapInputChannel {
                port: port.clone(),
                to: Some(1),
            })
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::SetInputSync {
                port: port.clone(),
                clock: true,
                transport: false,
            })
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::EnableOutput {
                port: out.clone(),
                enabled: true,
            })
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::SetOutputSync {
                port: out.clone(),
                clock: true,
                transport: true,
            })
        })
        .and_then(|s| {
            s.apply(&MidiDeviceAction::SetPatchLead {
                port: out.clone(),
                ms: 9_000,
            })
        })
        .unwrap();
    assert_eq!(
        state.input(&port),
        InputSettings {
            enabled: true,
            channels: Channels(1 << 9),
            map_to: Some(1),
            clock: true,
            transport: false
        }
    );
    assert_eq!(
        state.output(&out),
        OutputSettings {
            enabled: true,
            clock: true,
            transport: true,
            patch_lead_ms: MOST_PATCH_LEAD_MS,
        }
    );
}

#[test]
fn a_port_not_plugged_in_can_be_set_ahead() {
    let later: PortId = "usb:later".into();
    let state = MidiState::default()
        .apply(&MidiDeviceAction::EnableOutput {
            port: later.clone(),
            enabled: true,
        })
        .unwrap();
    assert!(state.output(&later).enabled);
}

#[test]
fn a_bad_channel_or_the_wrong_direction_is_refused() {
    let port = keys().id;
    assert_eq!(
        plugged().apply(&MidiDeviceAction::MapInputChannel {
            port: port.clone(),
            to: Some(17)
        }),
        Err(MidiDeviceError::BadChannel { channel: 17 })
    );
    assert_eq!(Channels::only(0), Err(MidiDeviceError::BadChannel { channel: 0 }));
    assert_eq!(
        plugged().apply(&MidiDeviceAction::EnableOutput {
            port: port.clone(),
            enabled: true
        }),
        Err(MidiDeviceError::WrongDirection {
            port,
            direction: Direction::Input
        })
    );
    assert_eq!(
        plugged().apply(&MidiDeviceAction::EnableInput {
            port: synth().id,
            enabled: true
        }),
        Err(MidiDeviceError::WrongDirection {
            port: synth().id,
            direction: Direction::Output
        })
    );
}

#[test]
fn an_input_lets_through_its_channels_mapped_and_its_sync_only_when_followed() {
    let mut input = InputSettings {
        enabled: true,
        channels: Channels::only(10).unwrap(),
        map_to: Some(1),
        ..InputSettings::default()
    };
    let drum = MidiEvent::note_on(3, 9, 36, 100); // channel 10
    let piano = MidiEvent::note_on(3, 0, 60, 100); // channel 1
    assert_eq!(input.pass(drum), Some(MidiEvent::note_on(3, 0, 36, 100)), "moved to channel 1");
    assert_eq!(input.pass(piano), None, "channel 1 isn't let through");

    let clock = MidiEvent {
        offset: 0,
        bytes: [0xf8, 0, 0],
        turn: None,
    };
    let start = MidiEvent {
        offset: 0,
        bytes: [0xfa, 0, 0],
        turn: None,
    };
    let sensing = MidiEvent {
        offset: 0,
        bytes: [0xfe, 0, 0],
        turn: None,
    };
    assert_eq!((input.pass(clock), input.pass(start)), (None, None));
    assert_eq!(input.pass(sensing), Some(sensing));
    input.clock = true;
    input.transport = true;
    assert_eq!((input.pass(clock), input.pass(start)), (Some(clock), Some(start)));
    input.enabled = false;
    assert_eq!(input.pass(drum), None, "an input that's off lets nothing through");
}

#[test]
fn every_channel_message_is_moved_to_the_mapped_channel() {
    let input = InputSettings {
        enabled: true,
        map_to: Some(16),
        ..InputSettings::default()
    };
    for status in 0x80..=0xef_u8 {
        let passed = input
            .pass(MidiEvent {
                offset: 0,
                bytes: [status, 1, 2],
                turn: None,
            })
            .unwrap();
        assert_eq!(passed.bytes, [(status & 0xf0) | 0x0f, 1, 2]);
    }
}

#[test]
fn a_message_is_sent_only_to_a_plugged_in_output_that_is_on() {
    let out = synth().id;
    let state = plugged();
    assert_eq!(
        state.check_send(&out, &[0x90, 60, 100]),
        Err(MidiDeviceError::Disabled { port: out.clone() })
    );
    let state = state
        .apply(&MidiDeviceAction::EnableOutput {
            port: out.clone(),
            enabled: true,
        })
        .unwrap();
    assert_eq!(state.check_send(&out, &[0x90, 60, 100]), Ok(()));
    assert!(matches!(
        state.check_send(&out, &[60, 100]),
        Err(MidiDeviceError::NotAMessage { .. })
    ));
    assert!(matches!(state.check_send(&out, &[]), Err(MidiDeviceError::NotAMessage { .. })));
    assert!(matches!(
        state.check_send(&keys().id, &[0x90]),
        Err(MidiDeviceError::WrongDirection { .. })
    ));
    assert!(matches!(
        state.check_send(&"gone".into(), &[0x90]),
        Err(MidiDeviceError::NoSuchPort { .. })
    ));
}

#[test]
fn the_state_reads_back_as_itself() {
    let state = on(&keys());
    let json = serde_json::to_string(&state).unwrap();
    assert_eq!(serde_json::from_str::<MidiState>(&json).unwrap(), state);
}

#[test]
fn a_virtual_note_is_checked_and_changes_no_setting() {
    let state = plugged();
    let note = |note: u8, velocity: u8, channel: u8, on: bool| {
        state.apply(&MidiDeviceAction::VirtualNote {
            note,
            velocity,
            channel,
            on,
        })
    };
    assert_eq!(note(60, 100, 1, true), Ok(state.clone()), "a note plays and the settings stay");
    assert_eq!(note(60, 0, 16, false), Ok(state.clone()), "a note off may have no velocity");
    assert_eq!(note(60, 100, 17, true), Err(MidiDeviceError::BadChannel { channel: 17 }));
    assert_eq!(note(128, 100, 1, true), Err(MidiDeviceError::BadNote { value: 128 }));
    assert_eq!(note(60, 128, 1, true), Err(MidiDeviceError::BadNote { value: 128 }));
    assert_eq!(
        note(60, 0, 1, true),
        Err(MidiDeviceError::BadNote { value: 0 }),
        "a note on with no velocity is a note off: say off"
    );
    assert_eq!(note_message(60, 100, 1, true), [0x90, 60, 100]);
    assert_eq!(note_message(60, 64, 10, false), [0x89, 60, 64]);
}

#[test]
fn a_virtual_controller_and_bend_are_checked_and_change_no_setting() {
    let state = plugged();
    let control = |controller: u8, value: u8, channel: u8| MidiDeviceAction::VirtualControl {
        controller,
        value,
        channel,
    };
    let bend = |value: i16| MidiDeviceAction::VirtualBend { value, channel: 2 };
    assert_eq!(state.apply(&control(64, 127, 1)), Ok(state.clone()));
    assert_eq!(state.apply(&bend(-8192)), Ok(state.clone()));
    assert_eq!(state.apply(&control(64, 127, 0)), Err(MidiDeviceError::BadChannel { channel: 0 }));
    assert_eq!(state.apply(&control(128, 0, 1)), Err(MidiDeviceError::BadControl { value: 128 }));
    assert_eq!(state.apply(&control(64, 200, 1)), Err(MidiDeviceError::BadControl { value: 200 }));
    assert_eq!(state.apply(&bend(8192)), Err(MidiDeviceError::BadBend { value: 8192 }));

    assert_eq!(control(64, 127, 3).played(), Some([0xb2, 64, 127]));
    assert_eq!(bend(0).played(), Some([0xe1, 0, 64]), "the middle");
    assert_eq!(bend(8191).played(), Some([0xe1, 127, 127]));
    assert_eq!(bend(-8192).played(), Some([0xe1, 0, 0]));
    let off = MidiDeviceAction::EnableInput {
        port: VIRTUAL_KEYBOARD.into(),
        enabled: false,
    };
    assert_eq!(off.played(), None, "a setting plays nothing");
}

#[test]
fn a_virtual_note_reads_with_its_defaults() {
    let read: MidiDeviceAction = serde_json::from_str(r#"{"action": "virtual_note", "note": 60, "on": true}"#).unwrap();
    assert_eq!(
        read,
        MidiDeviceAction::VirtualNote {
            note: 60,
            velocity: 100,
            channel: 1,
            on: true
        }
    );
}

#[test]
fn devices_are_numbered_without_the_virtual_keyboard() {
    let state = MidiState::default()
        .plugged(PortInfo::virtual_keyboard())
        .plugged(keys())
        .plugged(synth())
        .plugged(PortInfo::input("hw:3,0", "Launchpad"));
    let named = |n| state.device(Direction::Input, n).map(|port| port.name.clone());
    assert_eq!(
        named(0).as_deref(),
        Some("Keystation 61 MIDI 1"),
        "the keyboard listed first isn't device 0"
    );
    assert_eq!(named(1).as_deref(), Some("Launchpad"));
    assert_eq!(named(2), None);
    assert_eq!(state.device(Direction::Output, 0).map(|port| port.id.0.as_str()), Some("hw:2,0"));
    assert!(
        state
            .port(&PortId(VIRTUAL_KEYBOARD.into()))
            .is_some_and(PortInfo::is_virtual_keyboard)
    );
}
