//! Hosting VST3 plug-ins: [`Vst3Host`] does `plugin_host::PluginHost`'s job
//! for the `vst3:` format, on the `vst3` bindings (MIT OR Apache-2.0,
//! generated from Steinberg's MIT-licensed SDK). Only an assembly depends
//! on it.
//!
//! - **Threads.** Every call VST3 makes on the main thread is made on one
//!   thread the host owns ([`main_thread`]); the rest of the engine calls
//!   the service from wherever it likes and waits for its answer.
//! - **Modules.** A bundle's library is loaded once, entered (`ModuleEntry`,
//!   `BundleEntry`, `InitDll`), its factory kept while anything it made
//!   lives, and left (`ModuleExit`…) after.
//! - **Finding plug-ins.** `.vst3` bundles under the folders, each class in
//!   the "Audio Module Class" category a plug-in, named `vst3:<class id>`
//!   ([`objects::class_id_text`]); its ports are its component's buses.
//!   Read in this process for now (the scan helper out of process is the
//!   next step, shared by every format).
//! - **An instance** is a component, its audio processor and its edit
//!   controller (one object or two, joined by their connection points), the
//!   controller kept in step with the component's state. Values are VST3's
//!   own normalized values; the plug-in prints and reads them. A value set
//!   goes to the controller at once, and to the component with its next
//!   block. Its state is the component's bytes and the controller's.
//! - **Editors.** A view is attached to a window of the host's
//!   ([`Setup::windows`], `plugin_host::EditorWindows`) at the size it asks,
//!   resized through its frame, and given a run loop on Linux (its timers
//!   and file descriptors, run on the main thread between jobs). A window
//!   a person closes lets go of its view.
//! - **Messages.** The host makes the messages and attribute lists a
//!   plug-in's two halves send each other (`IHostApplication::createInstance`:
//!   `IMessage`, `IAttributeList`; [`objects`]).
//! - **Reloading.** A rebuilt bundle is loaded from a copy in a folder of
//!   the host's own, removed once nothing is loaded from it
//!   (`reload_copy`).

// The bindings' enum constants are `c_int` on Windows and `c_uint`
// elsewhere: a cast that's a no-op here is needed there.
#![allow(clippy::unnecessary_cast)]

mod audio;
mod duplicates;
mod editor;
pub mod main_thread;
pub mod module;
pub mod objects;
mod reload_copy;

mod instance;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{
    Descriptor, EditorToken, EditorWindows, Format, Health, Instance, InstanceAction, InstanceId, Lifecycle, MainLoop, ParameterChange,
    PluginError, PluginHost, PluginId, ReloadError, ReloadReport, Reloading, ScanFailure, ScanReport, State,
};
use vst3::Steinberg::{TUID, Vst::IAudioProcessorTrait};

pub use crate::audio::Vst3Processor;
use crate::{
    editor::{Editor, RunLoop},
    instance::Made,
    main_thread::MainThread,
    module::Module,
    reload_copy::Copies,
};

/// How plug-ins are found out of process (`plugin-scan`): a scan of every
/// VST3 bundle, read by a helper.
pub type Finder = Arc<dyn Fn() -> ScanReport + Send + Sync>;

/// How the host is set up (by the assembly).
#[derive(Clone, Default)]
pub struct Setup {
    /// Every folder to look for `.vst3`s in, in order.
    pub folders: Vec<PathBuf>,
    /// Finding plug-ins out of process. `None` reads bundles in this
    /// process, where a plug-in that crashes while it's read takes the
    /// host with it (what a sandbox's child, reading its one bundle, does).
    pub find: Option<Finder>,
    /// Whether plug-ins' editors are made. Off, a request for one is
    /// `NoEditor`.
    pub editors: bool,
    /// The windows editors are shown in. `None` keeps an editor's view
    /// with no window (what a host with no display does).
    pub windows: Option<Arc<dyn EditorWindows>>,
    /// The process's main loop, where the host's main thread runs when
    /// set (macOS's, where views live); `None` gives it a thread of its own.
    pub main_loop: Option<Arc<dyn MainLoop>>,
    /// The engine renders offline: every plug-in is set up and processes in
    /// VST3's `kOffline` mode, as REAPER renders. Some choose other
    /// algorithms then (a clipper's oversampling, a dynamic EQ's detection):
    /// told `kRealtime` while REAPER said `kOffline`, the Coco mix's KClip3
    /// and keyed Pro-Q 4 came out 57 to 82 dB from REAPER's render.
    /// What a new instance is told; [`PluginHost::set_offline`] says otherwise for one.
    pub offline: bool,
}

