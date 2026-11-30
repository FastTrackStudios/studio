//! A plug-in host for tests, with two made-up plug-ins and behaviour: an
//! instance moves by the contract's lifecycle rule, its values are kept,
//! its state is its values as bytes, and a test can crash it. One is
//! "hosted" (`clap:com.example.gain`), one built in (`fts:test-tone`): to a
//! caller they look the same, which is the point. It keeps the same
//! promises as a real host (`plugin-host-conformance`).

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use parameters::{Normalized, Parameter, ParameterId, Taper, Unit};
use plugin_host::{
    AudioPort, Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, PluginError, PluginHost,
    PluginId, Ports, ReloadError, ReloadReport, Reloading, ScanReport, State, Tail,
};

/// The made-up gain effect, as a CLAP would be.
pub fn gain() -> PluginId {
    PluginId::new(Format::Clap, "com.example.gain")
}

/// The made-up tone instrument, as one of Studio's own.
pub fn tone() -> PluginId {
    PluginId::new(Format::BuiltIn, "test-tone")
}

fn stereo(name: &str) -> AudioPort {
    AudioPort {
        name: name.into(),
        channels: 2,
        main: true,
    }
}

struct Made {
    descriptor: Descriptor,
    parameters: Vec<Parameter>,
    latency: Latency,
    tail: Tail,
}

fn made() -> Vec<Made> {
    vec![
        Made {
            descriptor: Descriptor {
                id: gain(),
                name: "Gain".into(),
                vendor: "Example".into(),
                version: "1.0.0".into(),
                instrument: false,
                ports: Ports {
                    audio_in: vec![stereo("in")],
                    audio_out: vec![stereo("out")],
                    ..Ports::default()
                },
                path: Some("/usr/lib/clap/example-gain.clap".into()),
            },
            parameters: vec![
                Parameter::new(0, "Gain", Unit::Decibels, -60.0, 12.0, 0.0),
                Parameter::toggle(1, "Invert", false),
            ],
            latency: Latency(0),
            tail: Tail::None,
        },
        Made {
            descriptor: Descriptor {
                id: tone(),
                name: "Test Tone".into(),
                vendor: "FastTrackStudio".into(),
                version: "0.1.0".into(),
                instrument: true,
                ports: Ports {
                    audio_out: vec![stereo("out")],
                    midi_in: true,
                    ..Ports::default()
                },
                path: None,
            },
            parameters: vec![
                Parameter::new("pitch", "Pitch", Unit::Hertz, 20.0, 20_000.0, 440.0).with_taper(Taper::Logarithmic),
                Parameter::choice("wave", "Wave", &["Sine", "Square", "Saw"]),
            ],
            latency: Latency(64),
            tail: Tail::Frames(4_800),
        },
    ]
}

struct Running {
    instance: Instance,
    values: BTreeMap<ParameterId, Normalized>,
}

#[derive(Default)]
struct Inner {
    scanned: Vec<Descriptor>,
    instances: BTreeMap<InstanceId, Running>,
    health: BTreeMap<PluginId, Health>,
    next: u64,
}

/// The host. Locks only its own state; nothing waits.
pub struct FakeHost {
    plugins: Vec<Made>,
    inner: Mutex<Inner>,
}

impl Default for FakeHost {
    fn default() -> Self {
        FakeHost {
            plugins: made(),
            inner: Mutex::default(),
        }
    }
}

