//! A CLAP instrument for tests: one sine voice. A note starts it from phase
//! 0 at its frame, at the note's pitch (A4 = 440 Hz, equal temperament,
//! moved by Octave) and `Level × velocity` loud; its note-off (or another
//! note) stops it on its frame. Frame `t` after the note-on is
//! `(amplitude × sin(2π × hz × t / rate)) as f32` in both channels, which
//! a test works out by hand (`test_plugins::sound::sample`). Notes come as CLAP note events or as MIDI 1.0 bytes.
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
    note_ports::{NoteDialect, NoteDialects, NotePortInfo, NotePortInfoWriter, PluginNotePorts, PluginNotePortsImpl},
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
use common::{Editor, Shared};
use sound::sample;

const LEVEL: ClapId = ClapId::new(0);
const OCTAVE: ClapId = ClapId::new(1);
const TAG: &[u8; 4] = b"FTSY";

pub struct Synth;

pub struct SynthShared {
    level: Shared,
    octave: Shared,
}

impl PluginShared<'_> for SynthShared {}

impl SynthShared {
    fn take(&self, event: &UnknownEvent) {
        if let Some(CoreEventSpace::ParamValue(event)) = event.as_core_event() {
            match event.param_id() {
                Some(LEVEL) => self.level.set(event.value().clamp(0.0, 1.0)),
                Some(OCTAVE) => self.octave.set(event.value().clamp(-2.0, 2.0).round()),
                _ => {}
            }
        }
    }
}

pub struct SynthMain<'a> {
    shared: &'a SynthShared,
    editor: Editor,
}

impl<'a> PluginMainThread<'a, SynthShared> for SynthMain<'a> {}

/// The voice: its key, amplitude and frames since its note-on.
#[derive(Clone, Copy)]
struct Voice {
    key: u8,
    amplitude: f64,
    t: u64,
}

pub struct SynthAudio<'a> {
    shared: &'a SynthShared,
    rate: f64,
    voice: Option<Voice>,
}

impl SynthAudio<'_> {
    fn start(&mut self, key: u8, velocity: f64) {
        self.voice = Some(Voice {
            key,
            amplitude: self.shared.level.get() * velocity,
            t: 0,
        });
    }

    fn stop(&mut self, key: u8) {
        if self.voice.is_some_and(|voice| voice.key == key) {
            self.voice = None;
        }
    }

    fn take(&mut self, event: &UnknownEvent) {
        match event.as_core_event() {
            Some(CoreEventSpace::NoteOn(on)) => {
                if let Some(key) = on.pckn().key.into_specific() {
                    self.start(key as u8, on.velocity());
                }
            }
            Some(CoreEventSpace::NoteOff(off)) => {
                if let Some(key) = off.pckn().key.into_specific() {
                    self.stop(key as u8);
                }
            }
            Some(CoreEventSpace::Midi(midi)) => match midi.data() {
                [status, key, velocity] if status & 0xf0 == 0x90 && velocity > 0 => self.start(key, f64::from(velocity) / 127.0),
                [status, key, _] if status & 0xf0 == 0x80 || status & 0xf0 == 0x90 => self.stop(key),
                _ => {}
            },
            _ => self.shared.take(event),
        }
    }
}

impl Plugin for Synth {
    type AudioProcessor<'a> = SynthAudio<'a>;
    type Shared<'a> = SynthShared;
    type MainThread<'a> = SynthMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&SynthShared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>()
            .register::<PluginParams>()
            .register::<PluginState>()
            .register::<PluginGui>();
    }
}