/// How often the main thread runs open editors' timers and descriptors
/// when it has no job.
const EDITOR_TICK: Duration = Duration::from_millis(10);

/// What the host's main thread keeps. Instances are dropped before the
/// modules that made them (field order).
#[derive(Default)]
pub struct HostState {
    instances: BTreeMap<InstanceId, Hosted>,
    modules: BTreeMap<PathBuf, Rc<Module>>,
    found: BTreeMap<PluginId, (Descriptor, TUID)>,
    health: BTreeMap<PluginId, Health>,
    scanned: bool,
    /// A scan in the background is going ([`Vst3Host::begin_scan`]): what
    /// isn't found yet may still be, so a lookup doesn't wait on a scan
    /// of its own.
    scanning: bool,
    /// What open editors registered to be called (Linux's run loop).
    run_loop: Rc<RunLoop>,
}

/// One instance and where it is in its life.
struct Hosted {
    plugin: PluginId,
    /// The class it was made from, and the bundle (the original's path,
    /// after a reload too).
    class: TUID,
    bundle: PathBuf,
    /// Its editor while open. Dropped before `made` (field order).
    editor: Option<Editor>,
    /// Values for its sound's next block, once the graph has its sound.
    values: Option<rtrb::Producer<(u32, f64)>>,
    made: Made,
    lifecycle: Lifecycle,
    /// The main it runs wide, once it took it: what a remade one is given.
    main: Option<u16>,
}

/// The VST3 host. A clone is the same host.
#[derive(Clone)]
pub struct Vst3Host(Arc<Inner>);

struct Inner {
    setup: Setup,
    main: MainThread<HostState>,
    next: AtomicU64,
    /// The copies rebuilt bundles are loaded from.
    copies: Copies,
}

impl Vst3Host {
    pub fn new(setup: Setup) -> Vst3Host {
        let main = match (setup.windows.clone(), &setup.main_loop) {
            (windows, Some(main_loop)) => MainThread::adopted(main_loop.as_ref(), move |state| {
                if let Some(windows) = &windows {
                    tend_editors(state, windows.as_ref());
                }
            }),
            (Some(windows), None) => MainThread::start_idling("vst3 host", EDITOR_TICK, move |state| tend_editors(state, windows.as_ref())),
            (None, None) => MainThread::start("vst3 host"),
        };
        Vst3Host(Arc::new(Inner {
            setup,
            main,
            next: AtomicU64::new(1),
            copies: Copies::default(),
        }))
    }

