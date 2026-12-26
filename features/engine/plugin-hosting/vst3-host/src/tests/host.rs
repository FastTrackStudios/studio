//! The VST3 host against the VST3 test plug-in built in this workspace:
//! finding it, the plug-in host's promises (its editor as a view kept for
//! a window, and reloading a rebuilt bundle), its editor in a window of the
//! host's, and its parameters, latency, tail and state.

use std::sync::Arc;

use crate::{Setup, Vst3Host};
use parameters::ParameterId;
use plugin_host::{EditorWindows, Format, InstanceAction, Latency, Lifecycle, PluginError, PluginHost, PluginId, Tail};
use plugin_host_fake::windows::{FakeWindow, FakeWindows};

fn host_with(editors: bool) -> Vst3Host {
    Vst3Host::new(Setup {
        folders: vec![test_plugins::vst3().folder.clone()],
        editors,
        windows: None,
        find: None,
        main_loop: None,
        offline: false,
    })
}

fn host_with_windows(windows: &Arc<FakeWindows>) -> Vst3Host {
    Vst3Host::new(Setup {
        folders: vec![test_plugins::vst3().folder.clone()],
        editors: true,
        windows: Some(Arc::clone(windows) as Arc<dyn EditorWindows>),
        find: None,
        main_loop: None,
        offline: false,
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
    assert!(matches!(
        host.text_value(instance, gain, "loud".into()),
        Err(PluginError::UnreadableValue { .. })
    ));
    let described = host.instance(instance).unwrap();
    assert_eq!(
        (described.latency, described.tail),
        (Latency(test_plugins::sound::DELAY), Tail::Frames(test_plugins::sound::DELAY))
    );
    host.execute(InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: 256,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    assert!(matches!(
        host.instance(instance).unwrap().lifecycle,
        Lifecycle::Processing {
            rate: 48_000,
            max_frames: 256
        }
    ));
    host.release(instance).unwrap();
    assert!(host.instance(instance).is_err());
}

#[test]
fn an_editor_is_attached_to_a_window_of_its_size_and_closing_it_closes_the_window() {
    let windows = Arc::new(FakeWindows::default());
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain_delay()).unwrap();
    let token = host.open_editor(instance).unwrap();
    assert_eq!(host.open_editor(instance), Ok(token), "opening an open editor is the same editor");
    let window = FakeWindow {
        id: 1000,
        title: gain_delay().to_string(),
        size: (320, 160),
        open: true,
    };
    assert_eq!(windows.windows(), std::slice::from_ref(&window));
    host.close_editor(instance).unwrap();
    assert_eq!(windows.windows(), [FakeWindow { open: false, ..window }]);
    assert_eq!(host.instance(instance).unwrap().editor, None);
}

#[test]
fn a_window_closed_by_hand_lets_go_of_its_editor() {
    let windows = Arc::new(FakeWindows::default());
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain_delay()).unwrap();
    host.open_editor(instance).unwrap();
    windows.close_by_hand(1000);
    // The host's thread tends its editors after each job: one job, then the answer.
    host.plugins();
    assert_eq!(host.instance(instance).unwrap().editor, None);
    assert_eq!(host.close_editor(instance), Err(PluginError::EditorClosed));
    assert_eq!(
        host.changes(instance).unwrap().last(),
        Some(&plugin_host::ParameterChange::State),
        "what was done in it is worth keeping"
    );
    assert_eq!(host.changes(instance), Ok(Vec::new()), "said once");
}

/// A preset or a sample chosen in its window: the plug-in tells no
/// parameter's edit, only that its values changed or that it's dirty.
#[test]
fn a_plug_in_that_says_its_values_changed_is_worth_keeping() {
    use crate::objects::{ComponentHandler, Told};
    use plugin_host::ParameterChange;
    use vst3::{
        ComWrapper,
        Steinberg::Vst::{IComponentHandler, IComponentHandler2, IComponentHandler2Trait as _, IComponentHandlerTrait as _, RestartFlags_},
    };
    let told = Arc::new(Told::default());
    let handler = ComWrapper::new(ComponentHandler(Arc::clone(&told)));
    let said = || std::mem::take(&mut *told.changes.lock().unwrap());
    let first = handler.to_com_ptr::<IComponentHandler>().unwrap();
    let second = first.cast::<IComponentHandler2>().expect("found by asking the first");
    // SAFETY: our own live handler.
    unsafe {
        first.restartComponent(RestartFlags_::kLatencyChanged as i32);
        assert_eq!(said(), [], "a new latency is nothing to keep");
        first.restartComponent(RestartFlags_::kParamValuesChanged as i32);
        first.restartComponent(RestartFlags_::kParamValuesChanged as i32);
        assert_eq!(said(), [ParameterChange::State], "once, however often it's said");
        second.setDirty(0);
        assert_eq!(said(), []);
        second.setDirty(1);
        assert_eq!(said(), [ParameterChange::State]);
        told.while_giving(|| second.setDirty(1));
        assert_eq!(said(), [], "the host's own doing");
    }
}

/// The test plug-in says its values changed as it's given a state, as many
/// do: that's the host's doing, not a person's.
#[test]
fn a_state_the_host_loads_is_no_change_of_the_plug_ins() {
    let host = host();
    let instance = host.instantiate(gain_delay()).unwrap();
    assert_eq!(host.changes(instance), Ok(Vec::new()), "made");
    let state = host.save_state(instance).unwrap();
    host.load_state(instance, state).unwrap();
    assert_eq!(host.changes(instance), Ok(Vec::new()), "given its state");
}

#[test]
fn with_no_window_to_be_had_there_is_no_editor() {
    let windows = Arc::new(FakeWindows::default());
    windows.refuse();
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain_delay()).unwrap();
    assert_eq!(host.open_editor(instance), Err(PluginError::NoEditor));
    assert_eq!(host.instance(instance).unwrap().editor, None);
}

