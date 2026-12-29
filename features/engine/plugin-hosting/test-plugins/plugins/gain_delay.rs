//! A CLAP effect for tests: its stereo input, [`DELAY`] frames late, times
//! its Gain (dB) and flipped by Invert. It reports [`DELAY`] as its
//! latency and its tail. Each parameter change lands on its own frame.
//! Showing its editor (which opens no window) plays a person's gesture:
//! Gain to -12 dB, begun and ended, sent out as the plug-in's own change.
#![allow(unsafe_code)]

#[path = "common.rs"]
mod common;
#[path = "../src/sound.rs"]
#[allow(dead_code)]
mod sound;

use std::{ffi::CStr, fmt::Write as _};

use clack_extensions::{
    audio_ports::{AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl},
    gui::{GuiConfiguration, GuiSize, PluginGui, PluginGuiImpl, Window},
    latency::{PluginLatency, PluginLatencyImpl},
    params::{
        HostParams, ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams, PluginMainThreadParams,
        PluginParams,
    },
    state::{PluginState, PluginStateImpl},
    tail::{PluginTail, PluginTailImpl, TailLength},
};
use clack_plugin::{
    events::{
        event_types::{ParamGestureBeginEvent, ParamGestureEndEvent, ParamValueEvent},
        spaces::CoreEventSpace,
    },
    prelude::*,
    stream::{InputStream, OutputStream},
    utils::Cookie,
};
use common::{Editor, Shared};

/// The delay, in frames: its latency.
const DELAY: usize = sound::DELAY as usize;
const GAIN: ClapId = ClapId::new(0);
const INVERT: ClapId = ClapId::new(1);
const TAG: &[u8; 4] = b"FTGD";
/// What the editor's gesture sets the gain to.
const GESTURE_DB: f64 = -12.0;

pub struct GainDelay;

pub struct GainShared<'a> {
    host: HostSharedHandle<'a>,
    gain_db: Shared,
    invert: Shared,
    /// The editor's gesture, waiting to be sent out.
    gesture: std::sync::atomic::AtomicBool,
}

impl<'a> PluginShared<'a> for GainShared<'a> {}

impl GainShared<'_> {
    fn take(&self, event: &UnknownEvent) {
        if let Some(CoreEventSpace::ParamValue(event)) = event.as_core_event() {
            match event.param_id() {
                Some(GAIN) => self.gain_db.set(event.value().clamp(-60.0, 12.0)),
                Some(INVERT) => self.invert.set(if event.value() >= 0.5 { 1.0 } else { 0.0 }),
                _ => {}
            }
        }
    }

    fn factor(&self) -> f32 {
        sound::gain_factor(self.gain_db.get(), self.invert.get() >= 0.5)
    }

    /// Send the editor's gesture out, if one is waiting, at `time`.
    fn send_gesture(&self, out: &mut OutputEvents, time: u32) {
        if self.gesture.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.gain_db.set(GESTURE_DB);
            let _ = out.try_push(ParamGestureBeginEvent::new(time, GAIN));
            let _ = out.try_push(ParamValueEvent::new(time, GAIN, Pckn::match_all(), GESTURE_DB, Cookie::empty()));
            let _ = out.try_push(ParamGestureEndEvent::new(time, GAIN));
        }
    }
}

pub struct GainMain<'a> {
    shared: &'a GainShared<'a>,
    editor: Editor,
}

impl<'a> PluginMainThread<'a, GainShared<'a>> for GainMain<'a> {}

pub struct GainAudio<'a> {
    shared: &'a GainShared<'a>,
    /// One line per channel, [`DELAY`] long, made at activation.
    lines: [Vec<f32>; 2],
    at: usize,
}

impl Plugin for GainDelay {
    type AudioProcessor<'a> = GainAudio<'a>;
    type Shared<'a> = GainShared<'a>;
    type MainThread<'a> = GainMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&GainShared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginParams>()
            .register::<PluginState>()
            .register::<PluginLatency>()
            .register::<PluginTail>()
            .register::<PluginGui>();
    }
}

impl DefaultPluginFactory for GainDelay {
    fn get_descriptor() -> PluginDescriptor {
        if std::env::var_os("FTS_TEST_HANG_ON_DESCRIPTOR").is_some() {
            println!("test plug-in entered descriptor");
            loop {
                std::thread::park();
            }
        }
        use clack_plugin::plugin::features::{AUDIO_EFFECT, STEREO};
        PluginDescriptor::new("com.fasttrackstudio.test.gain-delay", "FTS Test Gain Delay")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([AUDIO_EFFECT, STEREO])
    }

    fn new_shared(host: HostSharedHandle<'_>) -> Result<GainShared<'_>, PluginError> {
        Ok(GainShared {
            host,
            gain_db: Shared::new(0.0),
            invert: Shared::new(0.0),
            gesture: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, shared: &'a GainShared<'a>) -> Result<GainMain<'a>, PluginError> {
        Ok(GainMain {
            shared,
            editor: Editor::default(),
        })
    }
}

impl<'a> PluginAudioProcessor<'a, GainShared<'a>, GainMain<'a>> for GainAudio<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main: &mut GainMain,
        shared: &'a GainShared<'a>,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(GainAudio {
            shared,
            lines: [vec![0.0; DELAY], vec![0.0; DELAY]],
            at: 0,
        })
    }

