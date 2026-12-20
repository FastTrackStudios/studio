//! The JSFX host: what every plug-in host promises (`plugin-host-conformance`,
//! but for an editor, which a JSFX hasn't here), its sound in the graph,
//! and a project's state loaded before it starts and saved back as it came.

use std::path::PathBuf;

use audio::Audio;
use parameters::ParameterId;
use plugin_audio::PluginSound;
use plugin_host::{Format, InstanceAction, InstanceId, PluginHost, PluginId, State};
use processor::{Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

use crate::{JsfxHost, folders};

const RATE: u32 = 48_000;
const BLOCK: u32 = 64;

fn host() -> JsfxHost {
    JsfxHost::new(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")])
}

fn js(id: &str) -> PluginId {
    PluginId::new(Format::Js, id)
}

mod conformance {
    use super::*;

    #[test]
    fn it_finds_and_describes_what_it_has() {
        plugin_host_conformance::it_finds_and_describes_what_it_has(host, js("gain"));
    }

    #[test]
    fn it_runs_an_instance_by_the_lifecycle_rule() {
        plugin_host_conformance::it_runs_an_instance_by_the_lifecycle_rule(host, js("gain"));
    }

    #[test]
    fn it_reports_only_changes_the_plugin_made() {
        plugin_host_conformance::it_reports_only_changes_the_plugin_made(host, js("gain"));
    }

    #[test]
    fn it_keeps_its_parameters() {
        plugin_host_conformance::it_keeps_its_parameters(host, js("gain"));
    }

    #[test]
    fn it_loads_what_it_saved() {
        plugin_host_conformance::it_loads_what_it_saved(host, js("gain"));
        plugin_host_conformance::it_loads_what_it_saved(host, js("counter"));
    }

    #[test]
    fn it_keeps_a_blocked_plugin_out() {
        plugin_host_conformance::it_keeps_a_blocked_plugin_out(host, js("gain"));
    }
}

/// Activated, processing, and its sound made, as the engine makes a slot's.
fn sounding(host: &JsfxHost, instance: InstanceId) -> Box<dyn Processor> {
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    host.sound(instance, RATE as f32).unwrap()
}

/// A block of `left` and `right` through `sound`: its output pair's last frame.
fn block(sound: &mut dyn Processor, rig: &mut Rig, n: u64, left: f32, right: f32) -> (f32, f32) {
    rig.clear_inputs(BLOCK);
    let input = rig.input::<Audio>(0).unwrap();
    input.channel_mut(0).fill(left);
    input.channel_mut(1).fill(right);
    rig.run(sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
    let out = rig.output::<Audio>(0).unwrap();
    (out.channel(0)[BLOCK as usize - 1], out.channel(1)[BLOCK as usize - 1])
}

fn rig(sound: &dyn Processor) -> Rig {
    Rig::new(
        sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 64,
        },
    )
}

/// Its sound in the graph plays its code: the gain's slider set through
/// the host (−6 dB) is heard from the first block, automation (back to
/// 0 dB) from the block it falls in, each side of the pair the same.
#[test]
fn its_sound_plays_its_sliders_as_set_and_as_automated() {
    let host = host();
    let instance = host.instantiate(js("gain")).unwrap();
    let gain = host.parameters(instance).unwrap().remove(0);
    assert_eq!((gain.id.clone(), gain.name.as_str()), (ParameterId::Number(0), "Gain (dB)"));
    host.set_value(instance, gain.id.clone(), gain.normalize(-6.0)).unwrap();
    let mut sound = sounding(&host, instance);
    let mut rig = rig(&*sound);
    let factor = 10f64.powf(-6.0 / 20.0);
    let expected = |x: f32| ((f64::from(x) + 1e-16) * factor) as f32;
    assert_eq!(block(&mut *sound, &mut rig, 0, 0.5, -0.25), (expected(0.5), expected(-0.25)));
    sound.automate(u64::from(BLOCK), 0, gain.normalize(0.0).get());
    assert_eq!(block(&mut *sound, &mut rig, 1, 0.5, -0.25), (0.5, -0.25));
}

/// A state loaded before it starts (as the engine loads a slot's) is the
/// one it plays once started: its `@serialize` data read after its
/// `@init`, which leaves it alone, as REAPER opens a project.
#[test]
fn a_state_loaded_before_it_starts_is_what_it_plays() {
    let host = host();
    let instance = host.instantiate(js("kept")).unwrap();
    let state = crate::JsfxState {
        sliders: Vec::new(),
        data: 0.25f32.to_le_bytes().to_vec(),
    };
    host.load_state(instance, State(state.to_bytes())).unwrap();
    let mut sound = sounding(&host, instance);
    let mut rig = rig(&*sound);
    assert_eq!(block(&mut *sound, &mut rig, 0, 0.0, 0.0).0, 0.25);
    assert_eq!(
        host.save_state(instance).unwrap(),
        State(state.to_bytes()),
        "saved as it was loaded"
    );
}

/// REAPER's own `dynamics/general_dynamics`, from REAPER's Effects folder
/// (skipped where it isn't): the state REAPER 7 saved of it (its slider
/// line and its `@serialize` data, `tests/fixtures/general_dynamics.state`)
/// loaded before it starts and saved again once it has started is the
/// bytes REAPER wrote, every one.
#[test]
fn reapers_own_state_of_a_reaper_jsfx_saves_back_as_reaper_wrote_it() {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let folders = folders::standard(&|_| None, home.as_deref(), appdata.as_deref());
    if folders::find(&folders, "dynamics/general_dynamics").is_none() {
        return;
    }
    let reapers = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/general_dynamics.state")).unwrap();
    let host = JsfxHost::new(folders);
    let instance = host.instantiate(js("dynamics/general_dynamics")).unwrap();
    host.load_state(instance, State(reapers.clone())).unwrap();
    let _sound = sounding(&host, instance);
    let saved = host.save_state(instance).unwrap().0;
    let line = |bytes: &[u8]| String::from_utf8_lossy(&bytes[..bytes.iter().position(|b| *b == 0).unwrap()]).into_owned();
    assert_eq!(line(&saved), line(&reapers), "the slider line");
    assert_eq!(saved.len(), reapers.len());
    assert!(saved == reapers, "the @serialize data, byte for byte");
}

/// What it's found by: a project's id is its path under an `Effects`
/// folder, with or without `.jsfx`; a scan lists every JSFX there and
/// nothing else; an id that climbs out of the folder finds nothing.
#[test]
fn a_jsfx_is_found_by_its_path_under_an_effects_folder() {
    let host = host();
    for id in ["gain", "counter", "midi", "kept"] {
        assert!(host.describe(js(id)).is_ok(), "{id}");
    }
    let found: Vec<String> = host.scan(vec![Format::Js]).found.into_iter().map(|plugin| plugin.id.id).collect();
    assert_eq!(found, ["counter", "gain", "kept", "midi"]);
    assert!(host.describe(js("../fixtures/gain")).is_err());
    let described = host.describe(js("gain")).unwrap();
    assert_eq!(
        (described.name.as_str(), described.ports.main_input(), described.ports.key_input()),
        ("Test Gain", Some(0), None)
    );
}
