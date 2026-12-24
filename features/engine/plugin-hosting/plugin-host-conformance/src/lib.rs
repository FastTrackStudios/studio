//! What every [`PluginHost`] promises, built-in or hosted. Each
//! implementation, the fake included, runs these with
//! `plugin_host_conformance::suite!(<make one>, <a plug-in it has>)` in a
//! test: the plug-in has at least one parameter and an editor. The host
//! also reloads rebuilt bundles ([`Reloading`]).
//!
//! What every [`PluginCatalog`] (a scan going on as the engine waits on it)
//! promises: `plugin_host_conformance::suite!(catalog: <make one>)`.

use parameters::{Normalized, ParameterId};
use plugin_host::{
    Health, InstanceAction, InstanceId, Lifecycle, PluginCatalog, PluginError, PluginHost, PluginId, ReloadError, Reloading,
};
use std::{sync::Arc, time::Duration};

/// A scan finds the plug-in, lists it, and describes it as `describe` does;
/// an id it doesn't have is refused.
pub fn it_finds_and_describes_what_it_has<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let report = host.scan(vec![plugin.format]);
    let found = report
        .found
        .iter()
        .find(|descriptor| descriptor.id == plugin)
        .expect("a scan of its format finds it");
    assert_eq!(host.describe(plugin.clone()).as_ref(), Ok(found));
    assert!(host.plugins().contains(found), "what a scan found is listed");
    let missing = PluginId::new(plugin.format, "no.such.plugin");
    assert_eq!(
        host.describe(missing.clone()),
        Err(PluginError::NoSuchPlugin { id: missing.to_string() })
    );
    assert_eq!(
        (host.find(plugin).as_ref(), host.find(missing)),
        (Some(found), None),
        "found as it's described, or not at all"
    );
}

/// An instance starts inactive, moves by the lifecycle rule (and is
/// refused by it), and is gone once released.
pub fn it_runs_an_instance_by_the_lifecycle_rule<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let instance = host.instantiate(plugin.clone()).expect("it makes an instance");
    let made = host.instance(instance).unwrap();
    assert_eq!((made.plugin, made.lifecycle), (plugin, Lifecycle::Inactive));
    host.set_offline(instance, true).expect("inactive, it's told how it renders");

    let steps = [
        InstanceAction::Activate {
            instance,
            rate: 48_000,
            max_frames: 256,
        },
        InstanceAction::StartProcessing { instance },
        InstanceAction::StopProcessing { instance },
        InstanceAction::Deactivate { instance },
    ];
    let mut expected = Lifecycle::Inactive;
    for step in steps {
        expected = expected.apply(&step).expect("the steps are in order");
        host.execute(step).expect("each step in order is taken");
        assert_eq!(host.instance(instance).unwrap().lifecycle, expected);
        let told = if expected == Lifecycle::Inactive {
            Ok(())
        } else {
            Err(PluginError::AlreadyActive)
        };
        assert_eq!(host.set_offline(instance, false), told, "{expected:?}");
    }
    assert_eq!(host.execute(InstanceAction::Deactivate { instance }), Err(PluginError::NotActive));
    assert_eq!(
        host.execute(InstanceAction::StartProcessing { instance }),
        Err(PluginError::NotActive)
    );
    assert_eq!(
        host.instance(instance).unwrap().lifecycle,
        Lifecycle::Inactive,
        "a refusal changes nothing"
    );

    host.release(instance).unwrap();
    assert_eq!(host.instance(instance), Err(PluginError::NoSuchInstance { id: instance }));
    assert_eq!(host.release(instance), Err(PluginError::NoSuchInstance { id: instance }));
    assert_eq!(host.set_offline(instance, true), Err(PluginError::NoSuchInstance { id: instance }));
    let gone = InstanceAction::StartProcessing { instance };
    assert_eq!(host.execute(gone), Err(PluginError::NoSuchInstance { id: instance }));
}

/// A plug-in nobody has touched has changed nothing itself; an instance it
/// doesn't have is refused.
pub fn it_reports_only_changes_the_plugin_made<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let instance = host.instantiate(plugin).unwrap();
    let first = host.parameters(instance).unwrap()[0].id.clone();
    host.set_value(instance, first, Normalized::new(0.25)).unwrap();
    assert_eq!(
        host.changes(instance),
        Ok(Vec::new()),
        "a value the host set isn't the plug-in's change"
    );
    host.release(instance).unwrap();
    assert_eq!(host.changes(instance), Err(PluginError::NoSuchInstance { id: instance }));
}

