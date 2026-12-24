//! JSFX as plug-ins: [`JsfxHost`] is a `plugin_host::PluginHost` for
//! `js:` ids (a JSFX's path under an `Effects` folder, as a REAPER project
//! names it) and a `plugin_audio::PluginSound` for their instances.
//!
//! - **Finding them** reads each file's header through ysfx and compiles
//!   nothing: a scan of REAPER's folders lists hundreds quickly. Making an
//!   instance compiles its code (an error is [`PluginError::LoadFailed`]).
//! - **Parameters** are its sliders, in order, numbered by their slider
//!   (`slider1` is 0): a slot's k-th value is its k-th slider, as REAPER
//!   numbers a JSFX's parameters (and its envelopes).
//! - **State** is REAPER's own preset bytes ([`JsfxState`]: the slider
//!   line, a zero byte, what its `@serialize` wrote), as a project's
//!   `<JS` and `<JS_SER` blocks hold it. Loaded into an instance not yet
//!   started, its code's `@init` runs first and its `@serialize` reads it,
//!   then `@init` runs again when it starts: REAPER's order opening a
//!   project and starting to play.
//! - **In the engine**, never sandboxed: its code is compiled by EEL2 from
//!   the text of a file, not a library of someone else's, and it has no
//!   editor here (ysfx is built without graphics).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use parameters::{Normalized, Parameter, ParameterId, Steps, Unit};
use plugin_host::{
    AudioPort, Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, ParameterChange,
    PluginError, PluginHost, PluginId, Ports, ScanFailure, ScanReport, State, Tail,
};

use crate::{
    Header, Jsfx, JsfxState, Slider,
    folders::{self, Found},
};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A JSFX's parameters: its sliders' numbers and descriptions, in order.
pub(crate) type Sliders = Arc<Vec<(u32, Parameter)>>;

/// One instance: its effect (shared with its sound, once made), where it
/// is in its lifecycle, its sliders as parameters.
struct Hosted {
    plugin: PluginId,
    fx: Arc<Mutex<Jsfx>>,
    lifecycle: Lifecycle,
    parameters: Sliders,
    ports: Ports,
    /// A processor plays it.
    sounding: bool,
}

#[derive(Default)]
struct Held {
    found: BTreeMap<PluginId, (Descriptor, Found)>,
    blocked: BTreeSet<PluginId>,
    instances: BTreeMap<InstanceId, Hosted>,
    next: u64,
}

/// JSFX hosted in the engine, from `folders` (REAPER's `Effects` folders:
/// [`folders::standard`]). A clone is the same host.
#[derive(Clone)]
pub struct JsfxHost {
    folders: Arc<Vec<PathBuf>>,
    held: Arc<Mutex<Held>>,
}

impl JsfxHost {
    pub fn new(folders: Vec<PathBuf>) -> JsfxHost {
        JsfxHost {
            folders: Arc::new(folders),
            held: Arc::default(),
        }
    }

    /// Where it looks.
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// `id`'s description and file, found and remembered.
    fn find(&self, held: &mut Held, id: &PluginId) -> Result<(Descriptor, Found), PluginError> {
        if let Some(known) = held.found.get(id) {
            return Ok(known.clone());
        }
        let missing = || PluginError::NoSuchPlugin { id: id.to_string() };
        if id.format != Format::Js {
            return Err(missing());
        }
        let found = folders::find(&self.folders, &id.id).ok_or_else(missing)?;
        let header = Header::read(&found.file, Some(&found.folder)).map_err(|why| PluginError::LoadFailed {
            id: id.to_string(),
            why: why.to_string(),
        })?;
        let described = (descriptor(id.clone(), &header, &found), found);
        held.found.insert(id.clone(), described.clone());
        Ok(described)
    }