impl FakeHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// The instance crashed: it never runs again, and its plug-in's health
    /// counts it.
    pub fn crash(&self, instance: InstanceId, why: &str) -> Result<(), PluginError> {
        let mut inner = self.lock();
        let running = inner
            .instances
            .get_mut(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        running.instance.lifecycle = Lifecycle::Crashed { why: why.into() };
        let plugin = running.instance.plugin.clone();
        let health = inner.health.get(&plugin).cloned().unwrap_or_default().after_crash(why);
        inner.health.insert(plugin, health);
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Nothing that holds it can panic halfway through a change.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn made(&self, id: &PluginId) -> Result<&Made, PluginError> {
        self.plugins
            .iter()
            .find(|made| made.descriptor.id == *id)
            .ok_or_else(|| PluginError::NoSuchPlugin { id: id.to_string() })
    }

    fn parameter(&self, instance: InstanceId, parameter: &ParameterId) -> Result<Parameter, PluginError> {
        let plugin = self.instance(instance)?.plugin;
        self.made(&plugin)?
            .parameters
            .iter()
            .find(|candidate| candidate.id == *parameter)
            .cloned()
            .ok_or_else(|| PluginError::NoSuchParameter { id: parameter.clone() })
    }

    fn with_running<T>(&self, instance: InstanceId, f: impl FnOnce(&mut Running) -> Result<T, PluginError>) -> Result<T, PluginError> {
        let mut inner = self.lock();
        let running = inner
            .instances
            .get_mut(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        f(running)
    }
}

/// A state is each value as its parameter's place and its bits.
fn encode(parameters: &[Parameter], values: &BTreeMap<ParameterId, Normalized>) -> State {
    let mut bytes = Vec::new();
    for (n, parameter) in parameters.iter().enumerate() {
        if let Some(value) = values.get(&parameter.id) {
            bytes.extend((n as u32).to_le_bytes());
            bytes.extend(value.get().to_le_bytes());
        }
    }
    State(bytes)
}

fn decode(parameters: &[Parameter], state: &State) -> Result<BTreeMap<ParameterId, Normalized>, PluginError> {
    let bad = |why: &str| PluginError::BadState { why: why.into() };
    if state.0.len() % 12 != 0 {
        return Err(bad("not whole values"));
    }
    state
        .0
        .chunks_exact(12)
        .map(|chunk| {
            let (place, bits) = chunk.split_at(4);
            let place = u32::from_le_bytes(place.try_into().expect("four bytes")) as usize;
            let value = f64::from_le_bytes(bits.try_into().expect("eight bytes"));
            let parameter = parameters.get(place).ok_or_else(|| bad("a parameter it doesn't have"))?;
            let value = Normalized::try_from(value).map_err(|_| bad("a value out of range"))?;
            Ok((parameter.id.clone(), value))
        })
        .collect()
}

impl PluginHost for FakeHost {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        let mut inner = self.lock();
        let mut report = ScanReport::default();
        for made in self.plugins.iter().filter(|made| formats.contains(&made.descriptor.id.format)) {
            let id = &made.descriptor.id;
            if inner.health.get(id).is_some_and(Health::is_blocked) {
                report.blocked.push(id.clone());
            } else {
                report.found.push(made.descriptor.clone());
            }
        }
        for found in &report.found {
            if !inner.scanned.contains(found) {
                inner.scanned.push(found.clone());
            }
        }
        report
    }

    fn plugins(&self) -> Vec<Descriptor> {
        self.lock().scanned.clone()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        self.made(&id).map(|made| made.descriptor.clone())
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        let made = self.made(&id)?;
        let mut inner = self.lock();
        if let Some(Health::Blocked { why }) = inner.health.get(&id) {
            return Err(PluginError::Blocked {
                id: id.to_string(),
                why: why.clone(),
            });
        }
        inner.next += 1;
        let instance = InstanceId(inner.next);
        let values = made
            .parameters
            .iter()
            .map(|parameter| (parameter.id.clone(), parameter.default_position()))
            .collect();
        inner.instances.insert(
            instance,
            Running {
                instance: Instance {
                    id: instance,
                    plugin: id,
                    lifecycle: Lifecycle::Inactive,
                    latency: made.latency,
                    tail: made.tail,
                    editor: None,
                },
                values,
            },
        );
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.lock()
            .instances
            .remove(&instance)
            .map(|_| ())
            .ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.with_running(instance, |running| Ok(running.instance.clone()))
    }

    fn execute(&self, instance: InstanceId, action: InstanceAction) -> Result<(), PluginError> {
        self.with_running(instance, |running| {
            running.instance.lifecycle = running.instance.lifecycle.apply(&action)?;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        let plugin = self.instance(instance)?.plugin;
        Ok(self.made(&plugin)?.parameters.clone())
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.parameter(instance, &parameter)?;
        self.with_running(instance, |running| {
            running
                .values
                .get(&parameter)
                .copied()
                .ok_or(PluginError::NoSuchParameter { id: parameter.clone() })
        })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        let described = self.parameter(instance, &parameter)?;
        // On a step, as the plug-in would hold it.
        let value = described.normalize(described.plain(value));
        self.with_running(instance, |running| {
            running.values.insert(parameter, value);
            Ok(())
        })
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        let described = self.parameter(instance, &parameter)?;
        Ok(described.text(described.plain(value)))
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        let described = self.parameter(instance, &parameter)?;
        let plain = described.parse(&text).map_err(|_| PluginError::UnreadableValue { text })?;
        Ok(described.normalize(plain))
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        let parameters = self.parameters(instance)?;
        self.with_running(instance, |running| Ok(encode(&parameters, &running.values)))
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        let parameters = self.parameters(instance)?;
        let values = decode(&parameters, &state)?;
        self.with_running(instance, |running| {
            running.values.extend(values);
            Ok(())
        })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.with_running(instance, |running| {
            let token = *running.instance.editor.get_or_insert(EditorToken(instance.0));
            Ok(token)
        })
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.with_running(instance, |running| {
            running.instance.editor.take().map(|_| ()).ok_or(PluginError::EditorClosed)
        })
    }

    fn health(&self, id: PluginId) -> Health {
        self.lock().health.get(&id).cloned().unwrap_or_default()
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        let health = if blocked {
            Health::Blocked {
                why: "blocked by hand".into(),
            }
        } else {
            Health::Fine
        };
        self.lock().health.insert(id, health);
    }
}

/// A reload makes each instance again from its own state: the values and
/// lifecycle are what they were, which is all a fake build can change.
impl Reloading for FakeHost {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let plugins: Vec<PluginId> = self
            .plugins
            .iter()
            .filter(|made| made.descriptor.path.as_deref() == Some(path.as_str()))
            .map(|made| made.descriptor.id.clone())
            .collect();
        if plugins.is_empty() {
            return Err(ReloadError::NotABundle { path });
        }
        let instances: Vec<InstanceId> = self
            .lock()
            .instances
            .values()
            .filter(|running| plugins.contains(&running.instance.plugin))
            .map(|running| running.instance.id)
            .collect();
        if instances.is_empty() {
            return Err(ReloadError::NoInstances { path });
        }
        let mut report = ReloadReport {
            copy: format!("{path}.reloaded"),
            path,
            instances: instances.len() as u32,
            reloaded: 0,
            failed: Vec::new(),
            state_bytes: 0,
        };
        for instance in instances {
            let carried = self.save_state(instance).and_then(|state| {
                report.state_bytes += state.0.len() as u64;
                self.load_state(instance, state)
            });
            match carried {
                Ok(()) => report.reloaded += 1,
                Err(why) => report.failed.push((instance, why.to_string())),
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_counts_against_the_plugin_and_the_third_blocks_it() {
        let host = FakeHost::new();
        for n in 1..=3 {
            let instance = host.instantiate(gain()).unwrap();
            host.crash(instance, "boom").unwrap();
            assert_eq!(host.execute(instance, InstanceAction::StartProcessing), Err(PluginError::Crashed { why: "boom".into() }));
            assert_eq!(host.health(gain()).is_blocked(), n == 3);
        }
        assert!(matches!(host.instantiate(gain()), Err(PluginError::Blocked { .. })));
        assert_eq!(host.health(tone()), Health::Fine, "another plug-in is untouched");
    }

    #[test]
    fn a_state_from_elsewhere_is_refused() {
        let host = FakeHost::new();
        let instance = host.instantiate(tone()).unwrap();
        assert!(matches!(host.load_state(instance, State(vec![1, 2, 3])), Err(PluginError::BadState { .. })));
    }
}
