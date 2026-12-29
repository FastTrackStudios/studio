//! A hosted CLAP plug-in as `plugin_instance::PluginInstance`: what the
//! instruments' own hosting (`HostedPlugin`, the sampler's plug-in rig)
//! takes. It's the same host underneath ([`ClapHost`]): the instance, its
//! parameters and state through the service, its blocks through the
//! processor run by hand. [`ClapHost::loader`] is what the assembly hands
//! `plugin_instance::hosted::install_loader`.

use std::path::Path;

use ::audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::{Parameter, ParameterId};
use plugin_host::{InstanceAction, InstanceId, PluginHost};
use plugin_instance::{PluginDescriptor, PluginError, PluginEvents, PluginFormat, PluginInstance, PluginParamInfo};
use processor::{Format, Rig};
use time::{Block, SampleRate};

use crate::{ClapHost, HostedProcessor};

fn failed(why: plugin_host::PluginError) -> PluginError {
    PluginError::LoadFailed(why.to_string())
}

/// A running instance's sound, run by hand.
struct Running {
    sound: HostedProcessor,
    rig: Rig,
    max_frames: usize,
    rate: SampleRate,
    /// Clock position of the next block.
    at: u64,
}

/// One hosted CLAP instance, as a `PluginInstance`.
pub struct ClapInstance {
    host: ClapHost,
    instance: InstanceId,
    descriptor: PluginDescriptor,
    parameters: Vec<Parameter>,
    running: Option<Running>,
}

impl ClapInstance {
    fn parameter(&self, id: u32) -> Option<&Parameter> {
        self.parameters.iter().find(|parameter| parameter.id == ParameterId::Number(id))
    }

    fn stop(&mut self) {
        if self.running.take().is_some() {
            let instance = self.instance;
            let _ = self.host.execute(InstanceAction::StopProcessing { instance });
            let _ = self.host.execute(InstanceAction::Deactivate { instance });
        }
    }
}

impl Drop for ClapInstance {
    fn drop(&mut self) {
        self.stop();
        let _ = self.host.release(self.instance);
    }
}

impl ClapHost {
    /// An instance of the (first) plug-in in the bundle at `bundle`, which
    /// is scanned (out of process, as every scan) if it hasn't been.
    pub fn instantiate_bundle(&self, bundle: &Path) -> Result<InstanceId, plugin_host::PluginError> {
        let wanted = bundle.display().to_string();
        let known = |host: &ClapHost| {
            crate::lock(&host.found)
                .values()
                .find(|descriptor| descriptor.path.as_deref() == Some(wanted.as_str()))
                .map(|descriptor| descriptor.id.clone())
        };
        let id = match known(self) {
            Some(id) => id,
            None => {
                self.scan_bundles(&[bundle.to_path_buf()]);
                known(self).ok_or_else(|| plugin_host::PluginError::NoSuchPlugin { id: wanted.clone() })?
            }
        };
        self.instantiate(id)
    }

    /// `path` loaded as a `PluginInstance`: a `.clap` through this host;
    /// anything else as `plugin_instance::load_plugin` would.
    pub fn load(&self, path: &str) -> Result<Option<Box<dyn PluginInstance>>, PluginError> {
        if PluginFormat::from_path_or_name(path) != PluginFormat::Clap {
            return plugin_instance::load_plugin(path);
        }
        let instance = self.instantiate_bundle(Path::new(path)).map_err(failed)?;
        let made = self.instance(instance).map_err(failed)?;
        let described = self.describe(made.plugin.clone()).map_err(failed)?;
        let parameters = self.parameters(instance).map_err(failed)?;
        Ok(Some(Box::new(ClapInstance {
            host: self.clone(),
            instance,
            descriptor: PluginDescriptor {
                id: described.id.id,
                name: described.name,
                vendor: described.vendor,
                version: described.version,
                format: PluginFormat::Clap,
            },
            parameters,
            running: None,
        })))
    }

    /// [`load`](Self::load), boxed for `plugin_instance::hosted::install_loader`.
    pub fn loader(&self) -> Box<plugin_instance::hosted::Loader> {
        let host = self.clone();
        Box::new(move |path| host.load(path))
    }
}

impl PluginInstance for ClapInstance {
    fn descriptor(&self) -> PluginDescriptor {
        self.descriptor.clone()
    }

    fn params(&mut self) -> Vec<PluginParamInfo> {
        self.parameters
            .iter()
            .filter_map(|parameter| match parameter.id {
                ParameterId::Number(id) => Some(PluginParamInfo {
                    id,
                    name: parameter.name.clone(),
                    min: parameter.min,
                    max: parameter.max,
                    default: parameter.default,
                }),
                ParameterId::Name(_) => None,
            })
            .collect()
    }

    fn param_value(&mut self, id: u32) -> Option<f64> {
        let parameter = self.parameter(id)?;
        let value = self.host.value(self.instance, parameter.id.clone()).ok()?;
        Some(parameter.plain(value))
    }

