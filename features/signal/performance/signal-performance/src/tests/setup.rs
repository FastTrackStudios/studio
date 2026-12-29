//! The setup's rules: latency, MIDI presses, the file.

extern crate std;
use std::prelude::rust_2024::*;
use std::vec;

use crate::setup::{RigSetup, Setup, interfaces, owners_default};

#[test]
fn latency_is_two_buffers_plus_the_converters() {
    let rig = RigSetup {
        rate: 48_000,
        buffer: 128,
        ..RigSetup::default()
    };
    assert!((rig.latency_ms(1.5) - (2.0 * 128.0 * 1000.0 / 48_000.0 + 1.5)).abs() < 1e-9);
    let device_rate = RigSetup {
        rate: 0,
        buffer: 480,
        ..RigSetup::default()
    };
    assert!((device_rate.latency_ms(0.0) - 20.0).abs() < 1e-9);
}

#[test]
fn a_control_change_presses_at_64_and_above_unless_any_value_presses() {
    use crate::setup::{Binding, Controller, Trigger};
    let at_64 = Controller {
        port: String::new(),
        channel: 0,
        bindings: vec![Binding {
            trigger: Trigger::ControlChange { cc: 20, any: false },
            switch: 0,
            hold: false,
        }],
    };
    assert_eq!(at_64.pressed(0, &[0xB0, 20, 64]), Some((0, false)));
    assert_eq!(at_64.pressed(0, &[0xB0, 20, 63]), None);
    // The Graviton: one message a press, its value alternating.
    let graviton = owners_default().controller.unwrap();
    assert_eq!(graviton.pressed(0, &[0xB0, 101, 127]), Some((0, false)));
    assert_eq!(graviton.pressed(0, &[0xB0, 101, 0]), Some((0, false)));
    assert_eq!(graviton.pressed(0, &[0xB0, 105, 64]), Some((4, false)));
    assert_eq!(graviton.pressed(0, &[0xB0, 7, 127]), None);
    assert_eq!(graviton.pressed(0, &[0xB0, 101]), None);
}

#[test]
fn the_gravitons_ten_messages_are_both_rows() {
    let graviton = owners_default().controller.unwrap();
    assert_eq!(graviton.pressed(0, &[0xB0, 106, 0]), Some((0, true)), "boost");
    assert_eq!(graviton.pressed(0, &[0xB0, 107, 127]), Some((1, true)), "tuner");
    assert_eq!(graviton.pressed(0, &[0xB0, 110, 127]), Some((4, true)), "tap tempo");
    assert_eq!(graviton.pressed(0, &[0xB0, 111, 127]), None);
}

#[test]
fn a_note_on_presses_and_velocity_zero_does_not() {
    let mut controller = owners_default().controller.unwrap();
    controller.bindings[2].trigger = crate::setup::Trigger::Note { note: 60 };
    controller.bindings[2].hold = true;
    assert_eq!(controller.pressed(0, &[0x90, 60, 100]), Some((2, true)));
    assert_eq!(controller.pressed(0, &[0x90, 60, 0]), None);
    assert_eq!(controller.pressed(0, &[0x80, 60, 100]), None);
}

#[test]
fn the_channel_filters_and_zero_is_omni() {
    let graviton = owners_default().controller.unwrap();
    assert_eq!(graviton.pressed(1, &[0xB0, 102, 127]), Some((1, false)));
    assert_eq!(graviton.pressed(2, &[0xB0, 102, 127]), None);
    assert_eq!(graviton.pressed(16, &[0xBF, 102, 127]), Some((1, false)));
    assert_eq!(graviton.pressed(0, &[0xB9, 102, 127]), Some((1, false)));
}

#[test]
fn the_owners_interfaces_are_known() {
    let known = interfaces();
    for rig in owners_default().rigs {
        let interface = known.iter().find(|i| i.name.contains(&rig.device)).unwrap();
        assert!(usize::from(rig.input_channel) < interface.inputs.len());
    }
}

fn on(devices: &[&str]) -> Setup {
    let rig = |device: &&str| RigSetup {
        device: (*device).into(),
        input_channel: 3,
        ..RigSetup::default()
    };
    Setup {
        rigs: devices.iter().map(rig).collect(),
        ..Setup::default()
    }
}

/// An interface's name is the one a rig names when it has it in it.
fn is(name: &str, part: &str) -> bool {
    name.contains(part)
}

#[test]
fn the_rig_chosen_is_played_through_when_its_there_else_one_that_is() {
    let mut setup = on(&["Stage Box", "Desk"]);
    let plugged_in = |names: &[&str]| names.iter().map(|&name| name.into()).collect::<Vec<_>>();
    let chosen = |setup: &Setup, names: &[&str]| setup.chosen(&plugged_in(names), is).map(|rig| rig.device.clone());
    assert_eq!(chosen(&setup, &["Desk 2", "Stage Box 8"]).as_deref(), Some("Stage Box"));
    assert_eq!(chosen(&setup, &["Desk 2"]).as_deref(), Some("Desk"));
    assert_eq!(
        chosen(&setup, &["Speakers"]).as_deref(),
        Some("Stage Box"),
        "said as the one that's missing"
    );
    setup.rig_index = 1;
    assert_eq!(chosen(&setup, &["Desk 2", "Stage Box 8"]).as_deref(), Some("Desk"));
    assert_eq!(chosen(&Setup::default(), &["Desk"]), None);
}

#[test]
fn an_interface_chosen_is_its_own_rig_again_or_a_new_one() {
    let mut setup = on(&["", "Stage Box", "Desk"]);
    setup.play_through("Desk 2", is);
    assert_eq!((setup.rig_index, setup.rigs.len()), (2, 3), "as it was set, its input too");
    setup.play_through("Speakers", is);
    assert_eq!((setup.rig_index, setup.rigs.len()), (3, 4));
    assert_eq!((setup.rigs[3].device.as_str(), setup.rigs[3].input_channel), ("Speakers", 0));
    assert_eq!(setup.rigs[..3], on(&["", "Stage Box", "Desk"]).rigs, "the others stay");
    let before = setup.clone();
    setup.play_through("Speakers", is);
    assert_eq!(setup, before);
}