    fn call<R: Send + 'static>(&self, job: impl FnOnce(&mut HostState) -> R + Send + 'static) -> R {
        self.0.main.call(job)
    }

    /// Scan these bundles only, adding what they hold to what's known.
    pub fn scan_bundles(&self, bundles: &[PathBuf]) -> ScanReport {
        let bundles = bundles.to_vec();
        self.call(move |state| scan_into(state, &bundles, false))
    }

    /// Scan these bundles as all there is: what a host for one plug-in (a
    /// sandbox's child, the scan's helper) knows.
    pub fn scan_only(&self, bundles: &[PathBuf]) -> ScanReport {
        let bundles = bundles.to_vec();
        self.call(move |state| scan_into(state, &bundles, true))
    }

    /// A scan in the background begins: from now until
    /// [`end_scan`](Self::end_scan), what it finds is added as it comes
    /// ([`adopt_some`](Self::adopt_some)), and a plug-in not found yet is
    /// [`PluginError::Scanning`] rather than a scan of its own.
    pub fn begin_scan(&self) {
        self.call(|state| state.scanning = true);
    }

    /// Part of a scan in the background: added to what's known.
    pub fn adopt_some(&self, found: ScanReport) -> ScanReport {
        self.call(move |state| adopt(state, found, false))
    }

    /// The scan in the background ended with all of `found`: it's what's
    /// known now.
    pub fn end_scan(&self, found: ScanReport) -> ScanReport {
        self.call(move |state| {
            state.scanning = false;
            adopt(state, found, true)
        })
    }

    /// Every VST3 plug-in, found the way the setup says.
    fn scan_all(&self) -> ScanReport {
        match &self.0.setup.find {
            Some(find) => {
                let found = find();
                self.call(move |state| adopt(state, found, true))
            }
            None => {
                let bundles = module::bundles_in(&self.0.setup.folders);
                self.call(move |state| scan_into(state, &bundles, true))
            }
        }
    }

    fn with_instance<R: Send + 'static>(
        &self,
        instance: InstanceId,
        job: impl FnOnce(&mut Hosted) -> Result<R, PluginError> + Send + 'static,
    ) -> Result<R, PluginError> {
        self.call(move |state| {
            job(state
                .instances
                .get_mut(&instance)
                .ok_or(PluginError::NoSuchInstance { id: instance })?)
        })
    }
}

/// Open editors' chores: their timers and descriptors, and letting go of
/// those whose window a person closed.
fn tend_editors(state: &mut HostState, windows: &dyn EditorWindows) {
    state.run_loop.run(Instant::now());
    for window in windows.closed() {
        for hosted in state.instances.values_mut() {
            if hosted.editor.as_ref().and_then(Editor::window) == Some(window) {
                hosted.editor = None;
                // Whatever was done in it is kept.
                hosted
                    .made
                    .told
                    .changes
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(ParameterChange::State);
            }
        }
    }
}

/// What's in `bundles`, added to what's known; `whole` (every folder was
/// read) replaces what was known.
fn scan_into(state: &mut HostState, bundles: &[PathBuf], whole: bool) -> ScanReport {
    let mut report = ScanReport::default();
    if whole {
        state.found.retain(|id, _| state.health.get(id).is_some_and(Health::is_blocked));
        state.scanned = true;
    }
    for bundle in bundles {
        match module_of(state, bundle) {
            Err(why) => report.failed.push(ScanFailure {
                path: bundle.display().to_string(),
                why,
            }),
            Ok(module) => describe_module(state, &module, &mut report),
        }
    }
    report
}

/// `bundle`'s module, loaded once.
fn module_of(state: &mut HostState, bundle: &Path) -> Result<Rc<Module>, String> {
    if let Some(module) = state.modules.get(bundle) {
        return Ok(Rc::clone(module));
    }
    let module = Rc::new(Module::load(bundle)?);
    state.modules.insert(bundle.to_path_buf(), Rc::clone(&module));
    Ok(module)
}

/// What a scan out of process found, as what's known (blocked ones kept
/// out, and kept for when they're let back in): all of it when `whole`,
/// otherwise added to it.
fn adopt(state: &mut HostState, mut found: ScanReport, whole: bool) -> ScanReport {
    if whole {
        state.found.retain(|id, _| state.health.get(id).is_some_and(Health::is_blocked));
        state.scanned = true;
    }
    let (kept, blocked): (Vec<Descriptor>, Vec<Descriptor>) = found
        .found
        .drain(..)
        .partition(|descriptor| !state.health.get(&descriptor.id).is_some_and(Health::is_blocked));
    found.blocked.extend(blocked.into_iter().map(|descriptor| descriptor.id));
    for descriptor in kept {
        match objects::class_id_of(&descriptor.id.id) {
            Some(class) => {
                keep(state, descriptor.clone(), class);
                found.found.push(descriptor);
            }
            None => found.failed.push(ScanFailure {
                path: descriptor.path.clone().unwrap_or_default(),
                why: format!("{} isn't a VST3 class id", descriptor.id),
            }),
        }
    }
    found
}

