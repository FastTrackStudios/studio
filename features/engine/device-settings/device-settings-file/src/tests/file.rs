//! Device settings in a file: the contract's promises, and the file.

use std::path::Path;

use crate::{SettingsFile, aside, text};
use device_settings::{DeviceAction, DeviceSettings, DeviceSettingsStore};
use render_ahead::RenderAheadAction;
use transport::{StopBehaviour, TransportPreferenceAction};

/// A store in a folder that lives as long as the test.
fn in_a_folder(is_action: fn(&str) -> bool) -> SettingsFile {
    let dir: &'static Path = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
    SettingsFile::open(Some(&dir.join("studio/device.styx")), is_action)
}

device_settings_conformance::suite!(in_a_folder);

mod in_memory {
    device_settings_conformance::suite!(crate::SettingsFile::in_memory);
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
fn the_look_of_each_effect_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let looks: std::collections::BTreeMap<String, String> = [("de-esser".into(), "someone.de-esser.night".into())].into();
    let store = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    store.change(DeviceAction::EffectLooks(looks.clone())).unwrap();
    let again = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert_eq!(again.settings().effect_looks, looks);
    assert_eq!(again.trouble(), None);
}

#[test]
fn a_group_that_doesn_t_read_is_its_default_and_the_file_is_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let mut good = DeviceSettings::default();
    good.render_ahead.depth_ms = 900;
    let hand_edited = text(&good).replace(r#"stop "return""#, r#"stop "sometimes""#);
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

#[test]
fn two_apps_open_on_one_device_keep_each_other_s_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let open = || SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    let depth = |depth_ms| {
        DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
            on: None,
            depth_ms: Some(depth_ms),
            block_frames: None,
        })
    };
    let (one, other) = (open(), open());
    one.change(stay()).unwrap();
    other.change(depth(400)).unwrap();
    let both = open().settings();
    assert_ne!(other.settings().transport, both.transport, "an open app goes on as it was");
    assert_eq!(both.render_ahead.depth_ms, 400);
    assert_eq!(both.transport, one.settings().transport);

    // A newer app's, twice, each with something this one doesn't know.
    for (n, aside_as) in [(1, "device.styx.unread"), (2, "device.styx.unread-2")] {
        let newer = format!("{}later {{n {n}}}\n", text(&both));
        std::fs::write(&path, &newer).unwrap();
        one.change(depth(500 + n)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join(aside_as)).unwrap(), newer);
    }
    assert_eq!(open().settings().transport, both.transport);
}

#[test]
fn sharing_export_and_display_survive_reopening_and_independent_damage() {
    use device_settings::{Display, Following, PluginFailure};
    let store = in_a_folder(device_settings_conformance::IS_ACTION);
    assert_eq!(store.settings().following, Following::Automatic);
    assert_eq!(store.settings().plugin_failure, PluginFailure::Warn);
    store.change(DeviceAction::Following(Following::Off)).unwrap();
    store.change(DeviceAction::PluginFailure(PluginFailure::Stop)).unwrap();
    store
        .change(DeviceAction::Display(Display {
            meter_hz: 30,
            mixer_master: false,
            pointer_line: true,
            ..Default::default()
        }))
        .unwrap();
    let saved = text(&store.settings());
    assert_eq!(crate::import(&saved).unwrap(), store.settings());
    let bad = saved.replace("meter_hz 30", "meter_hz nope");
    assert!(crate::import(&bad).is_err());
    let path = store.path().unwrap();
    std::fs::write(path, bad).unwrap();
    let again = SettingsFile::open(Some(path), device_settings_conformance::IS_ACTION);
    assert_eq!(again.settings().following, Following::Off);
    assert_eq!(again.settings().plugin_failure, PluginFailure::Stop);
    assert_eq!(again.settings().display, store.settings().display);
    assert!(again.trouble().is_some());
    again.change(stay()).unwrap();
    assert!(aside(path).exists());
}

#[test]
fn a_broken_settings_file_does_not_reopen_a_disabled_listener() {
    let store = in_a_folder(device_settings_conformance::IS_ACTION);
    store.change(DeviceAction::Following(device_settings::Following::Off)).unwrap();
    let path = store.path().unwrap();
    for broken in [&[255u8, 0][..], b"version 1\nfollowing {", b"version 1\n", b""] {
        std::fs::write(path, broken).unwrap();
        let again = SettingsFile::open(Some(path), device_settings_conformance::IS_ACTION);
        assert_eq!(again.settings(), store.settings());
        assert!(again.trouble().is_some());
    }
    assert!(crate::import("version 1").is_err());
}