    fn with<T>(&self, instance: InstanceId, then: impl FnOnce(&mut Hosted) -> Result<T, PluginError>) -> Result<T, PluginError> {
        let mut held = lock(&self.held);
        let hosted = held
            .instances
            .get_mut(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        then(hosted)
    }

    /// Slider `id` of `instance`: its number and description.
    fn slider(&self, instance: InstanceId, id: &ParameterId) -> Result<(Arc<Mutex<Jsfx>>, u32, Parameter), PluginError> {
        self.with(instance, |hosted| {
            let ParameterId::Number(number) = id else {
                return Err(PluginError::NoSuchParameter { id: id.clone() });
            };
            let (_, parameter) = hosted
                .parameters
                .iter()
                .find(|(slider, _)| slider == number)
                .ok_or_else(|| PluginError::NoSuchParameter { id: id.clone() })?;
            Ok((Arc::clone(&hosted.fx), *number, parameter.clone()))
        })
    }
}

/// A JSFX as a plug-in: an effect of a stereo pair (REAPER runs it over its
/// track's channels; a channel it has no pin for passes through), keyed by
/// its inputs past the second when it has them, taking and giving MIDI.
fn descriptor(id: PluginId, header: &Header, found: &Found) -> Descriptor {
    let pair = |name: &str| AudioPort {
        name: name.into(),
        channels: 2,
        main: true,
    };
    let mut audio_in = vec![pair("main")];
    if header.inputs > 2 {
        audio_in.push(AudioPort {
            name: "sidechain".into(),
            channels: u16::try_from(header.inputs - 2)
                .unwrap_or(u16::MAX)
                .min(crate::MAX_CHANNELS as u16 - 2),
            main: false,
        });
    }
    Descriptor {
        name: if header.name.trim().is_empty() {
            id.id.clone()
        } else {
            header.name.clone()
        },
        id,
        vendor: header.author.clone(),
        version: String::new(),
        instrument: false,
        ports: Ports {
            audio_in,
            audio_out: vec![pair("main")],
            midi_in: true,
            midi_out: true,
        },
        path: Some(found.file.display().to_string()),
        host_extensions: Vec::new(),
    }
}

/// Decimals enough for a slider's step (0.1: one); two for one with none.
fn decimals(step: f64) -> u8 {
    if step > 0.0 && step.is_finite() {
        (-step.log10()).ceil().clamp(0.0, 6.0) as u8
    } else {
        2
    }
}

/// A slider as a parameter: its range low to high (one that's empty made
/// one wide), its default in it, a list of names as that many steps.
fn parameter(slider: &Slider) -> Parameter {
    let (min, max) = match slider.min.partial_cmp(&slider.max) {
        Some(std::cmp::Ordering::Less) => (slider.min, slider.max),
        Some(std::cmp::Ordering::Greater) => (slider.max, slider.min),
        _ => (slider.min, slider.min + 1.0),
    };
    let name = if slider.name.trim().is_empty() {
        format!("Slider {}", slider.index + 1)
    } else {
        slider.name.clone()
    };
    let unit = Unit::Number {
        decimals: if slider.is_enum { 0 } else { decimals(slider.step) },
    };
    let mut described = Parameter::new(slider.index, name, unit, min, max, slider.default.clamp(min, max));
    if slider.is_enum {
        described.steps = Steps::Count((max - min).round().max(1.0) as u32 + 1);
    }
    described.automatable = true;
    described
}

impl PluginHost for JsfxHost {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        let mut report = ScanReport::default();
        if !formats.contains(&Format::Js) {
            return report;
        }
        let mut held = lock(&self.held);
        for (id, found) in folders::all(&self.folders) {
            let id = PluginId::new(Format::Js, id);
            if held.blocked.contains(&id) {
                report.blocked.push(id);
                continue;
            }
            match Header::read(&found.file, Some(&found.folder)) {
                Ok(header) => {
                    let described = descriptor(id.clone(), &header, &found);
                    held.found.insert(id, (described.clone(), found));
                    report.found.push(described);
                }
                Err(why) => report.failed.push(ScanFailure {
                    path: found.file.display().to_string(),
                    why: why.to_string(),
                }),
            }
        }
        report
    }

