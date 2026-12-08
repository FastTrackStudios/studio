//! Device settings in a file: the contract's promises, and the file.

use std::path::Path;

use device_settings::{DeviceAction, DeviceSettings, DeviceSettingsStore};
use device_settings_file::{SettingsFile, aside, text};
use render_ahead::RenderAheadAction;
use transport::{StopBehaviour, TransportPreferenceAction};

/// A store in a folder that lives as long as the test.
fn in_a_folder(is_action: fn(&str) -> bool) -> SettingsFile {
    let dir: &'static Path = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
    SettingsFile::open(Some(&dir.join("studio/device.styx")), is_action)
}

device_settings_conformance::suite!(in_a_folder);

mod in_memory {
    device_settings_conformance::suite!(device_settings_file::SettingsFile::in_memory);
}

fn stay() -> DeviceAction {
    DeviceAction::Transport(TransportPreferenceAction::SetStopBehaviour {
        behaviour: StopBehaviour::Stay,
    })
}

#[test]
fn a_change_is_a_readable_file_that_reads_back_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let store = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    store.change(stay()).unwrap();
    store
        .change(DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
            on: None,
            depth_ms: Some(400),
            block_frames: None,
        }))
        .unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, text(&store.settings()));
    assert!(written.starts_with("version 1\nkey_bindings "), "{written}");
    assert!(written.contains("depth_ms 400"), "{written}");
    let again = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert_eq!(again.settings(), store.settings());
    assert_eq!(again.trouble(), None);
}

#[test]
fn a_group_that_doesn_t_read_is_its_default_and_the_file_is_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let mut good = DeviceSettings::default();
    good.render_ahead.depth_ms = 900;
    let hand_edited = text(&good).replace(r#"transport {stop "return"}"#, r#"transport {stop "sometimes"}"#);
    assert_ne!(hand_edited, text(&good), "the test edits the transport group: {}", text(&good));
    std::fs::write(&path, &hand_edited).unwrap();
    let store = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert_eq!(store.settings(), good, "the other groups read");
    let trouble = store.trouble().expect("said");
    assert!(
        trouble.contains("`transport`") && trouble.contains("device.styx.unread"),
        "{trouble}"
    );
    store.change(stay()).unwrap();
    assert_eq!(std::fs::read_to_string(aside(&path)).unwrap(), hand_edited, "the hand edit is kept");
    assert_eq!(store.trouble(), None);
    assert_eq!(
        SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION).settings(),
        store.settings()
    );
}

#[test]
fn a_file_of_another_version_is_left_alone_until_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    std::fs::write(&path, "version 9\noutput {sample_rate 96000}\n").unwrap();
    let store = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert_eq!(store.settings(), DeviceSettings::default());
    assert!(store.trouble().unwrap().contains("version 1"));
}
