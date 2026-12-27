//! Every format's host and the sandbox behind one `plugin_host::PluginHost`
//! and one `plugin_audio::PluginSound`: what an app's `effect_making::Hosting`
//! holds, so a CLAP, VST3, AU or sandboxed plug-in is a block in a Signal
//! chain by the same path.
//!
//! - **Which host:** each plug-in's format has its in-process host
//!   ([`Setup::formats`]); [`plugin_host::place`] says whether an instance
//!   runs there or in the sandbox, from the plug-in, the choice made for it
//!   ([`Placing`]) and what this router hosts for ([`Setup::purpose`]). One
//!   that would be sandboxed where the sandbox can't take its format runs in
//!   the engine, and says why ([`PlacedBecause::NoSandbox`]).
//! - **Instances** get the router's own ids, each kept with the host that
//!   made it, so two hosts' ids never meet.
//! - **Finding plug-ins** is each format host's (their scans run out of
//!   process); the sandbox finds nothing of its own.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use parameters::{Normalized, Parameter, ParameterId};
use plugin_audio::PluginSound;
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, ParameterChange, Placed, PlacedBecause, Placement,
    Placing, PluginError, PluginHost, PluginHostRef, PluginId, Purpose, ReloadError, ReloadReport, Reloading, ReloadingRef, ScanReport,
    State, place,
};
use processor::Processor;

/// A host and its sound: one format's in the engine, or the sandbox.
#[derive(Clone)]
pub struct Backend {
    pub host: PluginHostRef,
    pub sound: Arc<dyn PluginSound>,
    /// Swapping rebuilt bundles in, where it can.
    pub reloading: Option<ReloadingRef>,
    /// Giving its instances their track's timeline, where its format can.
    pub feed: Option<plugin_host::TimelineFeedRef>,
}

/// The sandbox, and the formats it can host so far.
#[derive(Clone)]
pub struct Sandbox {
    pub backend: Backend,
    pub formats: Vec<Format>,
}

/// What the router routes between (the assembly says).
pub struct Setup {
    pub formats: Vec<(Format, Backend)>,
    pub sandbox: Option<Sandbox>,
    pub purpose: Purpose,
}

/// Where an instance was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    InProcess(Format),
    Sandboxed,
}

/// The router. A clone is the same router.
#[derive(Clone)]
pub struct PluginRouter(Arc<Inner>);