#[test]
fn releasing_an_instance_closes_its_editors_window() {
    let windows = Arc::new(FakeWindows::default());
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain_delay()).unwrap();
    host.open_editor(instance).unwrap();
    host.release(instance).unwrap();
    assert!(!windows.windows()[0].open);
}

#[test]
fn in_a_main_loop_the_host_runs_its_plug_ins_and_editors_there() {
    let main_loop = Arc::new(plugin_host_fake::windows::FakeMainLoop::default());
    let windows = Arc::new(FakeWindows::default());
    let host = Vst3Host::new(Setup {
        folders: vec![test_plugins::vst3().folder.clone()],
        editors: true,
        windows: Some(Arc::clone(&windows) as Arc<dyn EditorWindows>),
        find: None,
        main_loop: Some(Arc::clone(&main_loop) as Arc<dyn plugin_host::MainLoop>),
        offline: false,
    });
    let instance = host.instantiate(gain_delay()).unwrap();
    host.open_editor(instance).unwrap();
    assert_eq!(windows.windows().len(), 1, "its editor in a window, made from the main loop");
    windows.close_by_hand(1000);
    // The loop tends its editors at each step: one job, then the answer.
    host.plugins();
    assert_eq!(host.instance(instance).unwrap().editor, None, "let go of at the next step");
    host.release(instance).unwrap();
    let (hosts, steps) = main_loop.counts();
    assert_eq!(hosts, 1);
    assert!(steps > 0);
    assert_ne!(main_loop.thread(), Some(std::thread::current().id()));
}

#[test]
fn with_editors_off_there_is_none() {
    let host = host_with(false);
    let instance = host.instantiate(gain_delay()).unwrap();
    assert_eq!(host.open_editor(instance), Err(PluginError::NoEditor));
}

/// A host whose folder holds a link to the test bundle, to take away as a
/// failed build does; the link and an instance of it.
#[cfg(unix)]
fn host_of_a_link(test: &str) -> (Vst3Host, std::path::PathBuf, plugin_host::InstanceId) {
    let real = &test_plugins::vst3().gain_delay;
    let folder = std::env::temp_dir().join(format!("vst3-host-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let link = folder.join(real.file_name().unwrap());
    std::os::unix::fs::symlink(real, &link).unwrap();
    let host = Vst3Host::new(Setup {
        folders: vec![folder],
        ..Setup::default()
    });
    let instance = host.instantiate(gain_delay()).unwrap();
    (host, link, instance)
}

#[cfg(unix)]
#[test]
fn a_bundle_that_cant_be_copied_keeps_the_old_build_and_says_why() {
    use plugin_host::Reloading as _;
    let (host, link, instance) = host_of_a_link("uncopied");
    let path = link.display().to_string();
    std::fs::remove_file(&link).unwrap();
    let reason = std::fs::File::open(&link).unwrap_err().to_string();
    let report = host.reload(path.clone()).unwrap();
    assert_eq!((report.instances, report.reloaded, report.copy.as_str()), (1, 0, ""));
    let [(failed, why)] = report.failed.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(*failed, instance);
    assert!(why.contains(&path) && why.contains(&reason), "{why}");
    assert!(host.instance(instance).is_ok(), "the old build is kept");
    let _ = std::fs::remove_dir_all(link.parent().unwrap());
}

#[cfg(unix)]
#[test]
fn a_reloads_copy_is_removed_once_nothing_is_loaded_from_it() {
    use plugin_host::Reloading as _;
    let (host, link, instance) = host_of_a_link("copied");
    let report = host.reload(link.display().to_string()).unwrap();
    assert_eq!(report.reloaded, 1, "{report:?}");
    let copy = std::path::PathBuf::from(report.copy);
    assert!(copy.exists(), "kept while its instance lives");
    host.release(instance).unwrap();
    assert!(!copy.exists());
    let _ = std::fs::remove_dir_all(link.parent().unwrap());
}
