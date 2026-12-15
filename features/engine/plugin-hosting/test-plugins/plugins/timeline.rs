//! A CLAP effect for tests of FastTrackStudio's `host-timeline/1`: when it's
//! activated it reads its track's timeline from the host and claims its
//! playback; each block it writes what it knows instead of sound: the left
//! channel the number of notes it read, the right the timeline's revision
//! now (read lock-free, as a plug-in may from its audio thread). With no
//! `host-timeline/1`, both are -1.
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicI64, Ordering};

use clack_extensions::audio_ports::{AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl};
use clack_plugin::prelude::*;
use clap_extensions::plugin::HostTimelineClient;

pub struct TimelinePlugin;

pub struct TimelineShared<'a> {
    host: HostSharedHandle<'a>,
    /// Notes read at the last activation (-1: no extension).
    notes: AtomicI64,
}

impl<'a> PluginShared<'a> for TimelineShared<'a> {}

impl TimelineShared<'_> {
    fn client(&self) -> Option<HostTimelineClient> {
        // SAFETY: the host this plug-in was made with.
        unsafe { HostTimelineClient::query(self.host.as_raw()) }
    }
}

pub struct TimelineMain<'a> {
    shared: &'a TimelineShared<'a>,
}

impl<'a> PluginMainThread<'a, TimelineShared<'a>> for TimelineMain<'a> {}

pub struct TimelineAudio<'a> {
    shared: &'a TimelineShared<'a>,
    client: Option<HostTimelineClient>,
}

impl Plugin for TimelinePlugin {
    type AudioProcessor<'a> = TimelineAudio<'a>;
    type Shared<'a> = TimelineShared<'a>;
    type MainThread<'a> = TimelineMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&TimelineShared>) {
        builder.register::<PluginAudioPorts>();
    }
}

impl DefaultPluginFactory for TimelinePlugin {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{AUDIO_EFFECT, STEREO};
        PluginDescriptor::new("com.fasttrackstudio.test.timeline", "FTS Test Timeline")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([AUDIO_EFFECT, STEREO])
    }

    fn new_shared(host: HostSharedHandle<'_>) -> Result<TimelineShared<'_>, PluginError> {
        Ok(TimelineShared {
            host,
            notes: AtomicI64::new(-1),
        })
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, shared: &'a TimelineShared<'a>) -> Result<TimelineMain<'a>, PluginError> {
        Ok(TimelineMain { shared })
    }
}

impl PluginAudioPortsImpl for TimelineMain<'_> {
    fn count(&mut self, _is_input: bool) -> u32 {
        1
    }

    fn get(&mut self, index: u32, _is_input: bool, writer: &mut AudioPortInfoWriter) {
        if index == 0 {
            writer.set(&AudioPortInfo {
                id: ClapId::new(0),
                name: b"main",
                channel_count: 2,
                flags: AudioPortFlags::IS_MAIN,
                port_type: Some(AudioPortType::STEREO),
                in_place_pair: None,
            });
        }
    }
}

impl<'a> PluginAudioProcessor<'a, TimelineShared<'a>, TimelineMain<'a>> for TimelineAudio<'a> {
    /// On the main thread: the timeline read, and its playback claimed.
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        main: &mut TimelineMain,
        shared: &'a TimelineShared<'a>,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        let client = main.shared.client();
        let notes = match &client {
            Some(client) => {
                // A host that can't take the claim keeps sending notes: fine here.
                let _ = client.set_playback_claimed(true);
                client.read().map_or(0, |timeline| timeline.notes.len() as i64)
            }
            None => -1,
        };
        shared.notes.store(notes, Ordering::Release);
        Ok(TimelineAudio { shared, client })
    }

    fn process(&mut self, _process: Process, mut audio: Audio, _events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let notes = self.shared.notes.load(Ordering::Acquire) as f32;
        let revision = self.client.as_ref().map_or(-1.0, |client| client.revision() as f32);
        let mut pair = audio.port_pair(0).ok_or(PluginError::Message("no main port"))?;
        let mut channels = pair.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
        for (channel, value) in channels.iter_mut().zip([notes, revision]) {
            match channel {
                ChannelPair::InPlace(buffer) | ChannelPair::OutputOnly(buffer) => buffer[..frames].fill(value),
                ChannelPair::InputOutput(_, output) => output[..frames].fill(value),
                ChannelPair::InputOnly(_) => {}
            }
        }
        Ok(ProcessStatus::Continue)
    }
}

clack_export_entry!(SinglePluginEntry<TimelinePlugin>);
