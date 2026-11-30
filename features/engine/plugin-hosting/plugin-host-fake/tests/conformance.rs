//! The fake host's promises: the plug-in host's, and the processor
//! contract's for each plug-in's sound.

mod gain {
    processor_conformance::suite!(|| plugin_host_fake::audio::GainSound(std::sync::Arc::default()));
}

mod tone {
    processor_conformance::suite!(|| plugin_host_fake::audio::ToneSound::new(std::sync::Arc::default(), 48_000.0));
}

/// The plug-in host's promises, kept by the fake host.
mod host {
    plugin_host_conformance::suite!(plugin_host_fake::FakeHost::new, plugin_host_fake::gain());
}
