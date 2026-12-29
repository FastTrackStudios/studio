//! Hosting CLAP plug-ins: [`ClapHost`] does `plugin_host::PluginHost`'s
//! job (and `Reloading`'s) for the `clap:` format, and gives each
//! instance's sound as a `processor::Processor` ([`ClapHost::processor`])
//! for the assembly to put in the graph. Only an assembly depends on it.
//!
//! **Threads, as CLAP states them.** Every main-thread call is made on one
//! thread the host owns ([`main_thread`]); every audio-thread call is made
//! inside the processor's `process` (`audio`); the rest of the engine calls
//! the service from wherever it likes and waits for the main thread's
//! answer. A plug-in's requests from any thread (a callback, a flush, a
//! restart, a new latency or tail) raise flags the main thread answers
//! between jobs; nothing calls back into a plug-in from inside one of its
//! own calls. `thread-check` answers truthfully: the main thread is the
//! host's, an audio thread is one running a hosted block.
//!
//! **Parameters.** A value set while the instance is inactive goes in
//! through `params.flush` on the main thread at once. While it's active it
//! goes on a lock-free queue to the audio thread with the clock position it
//! lands on ([`ClapHost::set_value_at`]; the service's `set_value` is "the
//! next block's first frame"), and becomes a `CLAP_EVENT_PARAM_VALUE` on
//! that frame. What the plug-in changes itself (its editor, its gestures)
//! comes back as [`plugin_host::ParameterChange`]s, from `flush` or from a
//! block's output events ([`PluginHost::changes`]).
//!
//! **Latency and tail** are asked where CLAP says (latency on the main
//! thread at activation, after a state load and when it says it changed;
//! tail on the audio thread after each block) and reported on
//! [`plugin_host::Instance`]. A plug-in that asks to restart is restarted
//! when no processor holds it; one that does keeps running and its new
//! latency is reported: the graph rebuilds the node to take it.
//!
//! **Scanning runs out of process** ([`scan`], the `clap-scan` helper): a
//! plug-in that crashes or hangs while it's read is blocked, with why, and
//! the scan carries on. **Instances run in this process**: a plug-in that
//! crashes in `process`, `activate` or its editor takes the engine with it,
//! as a native call of the engine's own would. A block a plug-in says
//! failed is caught: it's silenced and reported crashed. Sandboxing would
//! need each instance in a process of its own with its audio in shared
//! memory, a block handed over and waited for each cycle (a wake-up both
//! ways inside the block's deadline), events and state serialised across,
//! and the editor's window parented across processes: what Bitwig does,
//! and not built here.
//!
//! **Editors.** CLAP's `gui` extension. With windows to put them in
//! ([`Setup::editors`]' [`EditorWindows`](plugin_host::EditorWindows)), an
//! editor is embedded in a window of the host's at the size it asks for,
//! follows its `request_resize`, and is let go of when a person closes the
//! window; a plug-in that can't be embedded opens its own floating window
//! when `floating` allows it. With neither, `NoEditor`. On macOS a plug-in's
//! window must be made on the process's main thread (AppKit), which this
//! host's own main thread is not: there editors wait for that. The test
//! plug-ins' editors draw nothing.

mod audio;
pub mod fts;
mod handlers;
mod instance;
mod link;
pub mod main_thread;
// The VST3 host's, compiled here too: no library is both hosts' to hold it.
#[path = "../../vst3-host/src/reload_copy.rs"]
mod reload_copy;
pub mod scan;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Lifecycle, ParameterChange, PluginError, PluginHost,
    PluginId, ReloadError, ReloadReport, Reloading, ScanFailure, ScanReport, State,
};
use processor::Processor;

pub use crate::{audio::HostedProcessor, instance::ClapInstance, link::ParameterIn};
use crate::{
    audio::Making,
    link::{Link, QUEUE},
    main_thread::MainThread,
    reload_copy::Copies,
    scan::Helper,
};