/// `descriptor` as what its id means, unless another bundle holding the
/// same class is to be kept over it ([`duplicates::preferred`]).
fn keep(state: &mut HostState, descriptor: Descriptor, class: TUID) {
    if let Some((kept, _)) = state.found.get(&descriptor.id)
        && !duplicates::preferred(&descriptor, kept)
    {
        return;
    }
    state.found.insert(descriptor.id.clone(), (descriptor, class));
}

fn describe_module(state: &mut HostState, module: &Rc<Module>, report: &mut ScanReport) {
    for class in module.classes().into_iter().filter(module::Class::is_plugin) {
        let id = PluginId::new(Format::Vst3, objects::class_id_text(&class.id));
        if state.health.get(&id).is_some_and(Health::is_blocked) {
            report.blocked.push(id);
            continue;
        }
        match Made::new(Rc::clone(module), &class.id) {
            Ok(made) => {
                let descriptor = Descriptor {
                    id: id.clone(),
                    name: class.name.clone(),
                    vendor: class.vendor.clone(),
                    version: class.version.clone(),
                    instrument: class.is_instrument() || (made.ports.midi_in && made.ports.audio_in.is_empty()),
                    ports: made.ports.clone(),
                    path: Some(module.bundle.display().to_string()),
                    host_extensions: Vec::new(),
                };
                keep(state, descriptor.clone(), class.id);
                report.found.push(descriptor);
            }
            Err(why) => report.failed.push(ScanFailure {
                path: module.bundle.display().to_string(),
                why: format!("{id}: {why}"),
            }),
        }
    }
}

