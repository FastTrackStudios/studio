//! A CLAP effect for tests whose latency changes: its stereo input, as many
//! frames late as its Latency parameter says (0 to 256, stepped, id 0). As
//! CLAP has it, a latency changes only across a restart: a new Latency is
//! kept, the host is asked to restart (`request_restart`), and the new
//! instance of its audio half plays it from its activation; until then the
//! old latency plays and is reported.
#![allow(unsafe_code)]

#[path = "common.rs"]
// Its editor is the others'; this one has none.
#[allow(dead_code)]
mod common;

use std::{
    ffi::CStr,
    fmt::Write as _,
    sync::atomic::{AtomicU32, Ordering},
};

use clack_extensions::{
    audio_ports::{AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl},
    latency::{PluginLatency, PluginLatencyImpl},
    params::{
        ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams, PluginMainThreadParams, PluginParams,
    },
    state::{PluginState, PluginStateImpl},
};
use clack_plugin::{
    events::spaces::CoreEventSpace,
    prelude::*,
    stream::{InputStream, OutputStream},
    utils::Cookie,
};
use common::Shared;

const LATENCY: ClapId = ClapId::new(0);
const MOST: f64 = 256.0;
const DEFAULT: f64 = 64.0;
const TAG: &[u8; 4] = b"FTLA";

pub struct LatencyPlugin;

pub struct LatencyShared<'a> {
    host: HostSharedHandle<'a>,
    /// The Latency parameter: what the next activation plays.
    wanted: Shared,
    /// What the active audio half plays (and `latency.get` says).
    active: AtomicU32,
}

impl<'a> PluginShared<'a> for LatencyShared<'a> {}

impl LatencyShared<'_> {
    /// A new Latency: kept, and a restart asked for when it isn't what plays.
    fn take(&self, event: &UnknownEvent) {
        if let Some(CoreEventSpace::ParamValue(event)) = event.as_core_event()
            && event.param_id() == Some(LATENCY)
        {
            let frames = event.value().round().clamp(0.0, MOST);
            if frames != self.wanted.get() {
                self.wanted.set(frames);
                if frames as u32 != self.active.load(Ordering::Acquire) {
                    self.host.request_restart();
                }
            }
        }
    }
}

pub struct LatencyMain<'a> {
    shared: &'a LatencyShared<'a>,
}

impl<'a> PluginMainThread<'a, LatencyShared<'a>> for LatencyMain<'a> {}

pub struct LatencyAudio<'a> {
    shared: &'a LatencyShared<'a>,
    /// One line per channel, as long as the latency it was activated with.
    lines: [Vec<f32>; 2],
    at: usize,
}

impl Plugin for LatencyPlugin {
    type AudioProcessor<'a> = LatencyAudio<'a>;
    type Shared<'a> = LatencyShared<'a>;
    type MainThread<'a> = LatencyMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&LatencyShared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginParams>()
            .register::<PluginState>()
            .register::<PluginLatency>();
    }
}

impl DefaultPluginFactory for LatencyPlugin {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{AUDIO_EFFECT, STEREO};
        PluginDescriptor::new("com.fasttrackstudio.test.latency", "FTS Test Latency")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([AUDIO_EFFECT, STEREO])
    }

    fn new_shared(host: HostSharedHandle<'_>) -> Result<LatencyShared<'_>, PluginError> {
        Ok(LatencyShared {
            host,
            wanted: Shared::new(DEFAULT),
            active: AtomicU32::new(DEFAULT as u32),
        })
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, shared: &'a LatencyShared<'a>) -> Result<LatencyMain<'a>, PluginError> {
        Ok(LatencyMain { shared })
    }
}

impl<'a> PluginAudioProcessor<'a, LatencyShared<'a>, LatencyMain<'a>> for LatencyAudio<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main: &mut LatencyMain,
        shared: &'a LatencyShared<'a>,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        let frames = shared.wanted.get() as usize;
        shared.active.store(frames as u32, Ordering::Release);
        Ok(LatencyAudio {
            shared,
            lines: [vec![0.0; frames], vec![0.0; frames]],
            at: 0,
        })
    }

    fn process(&mut self, _process: Process, mut audio: Audio, events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let mut pair = audio.port_pair(0).ok_or(PluginError::Message("no main port"))?;
        let mut channels = pair.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
        let length = self.lines[0].len();
        let start = self.at;
        for (channel, line) in channels.iter_mut().zip(&mut self.lines) {
            let mut at = start;
            let mut run = |input: f32| {
                if length == 0 {
                    return input;
                }
                let late = std::mem::replace(&mut line[at], input);
                at = (at + 1) % length;
                late
            };
            match channel {
                ChannelPair::InPlace(buffer) => buffer[..frames].iter_mut().for_each(|sample| *sample = run(*sample)),
                ChannelPair::InputOutput(input, output) => {
                    for (out, input) in output[..frames].iter_mut().zip(&input[..frames]) {
                        *out = run(*input);
                    }
                }
                ChannelPair::InputOnly(_) | ChannelPair::OutputOnly(_) => {}
            }
        }
        if length > 0 {
            self.at = (start + frames) % length;
        }
        // A new Latency changes nothing here: it's played after the restart.
        events.input.iter().for_each(|event| self.shared.take(event));
        Ok(ProcessStatus::Continue)
    }
}

impl PluginAudioProcessorParams for LatencyAudio<'_> {
    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
    }
}

impl PluginLatencyImpl for LatencyMain<'_> {
    fn get(&mut self) -> u32 {
        self.shared.active.load(Ordering::Acquire)
    }
}

impl PluginAudioPortsImpl for LatencyMain<'_> {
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

impl PluginMainThreadParams for LatencyMain<'_> {
    fn count(&mut self) -> u32 {
        1
    }

    fn get_info(&mut self, index: u32, info: &mut ParamInfoWriter) {
        if index == 0 {
            info.set(&ParamInfo {
                id: LATENCY,
                flags: ParamInfoFlags::IS_STEPPED,
                cookie: Cookie::empty(),
                name: b"Latency",
                module: b"",
                min_value: 0.0,
                max_value: MOST,
                default_value: DEFAULT,
            });
        }
    }

    fn get_value(&mut self, id: ClapId) -> Option<f64> {
        (id == LATENCY).then(|| self.shared.wanted.get())
    }

    fn value_to_text(&mut self, id: ClapId, value: f64, writer: &mut ParamDisplayWriter) -> std::fmt::Result {
        if id != LATENCY {
            return Err(std::fmt::Error);
        }
        write!(writer, "{value:.0} frames")
    }

    fn text_to_value(&mut self, id: ClapId, text: &CStr) -> Option<f64> {
        (id == LATENCY).then(|| text.to_str().ok()?.trim().trim_end_matches("frames").trim().parse().ok())?
    }

    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
    }
}

impl PluginStateImpl for LatencyMain<'_> {
    fn save(&mut self, output: &mut OutputStream) -> Result<(), PluginError> {
        common::save(output, TAG, &[self.shared.wanted.get()])
    }

    fn load(&mut self, input: &mut InputStream) -> Result<(), PluginError> {
        let [frames] = common::load::<1>(input, TAG)?;
        self.shared.wanted.set(frames.round().clamp(0.0, MOST));
        Ok(())
    }
}

clack_export_entry!(SinglePluginEntry<LatencyPlugin>);
