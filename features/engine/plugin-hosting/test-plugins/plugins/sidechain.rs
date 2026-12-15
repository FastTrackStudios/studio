//! A CLAP effect for tests of a plug-in's sidechain: a stereo main input
//! and a stereo sidechain input; its output is its main input plus
//! [`KEY_GAIN`] times its sidechain, so a test reads both apart.
#![allow(unsafe_code)]

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl,
};
use clack_plugin::prelude::*;

/// How much of the sidechain is in the output.
const KEY_GAIN: f32 = 10.0;

pub struct SidechainPlugin;

pub struct SidechainShared;

impl PluginShared<'_> for SidechainShared {}

pub struct SidechainMain;

impl<'a> PluginMainThread<'a, SidechainShared> for SidechainMain {}

pub struct SidechainAudio;

impl Plugin for SidechainPlugin {
    type AudioProcessor<'a> = SidechainAudio;
    type Shared<'a> = SidechainShared;
    type MainThread<'a> = SidechainMain;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&SidechainShared>) {
        builder.register::<PluginAudioPorts>();
    }
}

impl DefaultPluginFactory for SidechainPlugin {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{AUDIO_EFFECT, STEREO};
        PluginDescriptor::new("com.fasttrackstudio.test.sidechain", "FTS Test Sidechain")
            .with_vendor("FastTrackStudio")
            .with_version("1.0.0")
            .with_features([AUDIO_EFFECT, STEREO])
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<SidechainShared, PluginError> {
        Ok(SidechainShared)
    }

    fn new_main_thread<'a>(_host: HostMainThreadHandle<'a>, _shared: &'a SidechainShared) -> Result<SidechainMain, PluginError> {
        Ok(SidechainMain)
    }
}

impl PluginAudioPortsImpl for SidechainMain {
    fn count(&mut self, is_input: bool) -> u32 {
        if is_input { 2 } else { 1 }
    }

    fn get(&mut self, index: u32, is_input: bool, writer: &mut AudioPortInfoWriter) {
        let (name, flags): (&[u8], AudioPortFlags) = match (index, is_input) {
            (0, _) => (b"main", AudioPortFlags::IS_MAIN),
            (1, true) => (b"sidechain", AudioPortFlags::empty()),
            _ => return,
        };
        writer.set(&AudioPortInfo {
            id: ClapId::new(index),
            name,
            channel_count: 2,
            flags,
            port_type: Some(AudioPortType::STEREO),
            in_place_pair: None,
        });
    }
}

impl<'a> PluginAudioProcessor<'a, SidechainShared, SidechainMain> for SidechainAudio {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main: &mut SidechainMain,
        _shared: &'a SidechainShared,
        _config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(SidechainAudio)
    }

    fn process(&mut self, _process: Process, mut audio: Audio, _events: Events) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count() as usize;
        let mut sum = [[0.0f32; 4096]; 2];
        let frames = frames.min(sum[0].len());
        for (port, gain) in [(0, 1.0), (1, KEY_GAIN)] {
            let Some(input) = audio.input_port(port) else { continue };
            let channels = input.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
            for (channel, sum) in sum.iter_mut().enumerate() {
                if let Some(samples) = channels.channel(channel as u32) {
                    for (sum, sample) in sum[..frames].iter_mut().zip(samples) {
                        *sum += gain * sample;
                    }
                }
            }
        }
        let mut output = audio.output_port(0).ok_or(PluginError::Message("no output"))?;
        let mut channels = output.channels()?.into_f32().ok_or(PluginError::Message("not f32"))?;
        for (channel, sum) in sum.iter().enumerate() {
            if let Some(samples) = channels.channel_mut(channel as u32) {
                samples[..frames].copy_from_slice(&sum[..frames]);
            }
        }
        Ok(ProcessStatus::Continue)
    }
}

clack_export_entry!(SinglePluginEntry<SidechainPlugin>);