impl PluginHost for Vst3Host {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        if !formats.contains(&Format::Vst3) {
            return ScanReport::default();
        }
        self.scan_all()
    }

    fn plugins(&self) -> Vec<Descriptor> {
        self.call(|state| state.found.values().map(|(descriptor, _)| descriptor.clone()).collect())
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        if id.format != Format::Vst3 {
            return Err(PluginError::NoSuchPlugin { id: id.to_string() });
        }
        let (scanned, scanning) = self.call(|state| (state.scanned, state.scanning));
        if !scanned && !scanning {
            self.scan_all();
        }
        self.call(move |state| match state.found.get(&id) {
            Some((descriptor, _)) => Ok(descriptor.clone()),
            None if state.scanning => Err(PluginError::Scanning { id: id.to_string() }),
            None => Err(PluginError::NoSuchPlugin { id: id.to_string() }),
        })
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        if let Health::Blocked { why } = self.health(id.clone()) {
            return Err(PluginError::Blocked { id: id.to_string(), why });
        }
        let descriptor = self.describe(id.clone())?;
        let instance = InstanceId(self.0.next.fetch_add(1, Ordering::Relaxed));
        let offline = self.0.setup.offline;
        self.call(move |state| {
            if let Some(Health::Blocked { why }) = state.health.get(&id) {
                return Err(PluginError::Blocked {
                    id: id.to_string(),
                    why: why.clone(),
                });
            }
            let failed = |why: String| PluginError::LoadFailed { id: id.to_string(), why };
            let bundle = PathBuf::from(descriptor.path.clone().unwrap_or_default());
            let class = state
                .found
                .get(&id)
                .map(|(_, class)| *class)
                .ok_or(PluginError::NoSuchPlugin { id: id.to_string() })?;
            let module = module_of(state, &bundle).map_err(failed)?;
            let mut made = Made::new(module, &class).map_err(failed)?;
            made.offline = offline;
            state.instances.insert(
                instance,
                Hosted {
                    plugin: id,
                    class,
                    bundle,
                    editor: None,
                    values: None,
                    made,
                    lifecycle: Lifecycle::Inactive,
                    main: None,
                },
            );
            Ok(instance)
        })
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.call(move |state| {
            let hosted = state
                .instances
                .remove(&instance)
                .ok_or(PluginError::NoSuchInstance { id: instance })?;
            if hosted.lifecycle.is_processing() {
                // SAFETY: a live processor, stopped before its component goes.
                unsafe { hosted.made.processor.setProcessing(0) };
            }
            if matches!(hosted.lifecycle, Lifecycle::Active { .. } | Lifecycle::Processing { .. }) {
                hosted.made.deactivate();
            }
            Ok(())
        })
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.with_instance(instance, move |hosted| {
            Ok(Instance {
                id: instance,
                plugin: hosted.plugin.clone(),
                lifecycle: hosted.lifecycle.clone(),
                latency: hosted.made.latency(),
                tail: hosted.made.tail(),
                editor: hosted.editor.as_ref().map(|editor| editor.token),
            })
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.with_instance(action.instance(), move |hosted| {
            let next = hosted.lifecycle.apply(&action)?;
            match action {
                InstanceAction::Activate { rate, max_frames, .. } => {
                    hosted.made.activate(rate, max_frames).map_err(|why| PluginError::LoadFailed {
                        id: hosted.plugin.to_string(),
                        why,
                    })?
                }
                InstanceAction::Deactivate { .. } => hosted.made.deactivate(),
                // SAFETY: a live, active processor.
                InstanceAction::StartProcessing { .. } => unsafe {
                    hosted.made.processor.setProcessing(1);
                },
                // SAFETY: a live processor that is processing.
                InstanceAction::StopProcessing { .. } => unsafe {
                    hosted.made.processor.setProcessing(0);
                },
            }
            hosted.lifecycle = next;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.with_instance(instance, |hosted| {
            Ok(hosted.made.parameters.iter().map(|(_, parameter)| parameter.clone()).collect())
        })
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.with_instance(instance, move |hosted| Ok(hosted.made.value(known(hosted, &parameter)?)))
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.with_instance(instance, move |hosted| {
            let id = known(hosted, &parameter)?;
            let value = on_its_step(hosted, id, value);
            hosted.made.set_value(id, value);
            if let Some(values) = hosted.values.as_mut() {
                // A full queue drops it: the controller has it, and the next
                // value set or state loaded carries it to the component.
                let _ = values.push((id, value.get()));
            }
            Ok(())
        })
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        self.with_instance(instance, move |hosted| {
            let id = known(hosted, &parameter)?;
            Ok(hosted.made.value_text(id, value).unwrap_or_else(|| format!("{:.2}", value.get())))
        })
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        self.with_instance(instance, move |hosted| {
            let id = known(hosted, &parameter)?;
            hosted.made.text_value(id, &text).ok_or(PluginError::UnreadableValue { text })
        })
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.with_instance(instance, |hosted| {
            let mut told = hosted.made.told.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(std::mem::take(&mut *told))
        })
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.with_instance(instance, |hosted| Ok(hosted.made.save()))
    }

    /// Its buses arranged `channels` wide where it takes that (inactive
    /// only), as REAPER arranges a plug-in's on a track of that many.
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        self.with_instance(instance, move |hosted| {
            if !matches!(hosted.lifecycle, Lifecycle::Inactive) {
                return Err(PluginError::AlreadyActive);
            }
            if hosted.made.set_main_channels(channels) {
                hosted.main = Some(channels);
            }
            Ok(hosted.made.ports.clone())
        })
    }

    /// `kOffline` or `kRealtime`, from its next activation.
    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        self.with_instance(instance, move |hosted| {
            if !matches!(hosted.lifecycle, Lifecycle::Inactive) {
                return Err(PluginError::AlreadyActive);
            }
            hosted.made.offline = offline;
            Ok(())
        })
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.with_instance(instance, move |hosted| {
            hosted.made.load(&state).map_err(|why| PluginError::BadState { why })?;
            // The loaded values, to the sound too (its component has them
            // from the state; the controller's own may differ).
            if let Some(values) = hosted.values.as_mut() {
                send_all(&hosted.made, values);
            }
            Ok(())
        })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        let (editors, windows) = (self.0.setup.editors, self.0.setup.windows.clone());
        self.call(move |state| {
            let hosted = state
                .instances
                .get_mut(&instance)
                .ok_or(PluginError::NoSuchInstance { id: instance })?;
            if let Some(editor) = &hosted.editor {
                return Ok(editor.token);
            }
            if !editors {
                return Err(PluginError::NoEditor);
            }
            let view = hosted.made.view().ok_or(PluginError::NoEditor)?;
            let editor = Editor::open(
                view,
                EditorToken(instance.0),
                hosted.plugin.to_string(),
                windows.as_ref(),
                &state.run_loop,
            )?;
            let token = editor.token;
            hosted.editor = Some(editor);
            Ok(token)
        })
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.with_instance(instance, |hosted| hosted.editor.take().map(drop).ok_or(PluginError::EditorClosed))
    }

    fn health(&self, id: PluginId) -> Health {
        self.call(move |state| state.health.get(&id).cloned().unwrap_or_default())
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        self.call(move |state| {
            let health = if blocked {
                Health::Blocked {
                    why: "blocked by hand".into(),
                }
            } else {
                Health::Fine
            };
            state.health.insert(id, health);
            if !blocked {
                state.scanned = false;
            }
        });
    }
}

/// `value` on the nearest of parameter `id`'s steps, if it has steps: a
/// VST3 parameter of `stepCount` n is at `k / n`.
fn on_its_step(hosted: &Hosted, id: u32, value: Normalized) -> Normalized {
    let steps = hosted
        .made
        .parameters
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, parameter)| parameter.steps);
    match steps {
        Some(parameters::Steps::Count(count)) if count >= 2 => {
            let last = f64::from(count - 1);
            Normalized::new((value.get() * last).round() / last)
        }
        Some(parameters::Steps::Count(_) | parameters::Steps::Continuous) | None => value,
    }
}

