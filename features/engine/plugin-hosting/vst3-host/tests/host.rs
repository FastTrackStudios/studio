//! The VST3 host against the VST3 test plug-in built in this workspace:
//! finding it, the plug-in host's promises (its editor as a view kept for
//! a window, and reloading a rebuilt bundle), and its parameters, latency,
//! tail and state.

use parameters::ParameterId;
use plugin_host::{Format, InstanceAction, Latency, Lifecycle, PluginError, PluginHost, PluginId, Tail};
use vst3_host::{Setup, Vst3Host};

fn host_with(editors: bool) -> Vst3Host {
    Vst3Host::new(Setup {
        folders: vec![test_plugins::vst3().folder.clone()],
        editors,
        find: None,
    })
}

fn host() -> Vst3Host {
    host_with(true)
}

fn gain_delay() -> PluginId {
    PluginId::new(Format::Vst3, test_plugins::VST3_GAIN_DELAY)
}

mod promises {
    use super::*;

    plugin_host_conformance::suite!(host, gain_delay());
}

#[test]
fn a_scan_finds_the_gain_delay_with_its_buses() {
    let report = host().scan(vec![Format::Vst3]);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let found = report.found.iter().find(|plugin| plugin.id == gain_delay()).expect("found");
    assert_eq!(found.name, "FTS Test VST3 Gain Delay");
    assert_eq!(found.vendor, "FastTrackStudio");
    assert!(!found.instrument);
    assert_eq!((found.ports.audio_in.len(), found.ports.audio_out.len()), (1, 1));
    assert_eq!(found.ports.audio_in[0].channels, 2);
    assert!(found.ports.audio_in[0].main);
}

#[test]
fn its_parameters_text_latency_and_tail_are_the_plugins() {
    let host = host();
    let instance = host.instantiate(gain_delay()).unwrap();
    let parameters = host.parameters(instance).unwrap();
    let names: Vec<&str> = parameters.iter().map(|parameter| parameter.name.as_str()).collect();
    assert_eq!(names, ["Gain", "Probe"]);
    assert_eq!(parameters[1].steps, parameters::Steps::Count(2), "a switch");
    let gain = ParameterId::Number(0);
    let minus_twelve = host.text_value(instance, gain.clone(), "-12 dB".into()).unwrap();
    assert_eq!(host.value_text(instance, gain.clone(), minus_twelve).unwrap(), "-12.0 dB");
    assert!(matches!(host.text_value(instance, gain, "loud".into()), Err(PluginError::UnreadableValue { .. })));
    let described = host.instance(instance).unwrap();
    assert_eq!((described.latency, described.tail), (Latency(test_plugins::sound::DELAY), Tail::Frames(test_plugins::sound::DELAY)));
    host.execute(InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: 256,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    assert!(matches!(host.instance(instance).unwrap().lifecycle, Lifecycle::Processing { rate: 48_000, max_frames: 256 }));
    host.release(instance).unwrap();
    assert!(host.instance(instance).is_err());
}

#[test]
fn with_editors_off_there_is_none() {
    let host = host_with(false);
    let instance = host.instantiate(gain_delay()).unwrap();
    assert_eq!(host.open_editor(instance), Err(PluginError::NoEditor));
}
