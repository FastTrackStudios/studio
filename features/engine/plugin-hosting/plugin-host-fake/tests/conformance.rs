//! The fake keeps the plug-in host's promises, for its hosted plug-in and
//! its built-in one alike; and each plug-in's sound keeps the processor
//! contract's.

mod hosted {
    use plugin_host_fake::{FakeHost, gain};

    plugin_host_conformance::suite!(FakeHost::new, gain());
}

mod built_in {
    use plugin_host_fake::{FakeHost, tone};

    plugin_host_conformance::suite!(FakeHost::new, tone());
}

mod gain_sound {
    processor_conformance::suite!(|| plugin_host_fake::audio::GainSound(std::sync::Arc::default()));
}

mod tone_sound {
    processor_conformance::suite!(|| plugin_host_fake::audio::ToneSound::new(std::sync::Arc::default(), 48_000.0));
}