    fn plugins(&self) -> Vec<Descriptor> {
        lock(&self.held).found.values().map(|(described, _)| described.clone()).collect()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        let mut held = lock(&self.held);
        self.find(&mut held, &id).map(|(described, _)| described)
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        let mut held = lock(&self.held);
        if held.blocked.contains(&id) {
            return Err(PluginError::Blocked {
                id: id.to_string(),
                why: "it's blocked".into(),
            });
        }
        let (described, found) = self.find(&mut held, &id)?;
        let fx = Jsfx::load(&found.file, Some(&found.folder), Some(&found.data())).map_err(|why| PluginError::LoadFailed {
            id: id.to_string(),
            why: why.to_string(),
        })?;
        let parameters = fx.sliders().iter().map(|slider| (slider.index, parameter(slider))).collect();
        held.next += 1;
        let instance = InstanceId(held.next);
        held.instances.insert(
            instance,
            Hosted {
                plugin: id,
                fx: Arc::new(Mutex::new(fx)),
                lifecycle: Lifecycle::Inactive,
                parameters: Arc::new(parameters),
                ports: described.ports,
                sounding: false,
            },
        );
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        lock(&self.held)
            .instances
            .remove(&instance)
            .map(|_| ())
            .ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.with(instance, |hosted| {
            Ok(Instance {
                id: instance,
                plugin: hosted.plugin.clone(),
                lifecycle: hosted.lifecycle.clone(),
                latency: Latency(lock(&hosted.fx).latency()),
                // Whether it rings on, and how long, only its code knows:
                // never put to sleep, as REAPER never puts one to sleep.
                tail: Tail::Infinite,
                editor: None,
            })
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.with(action.instance(), |hosted| {
            let next = hosted.lifecycle.apply(&action)?;
            if let InstanceAction::Activate { rate, max_frames, .. } = action {
                lock(&hosted.fx).start(f64::from(rate), max_frames);
            }
            hosted.lifecycle = next;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.with(instance, |hosted| {
            Ok(hosted.parameters.iter().map(|(_, parameter)| parameter.clone()).collect())
        })
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        let (fx, number, described) = self.slider(instance, &parameter)?;
        let value = lock(&fx).slider(number);
        Ok(described.normalize(value))
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        let (fx, number, described) = self.slider(instance, &parameter)?;
        lock(&fx).set_slider(number, described.plain(value));
        Ok(())
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        let (_, _, described) = self.slider(instance, &parameter)?;
        Ok(described.text(described.plain(value)))
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        let (_, _, described) = self.slider(instance, &parameter)?;
        described
            .parse(&text)
            .map(|plain| described.normalize(plain))
            .map_err(|_| PluginError::UnreadableValue { text })
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.with(instance, |_| Ok(Vec::new()))
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.with(instance, |hosted| Ok(State(lock(&hosted.fx).save().to_bytes())))
    }

    /// No layouts of its own: it keeps its ports.
    fn set_main_channels(&self, instance: InstanceId, _channels: u16) -> Result<Ports, PluginError> {
        let plugin = self.instance(instance)?.plugin;
        Ok(self.describe(plugin)?.ports)
    }

    /// A JSFX has no such mode.
    fn set_offline(&self, instance: InstanceId, _offline: bool) -> Result<(), PluginError> {
        self.with(instance, |hosted| match hosted.lifecycle {
            Lifecycle::Inactive => Ok(()),
            _ => Err(PluginError::AlreadyActive),
        })
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.with(instance, |hosted| {
            let state = JsfxState::from_bytes(&state.0);
            if lock(&hosted.fx).restore(&state) {
                Ok(())
            } else {
                Err(PluginError::BadState {
                    why: "its code didn't compile".into(),
                })
            }
        })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.with(instance, |_| Err(PluginError::NoEditor))
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.with(instance, |_| Err(PluginError::NoEditor))
    }

    fn health(&self, id: PluginId) -> Health {
        if lock(&self.held).blocked.contains(&id) {
            Health::Blocked {
                why: "it's blocked".into(),
            }
        } else {
            Health::Fine
        }
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        let mut held = lock(&self.held);
        if blocked {
            held.blocked.insert(id);
        } else {
            held.blocked.remove(&id);
        }
    }
}

impl JsfxHost {
    /// `instance`'s sound at `rate`: refused unless it's active and no
    /// other sound plays it.
    pub(crate) fn sound_of(&self, instance: InstanceId, rate: f64) -> Result<crate::sound::JsfxSound, PluginError> {
        self.with(instance, |hosted| {
            let (Lifecycle::Processing { max_frames, .. } | Lifecycle::Active { max_frames, .. }) = hosted.lifecycle else {
                return Err(PluginError::NotActive);
            };
            if hosted.sounding {
                return Err(PluginError::AlreadyProcessing);
            }
            hosted.sounding = true;
            Ok(crate::sound::JsfxSound::new(
                Arc::clone(&hosted.fx),
                &hosted.ports,
                Arc::clone(&hosted.parameters),
                rate,
                max_frames,
            ))
        })
    }
}

impl plugin_audio::PluginSound for JsfxHost {
    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn processor::Processor>, PluginError> {
        Ok(Box::new(self.sound_of(instance, f64::from(rate))?))
    }
}
