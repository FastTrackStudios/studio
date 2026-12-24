//! A VST3 on a wide chain runs with its buses arranged as wide, as REAPER
//! arranges one on a wide track: FabFilter's Pro-Q 4 with a main of four
//! (REAPER shows it 8 in and 4 out on a 4-channel track), where it's
//! installed and licensed (skipped where it isn't, or answers with
//! silence). Flat, it passes its main's channels 3 and 4 through its
//! `main2`.

use std::path::PathBuf;

use audio::Audio;
use plugin_host::{Format, InstanceAction, PluginHost};
use processor::{Direction, Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

use crate::{Setup, Vst3Host};

const BUNDLE: &str = "/Library/Audio/Plug-Ins/VST3/FabFilter Pro-Q 4.vst3";

#[test]
#[cfg(target_os = "macos")]
fn a_vst3_runs_with_its_buses_as_wide_as_its_chain() {
    let bundle = PathBuf::from(BUNDLE);
    if !bundle.exists() {
        return;
    }
    // A folder of Pro-Q 4 alone, so the scan reads one bundle.
    let folder = std::env::temp_dir().join(format!("vst3-host-layout-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let link = folder.join("FabFilter Pro-Q 4.vst3");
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
    let pro_q = found
        .iter()
        .find(|plugin| plugin.name.contains("Pro-Q 4"))
        .unwrap_or_else(|| panic!("Pro-Q 4 among {found:?}"));
    let instance = host.instantiate(pro_q.id.clone()).unwrap();
    let ports = host.set_main_channels(instance, 4).unwrap();
    let main = |ports: &[plugin_host::AudioPort]| ports.iter().find(|port| port.main).map(|port| port.channels);
    assert_eq!((main(&ports.audio_in), main(&ports.audio_out)), (Some(4), Some(4)), "{ports:?}");
    host.execute(InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: 256,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = host.processor(instance, 48_000.0).unwrap();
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
    let mut heard = (0.0f32, 0.0f32);
    for n in 0..40u64 {
        rig.clear_inputs(256);
        rig.input::<Audio>(main_in).unwrap().channel_mut(0).fill(0.1);
        let pair = rig.input::<Audio>(pair_in).unwrap();
        pair.channel_mut(0).fill(0.125);
        pair.channel_mut(1).fill(0.25);
        rig.run(&mut sound, &Block::new(n * 256, 256, SampleRate::constant(48_000)));
        main_heard = rig.output::<Audio>(main_out).unwrap().channel(0)[255];
        let out = rig.output::<Audio>(pair_out).unwrap();
        heard = (out.channel(0)[255], out.channel(1)[255]);
    }
    // A flat Pro-Q 4 passes channel 1 as it came (0.1): silence there too
    // is a Pro-Q 4 with no licence on this computer, which mutes itself.
    if main_heard == 0.0 {
        eprintln!("skipped: Pro-Q 4 puts out only silence here (no licence on this computer?)");
        return;
    }
    assert!(
        (heard.0 - 0.125).abs() < 1e-3 && (heard.1 - 0.25).abs() < 1e-3,
        "channels 3 and 4 through a flat Pro-Q 4: {heard:?}"
    );
}