#[test]
fn a_port_not_present_and_directories_with_spaces_are_kept() {
    let store = in_a_folder(device_settings_conformance::IS_ACTION);
    let mut midi = midi_device::MidiState::default();
    midi.inputs.insert(
        "Keyboard A".into(),
        midi_device::InputSettings {
            enabled: true,
            clock: true,
            ..Default::default()
        },
    );
    midi.ports.push(midi_device::PortInfo::input("Keyboard A", "Keyboard"));
    store.change(DeviceAction::Midi(midi)).unwrap();
    store
        .change(DeviceAction::PluginFolders(vec!["/Volumes/Local Effects".into()]))
        .unwrap();
    store.change(DeviceAction::OpenHome(true)).unwrap();
    let shows = show_recording::ShowRecordingSettings {
        with_show: true,
        inputs: Some(vec![0, 3]),
        prints: vec![show_recording::Print::House, show_recording::Print::Outputs { first: 2, count: 2 }],
    };
    store.change(DeviceAction::ShowRecording(shows)).unwrap();
    let standby = standby::StandbySettings {
        main: "stage-left.local:47711".into(),
        automatic: false,
        quiet_ms: 2_000,
        tone: Some(8),
    };
    store.change(DeviceAction::Standby(standby)).unwrap();
    assert!(!text(&store.settings()).contains("started"), "left out until it's so");
    store.change(DeviceAction::Started(true)).unwrap();
    let loaded = crate::import(&text(&store.settings())).unwrap();
    assert_eq!(loaded, store.settings());
    assert!(loaded.midi.ports.is_empty());
    assert!(loaded.midi.inputs[&midi_device::PortId::from("Keyboard A")].clock);
}

#[test]
fn session_defaults_survive_restart_import_and_a_refused_edit() {
    let store = in_a_folder(|_| true);
    let original = store.settings();
    assert!(!original.recording.pcm24);
    let mut rec = original.recording.clone();
    rec.inputs.insert("Interface 1".into(), "Solo voice".into());
    rec.pcm24 = true;
    rec.low_latency = 1;
    rec.keep_before = 60;
    rec.folder = "/tmp/audio files".into();
    rec.pattern = "Show $track".into();
    store.change(DeviceAction::Recording(rec)).unwrap();
    store
        .change(DeviceAction::Recovery(device_settings::RecoveryDefaults {
            minutes: 5,
            copies: 12,
            undo: 300,
            ..Default::default()
        }))
        .unwrap();
    store
        .change(DeviceAction::Editing(device_settings::EditingDefaults {
            snap: false,
            ripple: 2,
            fade_ms: 2,
            auto_crossfade: false,
            ..Default::default()
        }))
        .unwrap();
    let preset = device_settings::ExportPreset {
        name: "Stems for \"mastering\"".into(),
        source: 2,
        over: 3,
        start: "1.5".into(),
        end: "9".into(),
        ..Default::default()
    };
    assert!(
        !text(&store.settings()).contains("export_presets"),
        "an older version reads it whole"
    );
    store.change(DeviceAction::ExportPresets(vec![preset.clone()])).unwrap();
    let expected = store
        .change(DeviceAction::Export(device_settings::ExportDefaults {
            sample: 0,
            dither: true,
            rate: 44100,
            level: 1,
            ..Default::default()
        }))
        .unwrap();
    let reopened = SettingsFile::open(store.path(), |_| true);
    assert_eq!(reopened.settings(), expected);
    assert_eq!(crate::import(&text(&expected)).unwrap(), expected);
    assert_eq!(expected.export_presets, [preset]);
    let mut twice = expected.clone();
    twice.export_presets.push(twice.export_presets[0].clone());
    assert!(crate::import(&text(&twice)).is_err(), "one preset a name");
    let mut broken = expected.clone();
    broken.recovery.copies = 0;
    assert!(crate::import(&text(&broken)).is_err());
    assert_eq!(reopened.settings(), expected);
}

#[test]
fn guard_starts_on_for_a_new_or_unset_device_and_keeps_a_saved_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let open = || SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert!(open().settings().render_ahead.on);
    std::fs::write(&path, "version 1\n").unwrap();
    let store = open();
    assert_eq!(store.trouble(), None);
    assert!(store.settings().render_ahead.on);
    store
        .change(DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
            on: Some(false),
            depth_ms: None,
            block_frames: None,
        }))
        .unwrap();
    let reopened = open();
    assert_eq!(reopened.trouble(), None);
    assert!(!reopened.settings().render_ahead.on);
    reopened.change(stay()).unwrap();
    assert!(!open().settings().render_ahead.on);
}

#[test]
fn what_the_default_inputs_channels_were_called_stays_with_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("device.styx");
    let mut settings = DeviceSettings::default();
    for (channel, label) in [("default_input 1", "Vocal"), ("Galaxy 32 5", "Bass")] {
        settings.recording.inputs.insert(channel.into(), label.into());
    }
    std::fs::write(&path, text(&settings)).unwrap();
    let store = SettingsFile::open(Some(&path), device_settings_conformance::IS_ACTION);
    assert_eq!(store.trouble(), None);
    let inputs = store.settings().recording.inputs;
    assert_eq!(inputs.get("System default 1").map(String::as_str), Some("Vocal"));
    assert_eq!(inputs.get("Galaxy 32 5").map(String::as_str), Some("Bass"));
    assert_eq!(inputs.len(), 2, "none twice");
}

#[test]
fn monitoring_has_a_round_trip_budget() {
    let store = in_a_folder(|_| true);
    let settings = store.settings();
    assert!(text(&settings).contains("monitor_ms"));
    assert_eq!(settings.recording.monitor_ms, 10);
    for ms in [0, 1, 6, 50, 51] {
        let mut edited = settings.clone();
        edited.recording.monitor_ms = ms;
        let valid = (1..=50).contains(&ms);
        assert_eq!(edited.validate_defaults().is_ok(), valid);
        assert_eq!(crate::import(&text(&edited)).is_ok(), valid);
        if valid {
            store.change(DeviceAction::Recording(edited.recording)).unwrap();
            assert_eq!(SettingsFile::open(store.path(), |_| true).settings().recording.monitor_ms, ms);
        }
    }
}