/// The VST3 id of one of `hosted`'s parameters, or why not.
fn known(hosted: &Hosted, parameter: &ParameterId) -> Result<u32, PluginError> {
    instance::param_id(parameter)
        .filter(|id| hosted.made.parameters.iter().any(|(known, _)| known == id))
        .ok_or_else(|| PluginError::NoSuchParameter { id: parameter.clone() })
}

/// A rebuilt bundle under its instances: the bundle is copied (a library
/// once loaded stays loaded, so the new build needs another path) and each
/// instance made again from the copy, keeping its id, its state and its
/// lifecycle. One the new build refuses keeps the old, and so does every
/// one when the build can't be copied or loaded: the report says why for
/// each, and names no copy.
impl Reloading for Vst3Host {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let bundle = PathBuf::from(&path);
        let known = self.plugins().iter().any(|plugin| plugin.path.as_deref() == Some(path.as_str()));
        if !known {
            return Err(ReloadError::NotABundle { path });
        }
        let instances: Vec<InstanceId> = {
            let wanted = bundle.clone();
            self.call(move |state| {
                state
                    .instances
                    .iter()
                    .filter(|(_, hosted)| hosted.bundle == wanted)
                    .map(|(id, _)| *id)
                    .collect()
            })
        };
        if instances.is_empty() {
            return Err(ReloadError::NoInstances { path });
        }
        let copied = self.0.copies.copy(&bundle);
        let windows = self.0.setup.windows.clone();
        self.call(move |state| {
            let mut report = ReloadReport {
                path,
                copy: String::new(),
                instances: instances.len() as u32,
                reloaded: 0,
                failed: Vec::new(),
                state_bytes: 0,
            };
            let module = match copied.and_then(Module::load_copy) {
                Ok(module) => Rc::new(module),
                Err(why) => {
                    report.failed = instances.into_iter().map(|instance| (instance, why.clone())).collect();
                    return Ok(report);
                }
            };
            report.copy = module.bundle.display().to_string();
            for instance in instances {
                match remake(state, instance, &module, windows.as_ref()) {
                    Ok(bytes) => {
                        report.reloaded += 1;
                        report.state_bytes += bytes;
                    }
                    Err(why) => report.failed.push((instance, why)),
                }
            }
            Ok(report)
        })
    }
}

