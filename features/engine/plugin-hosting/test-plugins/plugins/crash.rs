//! A CLAP that aborts the process the moment it's initialized: what a scan
//! must survive. Its descriptor reads fine (no instance is made for that);
//! making one kills whoever made it.
#![allow(unsafe_code)]

use clack_plugin::prelude::*;

pub struct Crash;

pub struct CrashShared;

impl PluginShared<'_> for CrashShared {}

pub struct CrashMain;

impl PluginMainThread<'_, CrashShared> for CrashMain {}

pub struct CrashAudio;

impl<'a> PluginAudioProcessor<'a, CrashShared, CrashMain> for CrashAudio {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main: &mut CrashMain,
        _shared: &'a CrashShared,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(CrashAudio)
    }

    fn process(&mut self, _process: Process, _audio: Audio, _events: Events) -> Result<ProcessStatus, PluginError> {
        Ok(ProcessStatus::Continue)
    }
}

impl Plugin for Crash {
    type AudioProcessor<'a> = CrashAudio;
    type Shared<'a> = CrashShared;
    type MainThread<'a> = CrashMain;

    fn declare_extensions(_builder: &mut PluginExtensions<Self>, _shared: Option<&CrashShared>) {}
}

impl DefaultPluginFactory for Crash {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::AUDIO_EFFECT;
        PluginDescriptor::new("com.fasttrackstudio.test.crash", "FTS Test Crash")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([AUDIO_EFFECT])
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<CrashShared, PluginError> {
        // A plug-in that brings its host down as it starts.
        std::process::abort()
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, _shared: &'a CrashShared) -> Result<CrashMain, PluginError> {
        Ok(CrashMain)
    }
}

clack_export_entry!(SinglePluginEntry<Crash>);
