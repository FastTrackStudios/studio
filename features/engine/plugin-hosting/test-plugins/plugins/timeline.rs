//! A CLAP effect for tests of FastTrackStudio's `host-timeline/1`: when it's
//! activated it reads its track's timeline from the host and claims its
//! playback, and it reads it again (on the main thread) whenever its
//! revision moves, as a real plug-in does; each block it writes what it knows instead of sound: the left
//! channel the number of notes it read, the right the timeline's revision
//! now (read lock-free, as a plug-in may from its audio thread). With no
//! `host-timeline/1`, both are -1.
//!
//! It also calls the host's actions (`host-actions/1`) as it's activated:
//! `run("echo", {"n": 7})`. If the host echoes it, the left channel has 100
//! times the `n` it got back added (703 for three notes).
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl,
};
use clack_plugin::prelude::*;
use clap_extensions::plugin::{HostActionsClient, HostTimelineClient};

pub struct TimelinePlugin;

pub struct TimelineShared<'a> {
    host: HostSharedHandle<'a>,
    /// Notes read last (-1: no extension).
    notes: AtomicI64,
    /// 100 times the `n` the host echoed at activation.
    echoed: AtomicI64,
    /// The timeline revision read last.
    read: AtomicU64,
}

impl<'a> PluginShared<'a> for TimelineShared<'a> {}

impl TimelineShared<'_> {
    fn client(&self) -> Option<HostTimelineClient> {
        // SAFETY: the host this plug-in was made with.
        unsafe { HostTimelineClient::query(self.host.as_raw()) }
    }

    /// On the main thread: the timeline read again, if the host has one.
    fn read_timeline(&self) {
        let Some(client) = self.client() else { return };
        // The revision first: a change after it is read again next time.
        let revision = client.revision();
        let notes = client.read().map_or(0, |timeline| timeline.notes.len() as i64);
        self.read.store(revision, Ordering::Release);
        self.notes.store(notes, Ordering::Release);
    }
}

pub struct TimelineMain<'a> {
    shared: &'a TimelineShared<'a>,
}

impl<'a> PluginMainThread<'a, TimelineShared<'a>> for TimelineMain<'a> {
    fn on_main_thread(&mut self) {
        self.shared.read_timeline();
    }
}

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
            echoed: AtomicI64::new(0),
            read: AtomicU64::new(0),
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
        if let Some(client) = &client {
            // A host that can't take the claim keeps sending notes: fine here.
            let _ = client.set_playback_claimed(true);
        }
        main.shared.read_timeline();
        // SAFETY: the host this plug-in was made with, on its main thread.
        let echoed = unsafe { HostActionsClient::query(main.shared.host.as_raw()) }
            .and_then(|actions| actions.run("echo", r#"{"n": 7}"#).ok())
            .and_then(|answer| serde_json::from_str::<serde_json::Value>(&answer).ok())
            .and_then(|answer| answer["n"].as_i64())
            .unwrap_or(0);
        shared.echoed.store(100 * echoed, Ordering::Release);
        Ok(TimelineAudio { shared, client })
    }

    fn process(&mut self, _process: Process, mut audio: Audio, _events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let notes = (self.shared.notes.load(Ordering::Acquire) + self.shared.echoed.load(Ordering::Acquire)) as f32;
        let now = self.client.as_ref().map(|client| client.revision());
        if now.is_some_and(|now| now != self.shared.read.load(Ordering::Acquire)) {
            // Read again on the main thread.
            self.shared.host.request_callback();
        }
        let revision = now.map_or(-1.0, |now| now as f32);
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