/// Every parameter is a valid description; a value set is the value read,
/// on a step; its text reads back as it; an id it doesn't have is refused.
pub fn it_keeps_its_parameters<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let instance = host.instantiate(plugin).unwrap();
    let parameters = host.parameters(instance).unwrap();
    assert!(!parameters.is_empty(), "the suite's plug-in has a parameter");
    for parameter in &parameters {
        assert_eq!(parameter.check(), Ok(()), "{}", parameter.name);
        let id = parameter.id.clone();
        assert_eq!(
            host.value(instance, id.clone()),
            Ok(parameter.default_position()),
            "it starts at its default"
        );
        let wanted = parameter.normalize(parameter.plain(Normalized::new(0.75)));
        host.set_value(instance, id.clone(), Normalized::new(0.75)).unwrap();
        assert_eq!(host.value(instance, id.clone()), Ok(wanted), "{}: held on a step", parameter.name);
        let text = host.value_text(instance, id.clone(), wanted).unwrap();
        let back = host.text_value(instance, id.clone(), text.clone()).unwrap();
        assert_eq!(
            host.value_text(instance, id, back),
            Ok(text),
            "{}: its text reads back",
            parameter.name
        );
    }
    let missing = ParameterId::name("no such parameter");
    assert_eq!(
        host.value(instance, missing.clone()),
        Err(PluginError::NoSuchParameter { id: missing })
    );
}

/// What it saves, it loads: every value comes back, and the bytes are the
/// same when saved again.
pub fn it_loads_what_it_saved<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let instance = host.instantiate(plugin.clone()).unwrap();
    let first = host.parameters(instance).unwrap()[0].id.clone();
    host.set_value(instance, first.clone(), Normalized::new(0.25)).unwrap();
    let saved = host.save_state(instance).unwrap();
    let held = host.value(instance, first.clone()).unwrap();

    let other = host.instantiate(plugin).unwrap();
    host.load_state(other, saved.clone()).unwrap();
    assert_eq!(host.value(other, first), Ok(held));
    assert_eq!(host.save_state(other), Ok(saved), "byte for byte");
}

/// A blocked plug-in is neither scanned nor made; unblocked, it's fine.
pub fn it_keeps_a_blocked_plugin_out<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    assert_eq!(host.health(plugin.clone()), Health::Fine);
    host.set_blocked(plugin.clone(), true);
    assert!(host.health(plugin.clone()).is_blocked());
    assert!(matches!(host.instantiate(plugin.clone()), Err(PluginError::Blocked { .. })));
    let report = host.scan(vec![plugin.format]);
    assert!(report.blocked.contains(&plugin) && report.found.iter().all(|found| found.id != plugin));

    host.set_blocked(plugin.clone(), false);
    assert_eq!(host.health(plugin.clone()), Health::Fine);
    assert!(host.instantiate(plugin).is_ok());
}

/// Its editor opens once, shows on the instance while open, and closes once.
pub fn it_opens_and_closes_its_editor<H: PluginHost>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let instance: InstanceId = host.instantiate(plugin).unwrap();
    let token = host.open_editor(instance).expect("the suite's plug-in has an editor");
    assert_eq!(host.instance(instance).unwrap().editor, Some(token));
    assert_eq!(host.open_editor(instance), Ok(token), "opening it again is the same window");
    host.close_editor(instance).unwrap();
    assert_eq!(host.instance(instance).unwrap().editor, None);
    assert_eq!(host.close_editor(instance), Err(PluginError::EditorClosed));
}

/// A path that isn't a bundle it has is refused; so is a bundle with no
/// instance. Reloading a bundle keeps each instance: the same id, its
/// lifecycle and every value. (A built-in plug-in has no bundle: only the
/// first refusal is checked for it.)
pub fn it_reloads_a_bundle_keeping_each_instance<H: PluginHost + Reloading>(new: impl Fn() -> H, plugin: PluginId) {
    let host = new();
    let nowhere = "/no/such/bundle.clap".to_string();
    assert_eq!(host.reload(nowhere.clone()), Err(ReloadError::NotABundle { path: nowhere }));
    let Some(path) = host.describe(plugin.clone()).unwrap().path else {
        return;
    };
    assert_eq!(host.reload(path.clone()), Err(ReloadError::NoInstances { path: path.clone() }));
    let instance = host.instantiate(plugin).unwrap();
    let first = host.parameters(instance).unwrap()[0].id.clone();
    host.set_value(instance, first.clone(), Normalized::new(0.25)).unwrap();
    let (value, lifecycle) = (host.value(instance, first.clone()), host.instance(instance).unwrap().lifecycle);
    let report = host.reload(path.clone()).unwrap();
    assert_eq!((report.path.as_str(), report.instances, report.reloaded), (path.as_str(), 1, 1));
    assert!(report.failed.is_empty());
    assert_eq!(host.value(instance, first), value, "its values are kept");
    assert_eq!(host.instance(instance).unwrap().lifecycle, lifecycle, "its lifecycle is kept");
}