/// How the host is set up: worked out by the assembly from the app's
/// configuration (`studio-config`), handed in as values.
#[derive(Clone, Default)]
pub struct Setup {
    /// Every folder to look for `.clap`s in, in order: the configured ones
    /// and the platform's (`studio_config::Config::plugin_folders`).
    pub folders: Vec<PathBuf>,
    /// The scan's helper (`clap-scan`). `None` scans in this process, where
    /// a plug-in that crashes while it's read takes the host with it.
    pub helper: Option<PathBuf>,
    /// Whether plug-ins' editors may open, and the windows they're put in
    /// ([`crate`]'s notes).
    pub editors: main_thread::Editors,
    /// The engine's actions, offered to plug-ins (`host-actions/1`). `None`
    /// offers the extension with none (only the `timeline` topic).
    pub actions: Option<Arc<dyn clap_extensions::host::HostActions>>,
    /// The engine renders offline (a bounce, a test): every plug-in is set
    /// to CLAP's offline render mode once made, so it may do a block's
    /// work with no deadline.
    pub offline: bool,
}

/// The CLAP host. A clone is the same host; dropping the last clone (and
/// every processor it gave) stops its main thread, which deactivates and
/// destroys what's left there.
#[derive(Clone)]
pub struct ClapHost(Arc<Inner>);

