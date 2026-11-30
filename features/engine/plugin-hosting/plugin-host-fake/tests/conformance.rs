//! The fake keeps the plug-in host's promises, for its hosted plug-in and
//! its built-in one alike.

mod hosted {
    use plugin_host_fake::{FakeHost, gain};

    plugin_host_conformance::suite!(FakeHost::new, gain());
}

mod built_in {
    use plugin_host_fake::{FakeHost, tone};

    plugin_host_conformance::suite!(FakeHost::new, tone());
}