/// A catalog's scan ends: waited on, its generation never goes back, and
/// once nothing is scanning a wait is answered at once with nothing more
/// found. Any name may be wanted, one it will never find included.
pub fn a_catalog_ends_its_scan_and_then_holds_still(new: impl Fn() -> Arc<dyn PluginCatalog>) {
    let catalog = new();
    catalog.want("");
    catalog.want("VST3: Nothing Anyone Has (Nobody)");
    let mut seen = catalog.generation();
    while catalog.scanning() {
        let now = catalog.wait(seen, Duration::from_secs(60));
        assert!(now >= seen, "the generation went back: {seen} then {now}");
        seen = now;
    }
    let done = catalog.generation();
    assert!(done >= seen);
    assert_eq!(
        catalog.wait(done, Duration::from_secs(60)),
        done,
        "nothing scanning: no wait, and nothing more found"
    );
    assert!(!catalog.scanning(), "it stays done");
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a host and a plug-in it has; a
/// catalog, `suite!(catalog: <a way to make one>)` (a module called
/// `catalog_conformance`).
///
/// A host whose plug-ins have no editor and no bundle to rebuild (REAPER's
/// JSFX: a file's text, compiled when an instance is made, and run without
/// graphics) says so, `suite!(<a way to make one>, <a plug-in it has>,
/// no_editor_no_bundles)`: every other promise is run, and those two are
/// the ones it can't keep (an editor it hasn't is
/// `PluginError::NoEditor`).
#[macro_export]
macro_rules! suite {
    (catalog: $new:expr) => {
        /// The plug-in catalog's promises (`plugin-host-conformance`), one
        /// test each.
        #[allow(unused_imports)]
        mod catalog_conformance {
            use super::*;

            #[test]
            fn a_catalog_ends_its_scan_and_then_holds_still() {
                $crate::a_catalog_ends_its_scan_and_then_holds_still($new);
            }
        }
    };
    ($new:expr, $plugin:expr, no_editor_no_bundles) => {
        /// The plug-in host's promises (`plugin-host-conformance`), one test
        /// each, but for an editor and a bundle's reload: it has neither.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_finds_and_describes_what_it_has() {
                $crate::it_finds_and_describes_what_it_has($new, $plugin);
            }

            #[test]
            fn it_runs_an_instance_by_the_lifecycle_rule() {
                $crate::it_runs_an_instance_by_the_lifecycle_rule($new, $plugin);
            }

            #[test]
            fn it_keeps_its_parameters() {
                $crate::it_keeps_its_parameters($new, $plugin);
            }

            #[test]
            fn it_reports_only_changes_the_plugin_made() {
                $crate::it_reports_only_changes_the_plugin_made($new, $plugin);
            }

            #[test]
            fn it_loads_what_it_saved() {
                $crate::it_loads_what_it_saved($new, $plugin);
            }

            #[test]
            fn it_keeps_a_blocked_plugin_out() {
                $crate::it_keeps_a_blocked_plugin_out($new, $plugin);
            }
        }
    };
    ($new:expr, $plugin:expr) => {
        /// The plug-in host's promises (`plugin-host-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_finds_and_describes_what_it_has() {
                $crate::it_finds_and_describes_what_it_has($new, $plugin);
            }

            #[test]
            fn it_runs_an_instance_by_the_lifecycle_rule() {
                $crate::it_runs_an_instance_by_the_lifecycle_rule($new, $plugin);
            }

            #[test]
            fn it_keeps_its_parameters() {
                $crate::it_keeps_its_parameters($new, $plugin);
            }

            #[test]
            fn it_reports_only_changes_the_plugin_made() {
                $crate::it_reports_only_changes_the_plugin_made($new, $plugin);
            }

            #[test]
            fn it_loads_what_it_saved() {
                $crate::it_loads_what_it_saved($new, $plugin);
            }

            #[test]
            fn it_keeps_a_blocked_plugin_out() {
                $crate::it_keeps_a_blocked_plugin_out($new, $plugin);
            }

            #[test]
            fn it_opens_and_closes_its_editor() {
                $crate::it_opens_and_closes_its_editor($new, $plugin);
            }

            #[test]
            fn it_reloads_a_bundle_keeping_each_instance() {
                $crate::it_reloads_a_bundle_keeping_each_instance($new, $plugin);
            }
        }
    };
}