    fn set_param_value(&mut self, id: u32, value: f64) -> bool {
        let Some(parameter) = self.parameter(id) else { return false };
        self.host
            .set_value(self.instance, parameter.id.clone(), parameter.normalize(value))
            .is_ok()
    }

    fn value_to_text(&mut self, id: u32, value: f64) -> Option<String> {
        let parameter = self.parameter(id)?;
        self.host
            .value_text(self.instance, parameter.id.clone(), parameter.normalize(value))
            .ok()
    }

    fn text_to_value(&mut self, id: u32, text: &str) -> Option<f64> {
        let parameter = self.parameter(id)?;
        let value = self.host.text_value(self.instance, parameter.id.clone(), text.to_string()).ok()?;
        Some(parameter.plain(value))
    }

    fn latency(&mut self) -> u32 {
        self.host.instance(self.instance).map_or(0, |instance| instance.latency.0)
    }

    fn prepare(&mut self, sample_rate: f64, block_size: u32) -> Result<(), PluginError> {
        self.stop();
        let instance = self.instance;
        let rate = sample_rate.round() as u32;
        let activate = InstanceAction::Activate {
            instance,
            rate,
            max_frames: block_size,
        };
        self.host
            .execute(activate)
            .map_err(|why| PluginError::ActivateFailed(why.to_string()))?;
        self.host
            .execute(InstanceAction::StartProcessing { instance })
            .map_err(|why| PluginError::ActivateFailed(why.to_string()))?;
        let sound = self
            .host
            .sound(instance)
            .map_err(|why| PluginError::ActivateFailed(why.to_string()))?;
        let format = Format {
            max_frames: block_size,
            channels: 2,
            events: 256,
        };
        let rig = Rig::new(&sound, &format);
        self.running = Some(Running {
            sound,
            rig,
            max_frames: block_size as usize,
            rate: SampleRate::constant(rate),
            at: 0,
        });
        Ok(())
    }

    fn is_prepared(&self) -> bool {
        self.running.is_some()
    }

    fn prepared_rate(&self) -> Option<f64> {
        self.running.as_ref().map(|running| f64::from(running.rate.hz()))
    }

    fn process_block(
        &mut self,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        events: &PluginEvents<'_>,
    ) -> Result<(), PluginError> {
        let frames = in_l.len().min(in_r.len()).min(out_l.len()).min(out_r.len());
        let at = self.running.as_ref().ok_or(PluginError::NotActivated)?.at;
        for (id, value) in events.params {
            if let Some(parameter) = self.parameter(*id) {
                let _ = self
                    .host
                    .set_value_at(self.instance, parameter.id.clone(), parameter.normalize(*value), at);
            }
        }
        let running = self.running.as_mut().ok_or(PluginError::NotActivated)?;
        if frames > running.max_frames {
            return Err(PluginError::BlockTooLarge);
        }
        running.rig.clear_inputs(frames as u32);
        if let Some(sound) = running.rig.input::<Audio>(0) {
            sound.channel_mut(0)[..frames].copy_from_slice(&in_l[..frames]);
            sound.channel_mut(1)[..frames].copy_from_slice(&in_r[..frames]);
        }
        let notes = match running.rig.input::<Midi>(0) {
            Some(notes) => Some(notes),
            None => running.rig.input::<Midi>(1),
        };
        if let Some(notes) = notes {
            for event in events.midi {
                let mut bytes = [0u8; 3];
                if event.message.encode(&mut bytes).is_some() {
                    notes.push(MidiEvent {
                        offset: event.offset.min(frames.saturating_sub(1) as u32),
                        bytes,
                        turn: None,
                    });
                }
            }
        }
        let block = Block::new(running.at, frames as u32, running.rate);
        running.rig.run(&mut running.sound, &block);
        running.at += frames as u64;
        if running.sound.failed() {
            return Err(PluginError::ProcessFailed("a block failed".into()));
        }
        let out = running.rig.output::<Audio>(0).ok_or(PluginError::NotActivated)?;
        out_l[..frames].copy_from_slice(&out.channel(0)[..frames]);
        out_r[..frames].copy_from_slice(&out.channel(1)[..frames]);
        Ok(())
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), PluginError> {
        self.host
            .load_state(self.instance, plugin_host::State(state.to_vec()))
            .map_err(failed)
    }

    fn save_state(&mut self) -> Result<Vec<u8>, PluginError> {
        self.host.save_state(self.instance).map(|state| state.0).map_err(failed)
    }

    fn open_gui(&mut self) -> Result<(), PluginError> {
        self.host.open_editor(self.instance).map(|_| ()).map_err(failed)
    }

    fn close_gui(&mut self) -> Result<(), PluginError> {
        self.host.close_editor(self.instance).map_err(failed)
    }

    fn deactivate(&mut self) {
        self.stop();
    }
}

impl std::fmt::Debug for ClapInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClapInstance")
            .field("instance", &self.instance)
            .field("plugin", &self.descriptor.id)
            .finish()
    }
}