struct Inner {
    setup: Setup,
    chosen: Mutex<BTreeMap<PluginId, Placement>>,
    instances: Mutex<BTreeMap<InstanceId, (Made, InstanceId)>>,
    next: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PluginRouter {
    pub fn new(setup: Setup) -> PluginRouter {
        PluginRouter(Arc::new(Inner {
            setup,
            chosen: Mutex::default(),
            instances: Mutex::default(),
            next: AtomicU64::new(1),
        }))
    }

    fn format_backend(&self, format: Format) -> Option<&Backend> {
        self.0
            .setup
            .formats
            .iter()
            .find(|(of, _)| *of == format)
            .map(|(_, backend)| backend)
    }

    fn backend_of(&self, made: Made) -> Result<&Backend, PluginError> {
        match made {
            Made::InProcess(format) => self.format_backend(format),
            Made::Sandboxed => self.0.setup.sandbox.as_ref().map(|sandbox| &sandbox.backend),
        }
        .ok_or_else(|| PluginError::NoSuchPlugin { id: format!("{made:?}") })
    }

    fn host_for(&self, id: &PluginId) -> Result<&Backend, PluginError> {
        self.format_backend(id.format)
            .ok_or_else(|| PluginError::NoSuchPlugin { id: id.to_string() })
    }

    /// The backend that made `instance`, and its id there.
    fn route(&self, instance: InstanceId) -> Result<(&Backend, InstanceId), PluginError> {
        let (made, inner) = *lock(&self.0.instances)
            .get(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        Ok((self.backend_of(made)?, inner))
    }

    /// Where `plugin` runs here: [`place`], then whether the sandbox can.
    fn placed(&self, plugin: &Descriptor, purpose: Purpose) -> Placed {
        let chosen = lock(&self.0.chosen).get(&plugin.id).copied();
        let placed = place(plugin, chosen, purpose);
        if placed.placement == Placement::InProcess {
            return placed;
        }
        let why = match &self.0.setup.sandbox {
            None => "this app runs no sandbox".to_string(),
            Some(sandbox) if !sandbox.formats.contains(&plugin.id.format) => {
                format!("its sandbox doesn't host {} plug-ins yet", plugin.id.format.prefix())
            }
            Some(_) => return placed,
        };
        Placed {
            placement: Placement::InProcess,
            because: PlacedBecause::NoSandbox { why },
        }
    }
}

impl PluginHost for PluginRouter {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        let mut report = ScanReport::default();
        for (format, backend) in self.0.setup.formats.iter().filter(|(format, _)| formats.contains(format)) {
            let found = backend.host.scan(vec![*format]);
            report.found.extend(found.found);
            report.failed.extend(found.failed);
            report.blocked.extend(found.blocked);
        }
        report
    }

    fn plugins(&self) -> Vec<Descriptor> {
        self.0
            .setup
            .formats
            .iter()
            .flat_map(|(_, backend)| backend.host.plugins())
            .collect()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        self.host_for(&id)?.host.describe(id)
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        let plugin = self.describe(id.clone())?;
        let made = match self.placed(&plugin, self.0.setup.purpose).placement {
            Placement::InProcess => Made::InProcess(id.format),
            Placement::Sandboxed => Made::Sandboxed,
        };
        let inner = self.backend_of(made)?.host.instantiate(id)?;
        let instance = InstanceId(self.0.next.fetch_add(1, Ordering::Relaxed));
        lock(&self.0.instances).insert(instance, (made, inner));
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.release(inner)?;
        lock(&self.0.instances).remove(&instance);
        Ok(())
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        let (backend, inner) = self.route(instance)?;
        Ok(Instance {
            id: instance,
            ..backend.host.instance(inner)?
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        let (backend, inner) = self.route(action.instance())?;
        let action = match action {
            InstanceAction::Activate { rate, max_frames, .. } => InstanceAction::Activate {
                instance: inner,
                rate,
                max_frames,
            },
            InstanceAction::Deactivate { .. } => InstanceAction::Deactivate { instance: inner },
            InstanceAction::StartProcessing { .. } => InstanceAction::StartProcessing { instance: inner },
            InstanceAction::StopProcessing { .. } => InstanceAction::StopProcessing { instance: inner },
        };
        backend.host.execute(action)
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.parameters(inner)
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.value(inner, parameter)
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.set_value(inner, parameter, value)
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.value_text(inner, parameter, value)
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.text_value(inner, parameter, text)
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.changes(inner)
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.save_state(inner)
    }

    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.set_main_channels(inner, channels)
    }

    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.set_offline(inner, offline)
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.load_state(inner, state)
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.open_editor(inner)
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.host.close_editor(inner)
    }

    /// The worse of what its format's host and the sandbox know (a crash
    /// in a sandbox counts against the plug-in, wherever it runs next).
    fn health(&self, id: PluginId) -> Health {
        let sandboxed = self.0.setup.sandbox.as_ref().map(|sandbox| sandbox.backend.host.health(id.clone()));
        let here = self
            .host_for(&id)
            .map(|backend| backend.host.health(id.clone()))
            .unwrap_or_default();
        match sandboxed {
            Some(sandboxed) if sandboxed != Health::Fine => sandboxed,
            _ => here,
        }
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        if let Some(sandbox) = &self.0.setup.sandbox {
            sandbox.backend.host.set_blocked(id.clone(), blocked);
        }
        if let Ok(backend) = self.host_for(&id) {
            backend.host.set_blocked(id, blocked);
        }
    }
}

impl PluginSound for PluginRouter {
    fn offline_failure(&self, instance: InstanceId) -> Option<std::sync::Arc<std::sync::atomic::AtomicU64>> {
        let (backend, inner) = self.route(instance).ok()?;
        backend.sound.offline_failure(inner)
    }

    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.sound.sound(inner, rate)
    }

    fn offline_sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.sound.offline_sound(inner, rate)
    }
}

/// Each backend that reloads is asked; the first that has instances of
/// the bundle answers.
impl Reloading for PluginRouter {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let sandbox = self.0.setup.sandbox.iter().map(|sandbox| &sandbox.backend);
        let mut refused = ReloadError::NotABundle { path: path.clone() };
        for reloading in self
            .0
            .setup
            .formats
            .iter()
            .map(|(_, backend)| backend)
            .chain(sandbox)
            .filter_map(|backend| backend.reloading.as_ref())
        {
            match reloading.reload(path.clone()) {
                Ok(report) => return Ok(report),
                Err(ReloadError::NotABundle { .. }) => {}
                Err(other) => refused = other,
            }
        }
        Err(refused)
    }
}

impl Placing for PluginRouter {
    fn placement(&self, id: PluginId, purpose: Purpose) -> Result<Placed, PluginError> {
        Ok(self.placed(&self.describe(id)?, purpose))
    }

    fn set_placement(&self, id: PluginId, placement: Placement) -> Result<(), PluginError> {
        if id.format.is_built_in() && placement == Placement::Sandboxed {
            return Err(PluginError::LoadFailed {
                id: id.to_string(),
                why: "Studio's own effects run in the engine".into(),
            });
        }
        lock(&self.0.chosen).insert(id, placement);
        Ok(())
    }
}

/// The timeline goes to the host that made the instance; a host whose
/// format has no way to give it takes nothing and claims nothing.
impl plugin_host::TimelineFeed for PluginRouter {
    fn set_timeline(&self, instance: InstanceId, timeline: Option<plugin_host::TrackTimeline>) -> Result<(), PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.feed.as_ref().map_or(Ok(()), |feed| feed.set_timeline(inner, timeline))
    }

    fn playback_claimed(&self, instance: InstanceId) -> Result<bool, PluginError> {
        let (backend, inner) = self.route(instance)?;
        backend.feed.as_ref().map_or(Ok(false), |feed| feed.playback_claimed(inner))
    }
}

#[cfg(test)]
mod tests;
