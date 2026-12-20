//! A plug-in's sidechain: the graph's `key` reaches its second input, and
//! its main input still takes `in` (`test-plugins`' Sidechain: out is in
//! plus 10 times the key).

use std::path::PathBuf;

use ::audio::Audio;
use clap_host::{ClapHost, Setup};
use plugin_host::{Format, InstanceAction, PluginHost, PluginId};
use processor::{Direction, Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 64;
const FORMAT: Buffers = Buffers {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

#[test]
fn the_key_goes_into_the_sidechain_and_the_sound_into_the_main_input() {
    let host = ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().keyed.clone()],
        helper: Some(PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
    });
    let plugin = PluginId::new(Format::Clap, test_plugins::SIDECHAIN);
    let instance = host.instantiate(plugin).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = host.sound(instance).unwrap();
    let inputs: Vec<&str> = sound
        .ports()
        .iter()
        .filter(|port| port.direction == Direction::Input)
        .map(|port| port.name)
        .collect();
    assert_eq!(inputs, [plugin_audio::SOUND_IN, plugin_audio::KEY, plugin_audio::TIMELINE]);

    let mut rig = Rig::new(&sound, &FORMAT);
    let mut left = |key: f32| {
        rig.clear_inputs(BLOCK);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
        rig.input::<Audio>(1).unwrap().channel_mut(0).fill(key);
        rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
        rig.output::<Audio>(0).unwrap().channel(0)[BLOCK as usize - 1]
    };
    assert_eq!(left(0.25), 3.0, "0.5 in, and 10 times 0.25 of key");
    assert_eq!(left(0.0), 0.5, "no key: the sound alone");
}