/// `instance` made again from `module`, with its state and lifecycle (an
/// open editor opened again, in a new window).
fn remake(
    state: &mut HostState,
    instance: InstanceId,
    module: &Rc<Module>,
    windows: Option<&Arc<dyn EditorWindows>>,
) -> Result<u64, String> {
    let hosted = state.instances.get_mut(&instance).ok_or("gone")?;
    let saved = hosted.made.save();
    let mut made = Made::new(Rc::clone(module), &hosted.class)?;
    made.offline = hosted.made.offline;
    made.load(&saved)?;
    if let Some(channels) = hosted.main {
        made.set_main_channels(channels);
    }
    if let Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames } = hosted.lifecycle {
        made.activate(rate, max_frames)?;
    }
    if hosted.lifecycle.is_processing() {
        // SAFETY: a live, active processor.
        unsafe { made.processor.setProcessing(1) };
    }
    let reopen = hosted.editor.take().is_some();
    let old = std::mem::replace(&mut hosted.made, made);
    if hosted.lifecycle.is_processing() {
        // SAFETY: the old processor, stopped before it goes.
        unsafe { old.processor.setProcessing(0) };
    }
    if !matches!(hosted.lifecycle, Lifecycle::Inactive | Lifecycle::Crashed { .. }) {
        old.deactivate();
    }
    if reopen {
        let title = hosted.plugin.to_string();
        hosted.editor = hosted
            .made
            .view()
            .and_then(|view| Editor::open(view, EditorToken(instance.0), title, windows, &state.run_loop).ok());
    }
    Ok(saved.0.len() as u64)
}

/// Values set on the control side, waiting for the sound's next block.
const VALUES: usize = 1024;

impl Vst3Host {
    /// The sound of `instance`, as its own type: refused unless it's
    /// active. A second sound takes the values from the first.
    pub fn processor(&self, instance: InstanceId, rate: f32) -> Result<Vst3Processor, PluginError> {
        self.with_instance(instance, move |hosted| {
            let (Lifecycle::Active { max_frames, .. } | Lifecycle::Processing { max_frames, .. }) = hosted.lifecycle else {
                return Err(PluginError::NotActive);
            };
            let (mut producer, consumer) = rtrb::RingBuffer::new(VALUES);
            // The component hears values only as it processes: every value
            // the controller holds goes with the first block.
            send_all(&hosted.made, &mut producer);
            hosted.values = Some(producer);
            Ok(Vst3Processor::new(audio::Making {
                processor: audio::AudioHalf(hosted.made.processor.clone()),
                ports: hosted.made.ports.clone(),
                parameters: hosted.made.parameters.iter().map(|(id, _)| *id).collect(),
                values: consumer,
                max_frames,
                rate: f64::from(rate),
                latency: hosted.made.latency().0,
                offline: hosted.made.offline,
                midi: hosted.made.midi_mapping(),
            }))
        })
    }
}

/// An instance's sound, as every format's host gives it.
impl plugin_audio::PluginSound for Vst3Host {
    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn processor::Processor>, PluginError> {
        Ok(Box::new(self.processor(instance, rate)?))
    }
}

/// Every parameter's value as the controller holds it, onto `values` (as
/// many as fit).
fn send_all(made: &Made, values: &mut rtrb::Producer<(u32, f64)>) {
    for (id, _) in &made.parameters {
        if values.push((*id, made.value(*id).get())).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