    fn process(&mut self, _process: Process, mut audio: Audio, events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let mut pair = audio.port_pair(0).ok_or(PluginError::Message("no main port"))?;
        let mut channels = pair.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
        let start = self.at;
        let mut written = 0;
        for batch in events.input.batch() {
            for event in batch.events() {
                self.shared.take(event);
            }
            let factor = self.shared.factor();
            let bounds = batch.first_sample()..batch.next_batch_first_sample().unwrap_or(frames);
            for (channel, line) in channels.iter_mut().zip(&mut self.lines) {
                let mut at = (start + bounds.start) % DELAY;
                let mut run = |input: f32| {
                    let late = std::mem::replace(&mut line[at], input);
                    at = (at + 1) % DELAY;
                    late * factor
                };
                match channel {
                    ChannelPair::InPlace(buffer) => buffer[bounds.clone()].iter_mut().for_each(|sample| *sample = run(*sample)),
                    ChannelPair::InputOutput(input, output) => {
                        for (out, input) in output[bounds.clone()].iter_mut().zip(&input[bounds.clone()]) {
                            *out = run(*input);
                        }
                    }
                    ChannelPair::InputOnly(_) | ChannelPair::OutputOnly(_) => {}
                }
            }
            written = bounds.end;
        }
        self.at = (start + written) % DELAY;
        self.shared.send_gesture(events.output, 0);
        Ok(ProcessStatus::Continue)
    }

    fn stop_processing(&mut self) {}
}

impl PluginAudioProcessorParams for GainAudio<'_> {
    fn flush(&mut self, input: &InputEvents, output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
        self.shared.send_gesture(output, 0);
    }
}

impl PluginTailImpl for GainAudio<'_> {
    fn get(&self) -> TailLength {
        TailLength::Finite(DELAY as u32)
    }
}

impl PluginLatencyImpl for GainMain<'_> {
    fn get(&mut self) -> u32 {
        DELAY as u32
    }
}

impl PluginAudioPortsImpl for GainMain<'_> {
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

impl PluginMainThreadParams for GainMain<'_> {
    fn count(&mut self) -> u32 {
        2
    }

    fn get_info(&mut self, index: u32, info: &mut ParamInfoWriter) {
        let (id, name, max, flags) = match index {
            0 => (GAIN, &b"Gain"[..], 12.0, ParamInfoFlags::IS_AUTOMATABLE),
            1 => (
                INVERT,
                &b"Invert"[..],
                1.0,
                ParamInfoFlags::IS_AUTOMATABLE | ParamInfoFlags::IS_STEPPED,
            ),
            _ => return,
        };
        info.set(&ParamInfo {
            id,
            flags,
            cookie: Cookie::empty(),
            name,
            module: b"",
            min_value: if id == GAIN { -60.0 } else { 0.0 },
            max_value: max,
            default_value: 0.0,
        });
    }

    fn get_value(&mut self, id: ClapId) -> Option<f64> {
        match id {
            GAIN => Some(self.shared.gain_db.get()),
            INVERT => Some(self.shared.invert.get()),
            _ => None,
        }
    }

    fn value_to_text(&mut self, id: ClapId, value: f64, writer: &mut ParamDisplayWriter) -> std::fmt::Result {
        match id {
            GAIN => write!(writer, "{value:.2} dB"),
            INVERT => write!(writer, "{}", if value >= 0.5 { "On" } else { "Off" }),
            _ => Err(std::fmt::Error),
        }
    }

    fn text_to_value(&mut self, id: ClapId, text: &CStr) -> Option<f64> {
        let text = text.to_str().ok()?.trim();
        match id {
            GAIN => text.trim_end_matches("dB").trim().parse().ok(),
            INVERT => match text {
                "On" => Some(1.0),
                "Off" => Some(0.0),
                _ => None,
            },
            _ => None,
        }
    }

    fn flush(&mut self, input: &InputEvents, output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
        self.shared.send_gesture(output, 0);
    }
}

impl PluginStateImpl for GainMain<'_> {
    fn save(&mut self, output: &mut OutputStream) -> Result<(), PluginError> {
        common::save(output, TAG, &[self.shared.gain_db.get(), self.shared.invert.get()])
    }

    fn load(&mut self, input: &mut InputStream) -> Result<(), PluginError> {
        let [gain, invert] = common::load::<2>(input, TAG)?;
        self.shared.gain_db.set(gain);
        self.shared.invert.set(invert);
        Ok(())
    }
}

impl PluginGuiImpl for GainMain<'_> {
    fn is_api_supported(&mut self, configuration: GuiConfiguration) -> bool {
        Editor::is_api_supported(configuration)
    }

    fn get_preferred_api(&mut self) -> Option<GuiConfiguration<'_>> {
        None
    }

    fn create(&mut self, _configuration: GuiConfiguration) -> Result<(), PluginError> {
        self.editor.create()
    }

    fn destroy(&mut self) {
        self.editor.destroy();
    }

    fn set_scale(&mut self, _scale: f64) -> Result<(), PluginError> {
        Ok(())
    }

    fn get_size(&mut self) -> Option<GuiSize> {
        Some(Editor::size())
    }

    fn set_size(&mut self, _size: GuiSize) -> Result<(), PluginError> {
        Ok(())
    }

    fn set_parent(&mut self, window: Window) -> Result<(), PluginError> {
        Editor::set_parent(window)
    }

    fn set_transient(&mut self, _window: Window) -> Result<(), PluginError> {
        Ok(())
    }

    fn show(&mut self) -> Result<(), PluginError> {
        if self.editor.show()? {
            // A person drags Gain: the host is asked to flush, and the
            // change goes out with the next flush or block.
            self.shared.gesture.store(true, std::sync::atomic::Ordering::Release);
            if let Some(params) = self.shared.host.get_extension::<HostParams>() {
                params.request_flush(&self.shared.host);
            }
        }
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PluginError> {
        self.editor.hide()
    }
}

clack_export_entry!(SinglePluginEntry<GainDelay>);
