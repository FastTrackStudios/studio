//! A VST3's MIDI controllers, aftertouch and pitch bend reach it as the
//! parameter changes its `IMidiMapping` maps them to, on their frames, as
//! REAPER sends them (the VST3 SDK's way; a VST3 hears no controller as an
//! event). Surge XT's sustain pedal and pitch bend, where it's installed.

use std::path::PathBuf;

use plugin_host::{Format, PluginHost};

use crate::{Setup, Vst3Host, audio::MidiMapping};

#[test]
fn a_mapped_controller_is_a_change_of_its_parameter() {
    let mut map = MidiMapping::default();
    assert_eq!(map.change([0xb0, 64, 127]), None, "it maps none");
    map.set(0, 64, 7);
    map.set(2, 129, 9);
    map.set(0, 128, 11);
    assert_eq!(map.change([0xb0, 64, 127]), Some((7, 1.0)), "the sustain pedal down");
    assert_eq!(map.change([0xb1, 64, 127]), None, "another channel's");
    assert_eq!(
        map.change([0xe2, 0x00, 0x40]),
        Some((9, 8192.0 / 16_383.0)),
        "pitch bend in the middle"
    );
    assert_eq!(map.change([0xe2, 0x7f, 0x7f]), Some((9, 1.0)));
    assert_eq!(map.change([0xd0, 127, 0]), Some((11, 1.0)), "channel aftertouch");
    assert_eq!(map.change([0x90, 60, 100]), None, "a note is an event");
}

#[test]
#[cfg(target_os = "macos")]
fn surge_xt_maps_its_sustain_pedal_and_pitch_bend() {
    let bundle = PathBuf::from("/Library/Audio/Plug-Ins/VST3/Surge XT.vst3");
    if !bundle.exists() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("vst3-host-midi-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let link = folder.join("Surge XT.vst3");
    if !link.exists() {
        std::os::unix::fs::symlink(&bundle, &link).unwrap();
    }
    let host = Vst3Host::new(Setup {
        folders: vec![folder.clone()],
        editors: false,
        windows: None,
        find: None,
        main_loop: None,
        offline: true,
    });
    let found = host.scan(vec![Format::Vst3]).found;
    let surge = found
        .iter()
        .find(|plugin| plugin.name == "Surge XT")
        .unwrap_or_else(|| panic!("Surge XT among {found:?}"));
    let instance = host.instantiate(surge.id.clone()).unwrap();
    let map = host.with_instance(instance, |hosted| Ok(hosted.made.midi_mapping())).unwrap();
    assert!(map.change([0xb0, 64, 127]).is_some(), "its sustain pedal");
    assert!(map.change([0xe0, 0, 0x40]).is_some(), "its pitch bend");
}
