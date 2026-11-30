//! What every [`MidiDevice`] promises. Each implementation runs these with
//! `midi_device_conformance::suite!(<make one>, <plug a port in>, <unplug
//! it>)` in a test: a fake plugs by hand, a real backend with a loopback or
//! virtual port. One that can't run in a test still names the suite, with
//! `ignore = "why",` first, so the skip is visible.

use midi_device::{Direction, MidiDevice, MidiDeviceAction, MidiDeviceError, PortId, PortInfo};

fn input() -> PortInfo {
    PortInfo::input("conformance:in", "Conformance In")
}

fn output() -> PortInfo {
    PortInfo::output("conformance:out", "Conformance Out")
}

/// A port plugged in is listed; unplugged it isn't, and its settings wait
/// for it to come back.
pub fn it_follows_ports_coming_and_going<D: MidiDevice>(new: impl Fn() -> D, plug: impl Fn(&D, PortInfo), unplug: impl Fn(&D, &PortId)) {
    let device = new();
    plug(&device, input());
    assert_eq!(device.state().port(&input().id), Some(&input()));
    device
        .execute(MidiDeviceAction::EnableInput {
            port: input().id,
            enabled: true,
        })
        .expect("an input can be turned on");
    unplug(&device, &input().id);
    assert_eq!(device.state().port(&input().id), None);
    assert!(device.state().input(&input().id).enabled, "settings kept while unplugged");
    plug(&device, input());
    assert!(device.state().input(&input().id).enabled, "and found again");
}

/// Settings change by the contract's rule, and a refusal changes nothing.
pub fn it_changes_settings_by_the_rule<D: MidiDevice>(new: impl Fn() -> D, plug: impl Fn(&D, PortInfo), _: impl Fn(&D, &PortId)) {
    let device = new();
    plug(&device, input());
    plug(&device, output());
    for action in [
        MidiDeviceAction::MapInputChannel {
            port: input().id,
            to: Some(10),
        },
        MidiDeviceAction::SetOutputSync {
            port: output().id,
            clock: true,
            transport: true,
        },
    ] {
        let expected = device.state().apply(&action).expect("a good action");
        device.execute(action).expect("taken");
        assert_eq!(device.state(), expected);
    }
    let before = device.state();
    assert_eq!(
        device.execute(MidiDeviceAction::MapInputChannel {
            port: input().id,
            to: Some(0)
        }),
        Err(MidiDeviceError::BadChannel { channel: 0 })
    );
    assert_eq!(
        device.execute(MidiDeviceAction::EnableOutput {
            port: input().id,
            enabled: true
        }),
        Err(MidiDeviceError::WrongDirection {
            port: input().id,
            direction: Direction::Input
        })
    );
    assert_eq!(device.state(), before, "a refusal changes nothing");
}

/// A message goes only to an output that's plugged in and on.
pub fn it_sends_only_to_an_output_that_is_on<D: MidiDevice>(new: impl Fn() -> D, plug: impl Fn(&D, PortInfo), _: impl Fn(&D, &PortId)) {
    let device = new();
    plug(&device, input());
    plug(&device, output());
    let note = vec![0x90, 60, 100];
    assert_eq!(
        device.send(output().id, note.clone()),
        Err(MidiDeviceError::Disabled { port: output().id })
    );
    device
        .execute(MidiDeviceAction::EnableOutput {
            port: output().id,
            enabled: true,
        })
        .unwrap();
    assert_eq!(device.send(output().id, note.clone()), Ok(()));
    assert!(matches!(device.send(input().id, note.clone()), Err(MidiDeviceError::WrongDirection { .. })));
    assert!(matches!(device.send("gone".into(), note), Err(MidiDeviceError::NoSuchPort { .. })));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`.
#[macro_export]
macro_rules! suite {
    (ignore = $why:literal, $new:expr, $plug:expr, $unplug:expr) => {
        $crate::suite!(@tests #[ignore = $why], $new, $plug, $unplug);
    };
    ($new:expr, $plug:expr, $unplug:expr) => {
        $crate::suite!(@tests, $new, $plug, $unplug);
    };
    (@tests $(#[$attr:meta])?, $new:expr, $plug:expr, $unplug:expr) => {
        /// The MIDI device's promises (`midi-device-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            $(#[$attr])?
            fn it_follows_ports_coming_and_going() {
                $crate::it_follows_ports_coming_and_going($new, $plug, $unplug);
            }

            #[test]
            $(#[$attr])?
            fn it_changes_settings_by_the_rule() {
                $crate::it_changes_settings_by_the_rule($new, $plug, $unplug);
            }

            #[test]
            $(#[$attr])?
            fn it_sends_only_to_an_output_that_is_on() {
                $crate::it_sends_only_to_an_output_that_is_on($new, $plug, $unplug);
            }
        }
    };
}