/// What every clone of a [`ClapHost`] shares.
pub struct Inner {
    setup: Setup,
    main: MainThread,
    links: Mutex<BTreeMap<InstanceId, Arc<Link>>>,
    found: Mutex<BTreeMap<PluginId, Descriptor>>,
    scanned: AtomicBool,
    /// A scan in the background is going ([`ClapHost::begin_scan`]): a
    /// plug-in not found yet is [`PluginError::Scanning`], not a scan of
    /// its own.
    scanning: AtomicBool,
    next: AtomicU64,
    /// The copies rebuilt bundles are loaded from.
    copies: Copies,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl std::ops::Deref for ClapHost {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl ClapHost {
    pub fn new(setup: Setup) -> ClapHost {
        ClapHost(Arc::new(Inner {
            main: MainThread::start(setup.editors.clone(), setup.actions.clone(), setup.offline),
            setup,
            links: Mutex::default(),
            found: Mutex::default(),
            scanned: AtomicBool::new(false),
            scanning: AtomicBool::new(false),
            next: AtomicU64::new(1),
            copies: Copies::default(),
        }))
    }

    fn link(&self, instance: InstanceId) -> Result<Arc<Link>, PluginError> {
        lock(&self.links)
            .get(&instance)
            .cloned()
            .ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn parameter(&self, instance: InstanceId, parameter: &ParameterId) -> Result<(Arc<Link>, u32, Parameter), PluginError> {
        let link = self.link(instance)?;
        let (id, described) = link
            .find(parameter)
            .ok_or_else(|| PluginError::NoSuchParameter { id: parameter.clone() })?;
        Ok((link, id, described))
    }

    /// The sound of `instance`, for the graph: refused unless it's active
    /// and no other processor holds it. Its blocks are as long as the
    /// activation's longest.
    pub fn processor(&self, instance: InstanceId) -> Result<Box<dyn Processor>, PluginError> {
        Ok(Box::new(self.sound(instance)?))
    }

    /// [`processor`](Self::processor), as its own type.
    pub fn sound(&self, instance: InstanceId) -> Result<HostedProcessor, PluginError> {
        let back = self.main.sender();
        let making = self.main.call(move |state| {
            let fts = Arc::clone(&state.hosted(instance)?.fts);
            let given = state.give_audio(instance)?;
            let (sender, receiver) = architect::rt::commands::<ParameterIn>(QUEUE);
            for value in &given.waiting {
                if sender.send(*value).is_ok() && value.at == 0 {
                    given.link.immediate.store(true, Ordering::Release);
                }
            }
            let (producer, consumer) = rtrb::RingBuffer::new(QUEUE);
            *lock(&given.link.queue) = Some(sender);
            lock(&given.link.changes).from_audio = Some(consumer);
            Ok::<_, PluginError>(Making {
                instance,
                audio: given.audio,
                swap_in: given.swap_in,
                swap_out: given.swap_out,
                link: given.link,
                ports: given.ports,
                max_frames: given.max_frames,
                values: receiver,
                changes: producer,
                tail: given.tail,
                clap_notes: given.clap_notes,
                fts,
                back,
            })
        })?;
        Ok(HostedProcessor::new(making))
    }

    /// Set `parameter` to `value` from clock position `at` on: on that
    /// frame of the block it falls in (the next block's first frame if
    /// it's already past). While the instance is inactive, at once.
    pub fn set_value_at(&self, instance: InstanceId, parameter: ParameterId, value: Normalized, at: u64) -> Result<(), PluginError> {
        let (link, id, described) = self.parameter(instance, &parameter)?;
        let value = ParameterIn {
            id,
            value: described.plain(value),
            at,
            automated: false,
        };
        if link.send(value) {
            link.remember(id, value.value);
            return Ok(());
        }
        self.main.call(move |state| state.set_inactive_or_hold(instance, value))
    }

    /// Values and changes dropped because a queue was full, for `instance`.
    pub fn dropped(&self, instance: InstanceId) -> Result<u64, PluginError> {
        Ok(self.link(instance)?.dropped.load(Ordering::Relaxed))
    }

    fn blocked(&self) -> BTreeMap<PluginId, Health> {
        self.main.call(|state| state.health.clone())
    }

    fn scan_clap(&self) -> ScanReport {
        self.scan_bundles_into(&scan::bundles_in(&self.setup.folders), true)
    }

    /// Scan these bundles only, adding what they hold to what's known.
    pub fn scan_bundles(&self, bundles: &[PathBuf]) -> ScanReport {
        self.scan_bundles_into(bundles, false)
    }

    /// Scan these bundles as all there is: what a host for one plug-in (a
    /// sandbox's child) knows, with no folder scanned later.
    pub fn scan_only(&self, bundles: &[PathBuf]) -> ScanReport {
        self.scan_bundles_into(bundles, true)
    }

    /// The folders it looks for `.clap`s in, in order: what a scan
    /// elsewhere reads for it.
    #[must_use]
    pub fn folders(&self) -> &[PathBuf] {
        &self.setup.folders
    }

    /// A scan in the background begins: from now until
    /// [`end_scan`](Self::end_scan), what it finds is added as it comes
    /// ([`adopt_some`](Self::adopt_some)), and a plug-in not found yet is
    /// [`PluginError::Scanning`] rather than a scan of its own (which would
    /// hold whoever asked for the whole scan).
    pub fn begin_scan(&self) {
        self.scanning.store(true, Ordering::Release);
    }

    /// Part of a scan in the background: added to what's known.
    pub fn adopt_some(&self, found: ScanReport) -> ScanReport {
        self.adopt(found, false)
    }

    /// The scan in the background ended with all of `found`: it's what's
    /// known now.
    pub fn end_scan(&self, found: ScanReport) -> ScanReport {
        let found = self.adopt(found, true);
        self.scanning.store(false, Ordering::Release);
        found
    }

    /// What a scan elsewhere found, taken in (blocked plug-ins left out);
    /// `whole` (every folder was read) replaces what was known.
    fn adopt(&self, mut report: ScanReport, whole: bool) -> ScanReport {
        let health = self.blocked();
        let (kept, blocked): (Vec<Descriptor>, Vec<Descriptor>) = report
            .found
            .drain(..)
            .filter(|descriptor| descriptor.id.format == Format::Clap)
            .partition(|descriptor| !health.get(&descriptor.id).is_some_and(Health::is_blocked));
        report.blocked.extend(blocked.into_iter().map(|descriptor| descriptor.id));
        report.found = kept;
        let mut found = lock(&self.found);
        if whole {
            found.retain(|id, _| id.format != Format::Clap || report.blocked.contains(id));
            self.scanned.store(true, Ordering::Release);
        }
        for descriptor in &report.found {
            found.insert(descriptor.id.clone(), descriptor.clone());
        }
        report
    }

    /// Scan `bundles`; `whole` (every folder was) replaces what was known.
    fn scan_bundles_into(&self, bundles: &[PathBuf], whole: bool) -> ScanReport {
        let health = self.blocked();
        let is_blocked = |id: &PluginId| health.get(id).is_some_and(Health::is_blocked);
        let results = match &self.setup.helper {
            Some(program) => scan::scan(&Helper { program: program.clone() }, bundles, &is_blocked),
            None => bundles
                .iter()
                .map(|bundle| (bundle.clone(), scan_here(bundle, &is_blocked)))
                .collect(),
        };
        let mut report = ScanReport::default();
        let mut crashed = Vec::new();
        for (bundle, found) in results {
            let path = bundle.display().to_string();
            for descriptor in found.descriptors {
                if !report.found.iter().any(|already| already.id == descriptor.id) {
                    report.found.push(descriptor);
                }
            }
            for (id, why) in found.failed {
                let why = id.map_or(why.clone(), |id| format!("{id}: {why}"));
                report.failed.push(ScanFailure { path: path.clone(), why });
            }
            for (id, why) in found.crashed {
                report.failed.push(ScanFailure {
                    path: path.clone(),
                    why: format!("{id}: {why}"),
                });
                crashed.push((id, why));
            }
            report.blocked.extend(found.skipped);
        }
        // A plug-in that crashes its scan would crash every scan: kept out.
        self.main.call(move |state| {
            for (id, why) in crashed {
                state.health.insert(id, Health::Blocked { why });
            }
        });
        let mut found = lock(&self.found);
        if whole {
            // A blocked plug-in keeps what was known of it, for when it's let back in.
            found.retain(|id, _| id.format != Format::Clap || report.blocked.contains(id));
            self.scanned.store(true, Ordering::Release);
        }
        for descriptor in &report.found {
            found.insert(descriptor.id.clone(), descriptor.clone());
        }
        report
    }

    /// What's known of `id`, scanning first if nothing has been (and no
    /// scan is going in the background).
    fn descriptor(&self, id: &PluginId) -> Result<Descriptor, PluginError> {
        if id.format != Format::Clap {
            return Err(PluginError::NoSuchPlugin { id: id.to_string() });
        }
        let scanning = self.scanning.load(Ordering::Acquire);
        if !self.scanned.load(Ordering::Acquire) && !scanning {
            self.scan_clap();
        }
        lock(&self.found).get(id).cloned().ok_or_else(|| {
            if scanning {
                PluginError::Scanning { id: id.to_string() }
            } else {
                PluginError::NoSuchPlugin { id: id.to_string() }
            }
        })
    }
}

/// A bundle read in this process (no helper): a crash here is the host's.
fn scan_here(bundle: &Path, blocked: &dyn Fn(&PluginId) -> bool) -> scan::Found {
    let mut found = scan::Found::default();
    match scan::helper::list(bundle) {
        Err(why) => found.failed.push((None, why)),
        Ok(listed) => {
            for plugin in listed {
                let id = PluginId::new(Format::Clap, plugin.id.clone());
                if blocked(&id) {
                    found.skipped.push(id);
                    continue;
                }
                match scan::helper::probe(bundle, &plugin.id) {
                    Ok(descriptor) => found.descriptors.push(descriptor),
                    Err(why) => found.failed.push((Some(id), why)),
                }
            }
        }
    }
    found
}

impl PluginHost for ClapHost {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        if formats.contains(&Format::Clap) {
            self.scan_clap()
        } else {
            ScanReport::default()
        }
    }

    fn plugins(&self) -> Vec<Descriptor> {
        lock(&self.found).values().cloned().collect()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        self.descriptor(&id)
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        if let Some(Health::Blocked { why }) = self.blocked().get(&id) {
            return Err(PluginError::Blocked {
                id: id.to_string(),
                why: why.clone(),
            });
        }
        let descriptor = self.descriptor(&id)?;
        let bundle = PathBuf::from(descriptor.path.ok_or_else(|| PluginError::NoSuchPlugin { id: id.to_string() })?);
        let instance = InstanceId(self.next.fetch_add(1, Ordering::Relaxed));
        let link = self.main.call(move |state| state.make(instance, id, &bundle))?;
        lock(&self.links).insert(instance, link);
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.main.call(move |state| state.release(instance))?;
        lock(&self.links).remove(&instance);
        Ok(())
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.main.call(move |state| {
            state.note_failure(instance);
            let hosted = state.hosted(instance)?;
            Ok(Instance {
                id: instance,
                plugin: hosted.plugin.clone(),
                lifecycle: hosted.lifecycle.clone(),
                latency: plugin_host::Latency(hosted.link.latency.load(Ordering::Acquire)),
                tail: hosted.link.tail(),
                editor: hosted.editor,
            })
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        let instance = action.instance();
        self.main.call(move |state| {
            state.note_failure(instance);
            let next = state.hosted(instance)?.lifecycle.apply(&action)?;
            match action {
                InstanceAction::Activate { rate, max_frames, .. } => state.activate(instance, rate, max_frames)?,
                InstanceAction::Deactivate { .. } => state.deactivate(instance)?,
                InstanceAction::StartProcessing { .. } => state.hosted(instance)?.link.run.store(true, Ordering::Release),
                InstanceAction::StopProcessing { .. } => state.hosted(instance)?.link.run.store(false, Ordering::Release),
            }
            state.hosted(instance)?.lifecycle = next;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        Ok(self.link(instance)?.parameters())
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        let (_, id, described) = self.parameter(instance, &parameter)?;
        let plain = self.main.call(move |state| state.value(instance, id))?;
        plain
            .map(|plain| described.normalize(plain))
            .ok_or(PluginError::NoSuchParameter { id: parameter })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.set_value_at(instance, parameter, value, 0)
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        let (_, id, described) = self.parameter(instance, &parameter)?;
        let plain = described.plain(value);
        let text = self.main.call(move |state| state.value_text(instance, id, plain))?;
        Ok(text.unwrap_or_else(|| described.text(plain)))
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        let (_, id, described) = self.parameter(instance, &parameter)?;
        let read = text.clone();
        let plain = self.main.call(move |state| state.text_value(instance, id, &read))?;
        let plain = plain
            .or_else(|| described.parse(&text).ok())
            .ok_or(PluginError::UnreadableValue { text })?;
        Ok(described.normalize(plain))
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        let link = self.link(instance)?;
        // Anything the main thread owes first (a flush it was asked for).
        let state_changed = self.main.call(move |state| {
            state.answer_requests();
            state.hosted(instance).map(|hosted| handlers::Notices::take(&hosted.notices.dirty))
        })?;
        let mut changes = link.take_changes();
        if state_changed {
            changes.push(ParameterChange::State);
        }
        Ok(changes)
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.main.call(move |state| state.save_state(instance)).map(State)
    }

    /// The configuration (`audio-ports-config`) whose main input has
    /// `channels` channels, its main output too where one has, selected.
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        self.main.call(move |state| state.set_main_channels(instance, channels))
    }

    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        self.main.call(move |state| state.set_offline(instance, offline))
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.main.call(move |host| host.load_state(instance, &state.0))
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.main.call(move |state| state.open_editor(instance))
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.main.call(move |state| state.close_editor(instance))
    }

    fn health(&self, id: PluginId) -> Health {
        self.blocked().remove(&id).unwrap_or_default()
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        self.main.call(move |state| {
            let health = if blocked {
                Health::Blocked {
                    why: "blocked by hand".into(),
                }
            } else {
                Health::Fine
            };
            state.health.insert(id, health);
        });
        if !blocked {
            // Let back in: read again at the next need, in case it was
            // left out of the last scan.
            self.scanned.store(false, Ordering::Release);
        }
    }
}

/// A rebuilt bundle swapped in under its instances: the bundle is copied
/// (a library once loaded stays loaded, so the new build must have another
/// path) and each instance made again from the copy, carrying its state,
/// lifecycle and id. One whose sound is in the graph keeps its processor:
/// the new build's audio half goes to it on a lock-free queue and takes
/// over at the next block, the transport running. A new build with other
/// ports, or one that refuses the state, is reported and the old one kept.
/// So is a bundle that can't be copied: the report says why for each
/// instance, and names no copy.
impl Reloading for ClapHost {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let bundle = PathBuf::from(&path);
        let known = lock(&self.found)
            .values()
            .any(|descriptor| descriptor.path.as_deref() == Some(path.as_str()));
        if !known {
            return Err(ReloadError::NotABundle { path });
        }
        let instances: Vec<InstanceId> = {
            let wanted = bundle.clone();
            self.main.call(move |state| {
                state
                    .instances
                    .iter()
                    .filter(|(_, hosted)| hosted.bundle == wanted && !hosted.released)
                    .map(|(id, _)| *id)
                    .collect()
            })
        };
        if instances.is_empty() {
            return Err(ReloadError::NoInstances { path });
        }
        let mut report = ReloadReport {
            path: path.clone(),
            copy: String::new(),
            instances: instances.len() as u32,
            reloaded: 0,
            failed: Vec::new(),
            state_bytes: 0,
        };
        let copied = match self.copies.copy(&bundle) {
            Ok(copied) => copied,
            Err(why) => {
                report.failed = instances.into_iter().map(|instance| (instance, why.clone())).collect();
                return Ok(report);
            }
        };
        let copy = copied.bundle().to_path_buf();
        report.copy = copy.display().to_string();
        for instance in instances {
            let from = copy.clone();
            let original = bundle.clone();
            let swapped = self.main.call(move |state| reload_one(state, instance, &from, &original));
            match swapped {
                Ok((link, bytes)) => {
                    lock(&self.links).insert(instance, link);
                    report.reloaded += 1;
                    report.state_bytes += bytes;
                }
                Err(why) => report.failed.push((instance, why)),
            }
        }
        self.main.call(move |state| state.keep_copy(copied));
        Ok(report)
    }
}

fn reload_one(state: &mut main_thread::State, instance: InstanceId, copy: &Path, original: &Path) -> Result<(Arc<Link>, u64), String> {
    let hosted = state.hosted(instance).map_err(|why| why.to_string())?;
    if hosted.out {
        // Its sound is in the graph: the new build goes in under it.
        let link = Arc::clone(&hosted.link);
        let saved = state.save_state(instance).map_err(|why| why.to_string())?;
        state.swap_in(instance, copy, &saved)?;
        return Ok((link, saved.len() as u64));
    }
    let (plugin, lifecycle) = (hosted.plugin.clone(), hosted.lifecycle.clone());
    let editor = hosted.editor.is_some();
    let saved = state.save_state(instance).map_err(|why| why.to_string())?;
    if editor {
        let _ = state.close_editor(instance);
    }
    state.release(instance).map_err(|why| why.to_string())?;
    let link = state.make(instance, plugin, copy).map_err(|why| why.to_string())?;
    if !saved.is_empty() {
        state.load_state(instance, &saved).map_err(|why| why.to_string())?;
    }
    if let Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames } = lifecycle {
        state.activate(instance, rate, max_frames).map_err(|why| why.to_string())?;
    }
    let hosted = state.hosted(instance).map_err(|why| why.to_string())?;
    hosted.bundle = original.to_path_buf();
    hosted.link.run.store(lifecycle.is_processing(), Ordering::Release);
    hosted.lifecycle = lifecycle;
    if editor {
        let _ = state.open_editor(instance);
    }
    Ok((link, saved.len() as u64))
}

/// Its instances' sound, as every format's host gives it.
impl plugin_audio::PluginSound for ClapHost {
    fn sound(&self, instance: InstanceId, _rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        self.processor(instance)
    }
}

/// Each instance's track's timeline, offered to its plug-in as
/// `host-timeline/1`, and the plug-in's claim of its playback.
impl plugin_host::TimelineFeed for ClapHost {
    fn set_timeline(&self, instance: InstanceId, timeline: Option<plugin_host::TrackTimeline>) -> Result<(), PluginError> {
        self.main.call(move |state| {
            state.hosted(instance)?.fts.set_timeline(timeline.as_ref());
            Ok(())
        })
    }

    fn playback_claimed(&self, instance: InstanceId) -> Result<bool, PluginError> {
        self.main.call(move |state| Ok(state.hosted(instance)?.fts.playback_claimed()))
    }
}