impl DefaultPluginFactory for Synth {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{INSTRUMENT, STEREO, SYNTHESIZER};
        PluginDescriptor::new("com.fasttrackstudio.test.synth", "FTS Test Synth")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([INSTRUMENT, SYNTHESIZER, STEREO])
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<SynthShared, PluginError> {
        Ok(SynthShared {
            level: Shared::new(0.5),
            octave: Shared::new(0.0),
        })
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, shared: &'a SynthShared) -> Result<SynthMain<'a>, PluginError> {
        Ok(SynthMain {
            shared,
            editor: Editor::default(),
        })
    }
}

impl<'a> PluginAudioProcessor<'a, SynthShared, SynthMain<'a>> for SynthAudio<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main: &mut SynthMain,
        shared: &'a SynthShared,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(SynthAudio {
            shared,
            rate: config.sample_rate,
            voice: None,
        })
    }

    fn process(&mut self, _process: Process, mut audio: Audio, events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let mut port = audio.output_port(0).ok_or(PluginError::Message("no output"))?;
        let mut channels = port.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
        for batch in events.input.batch() {
            for event in batch.events() {
                self.take(event);
            }
            let octave = self.shared.octave.get();
            for frame in batch.first_sample()..batch.next_batch_first_sample().unwrap_or(frames) {
                let value = match &mut self.voice {
                    Some(voice) => {
                        let value = sample(voice.key, octave, voice.amplitude, voice.t, self.rate);
                        voice.t += 1;
                        value
                    }
                    None => 0.0,
                };
                for channel in channels.iter_mut() {
                    channel[frame] = value;
                }
            }
        }
        Ok(ProcessStatus::Continue)
    }

    fn stop_processing(&mut self) {
        self.voice = None;
    }
}

impl PluginAudioProcessorParams for SynthAudio<'_> {
    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
    }
}

impl PluginAudioPortsImpl for SynthMain<'_> {
    fn count(&mut self, is_input: bool) -> u32 {
        if is_input { 0 } else { 1 }
    }

    fn get(&mut self, index: u32, is_input: bool, writer: &mut AudioPortInfoWriter) {
        if !is_input && index == 0 {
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

impl PluginNotePortsImpl for SynthMain<'_> {
    fn count(&mut self, is_input: bool) -> u32 {
        if is_input { 1 } else { 0 }
    }

    fn get(&mut self, index: u32, is_input: bool, writer: &mut NotePortInfoWriter) {
        if is_input && index == 0 {
            writer.set(&NotePortInfo {
                id: ClapId::new(0),
                name: b"notes",
                preferred_dialect: Some(NoteDialect::Clap),
                supported_dialects: NoteDialects::CLAP | NoteDialects::MIDI,
            });
        }
    }
}

impl PluginMainThreadParams for SynthMain<'_> {
    fn count(&mut self) -> u32 {
        2
    }

    fn get_info(&mut self, index: u32, info: &mut ParamInfoWriter) {
        let (id, name, min, max, default, flags) = match index {
            0 => (LEVEL, &b"Level"[..], 0.0, 1.0, 0.5, ParamInfoFlags::IS_AUTOMATABLE),
            1 => (
                OCTAVE,
                &b"Octave"[..],
                -2.0,
                2.0,
                0.0,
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
            min_value: min,
            max_value: max,
            default_value: default,
        });
    }

    fn get_value(&mut self, id: ClapId) -> Option<f64> {
        match id {
            LEVEL => Some(self.shared.level.get()),
            OCTAVE => Some(self.shared.octave.get()),
            _ => None,
        }
    }

    fn value_to_text(&mut self, id: ClapId, value: f64, writer: &mut ParamDisplayWriter) -> std::fmt::Result {
        match id {
            LEVEL => write!(writer, "{:.1} %", value * 100.0),
            OCTAVE => write!(writer, "{value:+.0} oct"),
            _ => Err(std::fmt::Error),
        }
    }

    fn text_to_value(&mut self, id: ClapId, text: &CStr) -> Option<f64> {
        let text = text.to_str().ok()?.trim();
        match id {
            LEVEL => text.trim_end_matches('%').trim().parse::<f64>().ok().map(|percent| percent / 100.0),
            OCTAVE => text.trim_end_matches("oct").trim().parse().ok(),
            _ => None,
        }
    }

    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        input.iter().for_each(|event| self.shared.take(event));
    }
}

impl PluginStateImpl for SynthMain<'_> {
    fn save(&mut self, output: &mut OutputStream) -> Result<(), PluginError> {
        common::save(output, TAG, &[self.shared.level.get(), self.shared.octave.get()])
    }

    fn load(&mut self, input: &mut InputStream) -> Result<(), PluginError> {
        let [level, octave] = common::load::<2>(input, TAG)?;
        self.shared.level.set(level);
        self.shared.octave.set(octave);
        Ok(())
    }
}

impl PluginGuiImpl for SynthMain<'_> {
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
        self.editor.show().map(|_| ())
    }

    fn hide(&mut self) -> Result<(), PluginError> {
        self.editor.hide()
    }
}

clack_export_entry!(SinglePluginEntry<Synth>);
