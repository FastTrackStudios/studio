//! The router over fake hosts: the plug-in host's promises, each instance
//! made where its placement says (and why), and ids of its own.

use std::sync::Arc;

use plugin_host::{Format, InstanceAction, PlacedBecause, Placement, Placing, PluginHost, Purpose};
use plugin_host_fake::{FakeHost, gain};
use plugin_router::{Backend, PluginRouter, Sandbox, Setup};

fn backend(host: &Arc<FakeHost>) -> Backend {
    Backend {
        host: host.clone(),
        sound: host.clone(),
        reloading: Some(host.clone()),
        feed: None,
    }
}

/// A router whose CLAP and built-in plug-ins are `engine`'s, with a sandbox
/// (`sandbox`, for the formats given) or none.
fn router(engine: &Arc<FakeHost>, sandbox: Option<(&Arc<FakeHost>, Vec<Format>)>, purpose: Purpose) -> PluginRouter {
    PluginRouter::new(Setup {
        formats: vec![(Format::Clap, backend(engine)), (Format::BuiltIn, backend(engine))],
        sandbox: sandbox.map(|(host, formats)| Sandbox {
            backend: backend(host),
            formats,
        }),
        purpose,
    })
}

mod promises {
    use super::*;

    fn engine_only() -> PluginRouter {
        router(&Arc::new(FakeHost::new()), None, Purpose::Mix)
    }

    fn sandboxed() -> PluginRouter {
        let sandbox = Arc::new(FakeHost::new());
        router(&Arc::new(FakeHost::new()), Some((&sandbox, vec![Format::Clap])), Purpose::Mix)
    }

    mod in_the_engine {
        use super::*;
        plugin_host_conformance::suite!(engine_only, gain());
    }

    mod in_the_sandbox {
        use super::*;
        plugin_host_conformance::suite!(sandboxed, gain());
    }

    mod a_built_in {
        use super::*;
        plugin_host_conformance::suite!(sandboxed, plugin_host_fake::tone());
    }
}

/// Whether `host` made an instance: it says so for its first id.
fn made_one(host: &FakeHost) -> bool {
    host.instance(plugin_host::InstanceId(1)).is_ok()
}

#[test]
fn in_a_mix_a_clap_plugin_runs_in_the_sandbox() {
    let (engine, sandbox) = (Arc::new(FakeHost::new()), Arc::new(FakeHost::new()));
    let router = router(&engine, Some((&sandbox, vec![Format::Clap])), Purpose::Mix);
    let instance = router.instantiate(gain()).unwrap();
    assert!(made_one(&sandbox) && !made_one(&engine));
    router
        .execute(InstanceAction::Activate {
            instance,
            rate: 48_000,
            max_frames: 64,
        })
        .unwrap();
    assert!(router.instance(instance).unwrap().lifecycle.apply(&InstanceAction::StartProcessing { instance }).is_ok());
    assert_eq!(router.instance(instance).unwrap().id, instance, "the router's id, not the sandbox's");
}

#[test]
fn on_the_live_rig_or_by_choice_it_runs_in_the_engine() {
    let (engine, sandbox) = (Arc::new(FakeHost::new()), Arc::new(FakeHost::new()));
    let live = router(&engine, Some((&sandbox, vec![Format::Clap])), Purpose::LiveRig);
    live.instantiate(gain()).unwrap();
    assert!(made_one(&engine) && !made_one(&sandbox));

    let (engine, sandbox) = (Arc::new(FakeHost::new()), Arc::new(FakeHost::new()));
    let mix = router(&engine, Some((&sandbox, vec![Format::Clap])), Purpose::Mix);
    mix.set_placement(gain(), Placement::InProcess).unwrap();
    assert_eq!(mix.placement(gain(), Purpose::Mix).unwrap().because, PlacedBecause::Chosen);
    mix.instantiate(gain()).unwrap();
    assert!(made_one(&engine) && !made_one(&sandbox));
}

#[test]
fn a_sandbox_that_can_t_take_the_format_leaves_it_in_the_engine_and_says_why() {
    use self::router as routed;
    let (engine, sandbox) = (Arc::new(FakeHost::new()), Arc::new(FakeHost::new()));
    let router = routed(&engine, Some((&sandbox, Vec::new())), Purpose::Mix);
    let placed = router.placement(gain(), Purpose::Mix).unwrap();
    assert_eq!(placed.placement, Placement::InProcess);
    assert!(matches!(placed.because, PlacedBecause::NoSandbox { ref why } if why.contains("clap")), "{placed:?}");
    router.instantiate(gain()).unwrap();
    assert!(made_one(&engine));
    let none = routed(&engine, None, Purpose::Mix);
    assert!(matches!(none.placement(gain(), Purpose::Mix).unwrap().because, PlacedBecause::NoSandbox { .. }));
    assert!(none.set_placement(plugin_host_fake::tone(), Placement::Sandboxed).is_err(), "a built-in stays in");
}

#[test]
fn ids_from_two_hosts_never_meet() {
    let (engine, sandbox) = (Arc::new(FakeHost::new()), Arc::new(FakeHost::new()));
    let router = router(&engine, Some((&sandbox, vec![Format::Clap])), Purpose::Mix);
    let sandboxed = router.instantiate(gain()).unwrap();
    router.set_placement(gain(), Placement::InProcess).unwrap();
    let here = router.instantiate(gain()).unwrap();
    assert_ne!(sandboxed, here, "both hosts said 1; the router didn't");
    router.release(sandboxed).unwrap();
    assert!(router.instance(here).is_ok());
    assert!(router.instance(sandboxed).is_err());
}
