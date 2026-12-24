//! A plug-in with port layouts (`audio-ports-config`) runs with the one a
//! wide chain asks for, as REAPER runs one on a wide track: FabFilter's
//! Pro-Q 4 as quad on four channels, where it's installed and licensed
//! (skipped where it isn't, or answers with silence). Flat, it passes its
//! main's channels 3 and 4 through its `main2`.

use std::path::PathBuf;

use ::audio::Audio;
use clap_host::{ClapHost, Setup};
use plugin_host::{Format, InstanceAction, PluginHost, PluginId};
use processor::{Direction, Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

const FOLDER: &str = "/Library/Audio/Plug-Ins/CLAP";
const PRO_Q_4: &str = "com.FabFilter.Pro-Q.4";

#[test]
fn a_plug_in_runs_with_the_layout_its_chain_asks_for() {
    if !PathBuf::from(FOLDER).join("FabFilter Pro-Q 4.clap").exists() {
        return;
    }
    let host = ClapHost::new(Setup {
        folders: vec![PathBuf::from(FOLDER)],
        helper: Some(PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: true,
    });
    let instance = host.instantiate(PluginId::new(Format::Clap, PRO_Q_4)).unwrap();
    let ports = host.set_main_channels(instance, 4).unwrap();
    let main = ports.audio_in.iter().find(|port| port.main).unwrap();
    assert_eq!(main.channels, 4, "{ports:?}");
    host.execute(InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: 256,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = host.sound(instance).unwrap();
    let named = |direction: Direction, name: &str| {
        sound
            .ports()
            .iter()
            .filter(|p| p.direction == direction)
            .position(|p| p.name == name)
    };
    let (main_in, pair_in) = (
        named(Direction::Input, "in").unwrap(),
        named(Direction::Input, "main2").expect("channels 3 and 4 in"),
    );
    let pair_out = named(Direction::Output, "main2").expect("channels 3 and 4 out");
    let main_out = named(Direction::Output, "out").expect("channels 1 and 2 out");
    let mut main_heard = 0.0f32;
    let mut rig = Rig::new(
        &sound,
        &Buffers {
            max_frames: 256,
            channels: 2,
            events: 64,
        },
    );
    let mut heard = 0.0f32;
    for n in 0..40u64 {
        rig.clear_inputs(256);
        rig.input::<Audio>(main_in).unwrap().channel_mut(0).fill(0.1);
        for side in 0..2 {
            rig.input::<Audio>(pair_in).unwrap().channel_mut(side).fill(0.25);
        }
        rig.run(&mut sound, &Block::new(n * 256, 256, SampleRate::constant(48_000)));
        main_heard = rig.output::<Audio>(main_out).unwrap().channel(0)[255];
        heard = rig.output::<Audio>(pair_out).unwrap().channel(1)[255];
    }
    // A flat Pro-Q 4 passes channel 1 as it came (0.1): silence there too
    // is a Pro-Q 4 with no licence on this computer, which mutes itself.
    if main_heard == 0.0 {
        eprintln!("skipped: Pro-Q 4 puts out only silence here (no licence on this computer?)");
        return;
    }
    assert!((heard - 0.25).abs() < 1e-3, "channel 4 through a flat Pro-Q 4: {heard}");
}
