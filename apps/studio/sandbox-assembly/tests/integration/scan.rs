//! One scan, out of process, of every format: the CLAP and VST3 test
//! plug-ins read by the real helper (`sandboxed-plugin scan`), the CLAP
//! plug-in that aborts as it's read reported without taking the scan with
//! it, and a VST3 host finding its plug-ins through it.

use std::{sync::Arc, time::Duration};

use plugin_host::{Format, PluginHost, PluginId};
use plugin_scan::{ScanCatalog, Setup};

fn catalog(folders: Vec<(Format, Vec<std::path::PathBuf>)>) -> ScanCatalog {
    ScanCatalog::new(Setup {
        program: test_plugins::binary("sandboxed-plugin", "sandboxed-plugin"),
        folders,
        cache: None,
        timeout: Duration::from_secs(60),
        turn: None,
    })
}

#[test]
#[ignore = "integration: a real sandboxed plug-in child process (sandboxed-plugin) and the test plug-ins, built in this workspace"]
fn clap_and_vst3_are_read_out_of_process_into_one_list() {
    let catalog = catalog(vec![
        (Format::Clap, vec![test_plugins::bundles().good.clone()]),
        (Format::Vst3, vec![test_plugins::vst3().folder.clone()]),
    ]);
    let (clap, vst3) = (catalog.scan(Format::Clap), catalog.scan(Format::Vst3));
    assert!(
        clap.failed.is_empty() && vst3.failed.is_empty(),
        "{:?} {:?}",
        clap.failed,
        vst3.failed
    );
    let ids: Vec<String> = clap.found.iter().chain(&vst3.found).map(|plugin| plugin.id.to_string()).collect();
    for wanted in [
        format!("clap:{}", test_plugins::GAIN_DELAY),
        format!("clap:{}", test_plugins::SYNTH),
        format!("vst3:{}", test_plugins::VST3_GAIN_DELAY),
    ] {
        assert!(ids.contains(&wanted), "{wanted} in {ids:?}");
    }
}

#[test]
#[ignore = "integration: a real sandboxed plug-in child process (sandboxed-plugin) and the test plug-ins, built in this workspace"]
fn a_plugin_that_crashes_its_read_is_reported_and_the_scan_goes_on() {
    let catalog = catalog(vec![(
        Format::Clap,
        vec![test_plugins::bundles().crashing.clone(), test_plugins::bundles().good.clone()],
    )]);
    let report = catalog.scan(Format::Clap);
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert!(report.failed[0].path.contains("Crash"), "{:?}", report.failed);
    assert!(
        report.found.iter().any(|plugin| plugin.id.id == test_plugins::GAIN_DELAY),
        "the rest was read"
    );
}

#[test]
#[ignore = "integration: a real sandboxed plug-in child process (sandboxed-plugin) and the test plug-ins, built in this workspace"]
fn a_vst3_host_finds_its_plugins_through_the_scan() {
    let catalog = Arc::new(catalog(vec![(Format::Vst3, vec![test_plugins::vst3().folder.clone()])]));
    let host = vst3_host::Vst3Host::new(vst3_host::Setup {
        folders: Vec::new(),
        editors: false,
        windows: None,
        find: Some(Arc::new(move || catalog.scan(Format::Vst3))),
        main_loop: None,
        offline: false,
    });
    let id = PluginId::new(Format::Vst3, test_plugins::VST3_GAIN_DELAY);
    let found = host.describe(id.clone()).unwrap();
    assert_eq!(found.name, "FTS Test VST3 Gain Delay");
    let instance = host.instantiate(id).unwrap();
    assert_eq!(host.parameters(instance).unwrap().len(), 2);
}

#[cfg(unix)]
mod lifetime;
