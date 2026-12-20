//! [`SandboxHost`]: plug-ins hosted one per child process, as the engine
//! sees them: a `plugin_host::PluginHost` and a `plugin_audio::PluginSound`
//! like any format's host, so a sandboxed plug-in is a block in a Signal
//! chain exactly as one in the engine is.
//!
//! - **Finding plug-ins** is the catalog's ([`Setup::catalog`]): the scan
//!   already runs out of process. Only instances run in children.
//! - **Each instance is a child** ([`Launch`]). Every call is one message
//!   and its answer ([`crate::wire`]); one that isn't answered within
//!   [`Setup::answer_within`] means the child hung: it's killed.
//! - **A child that ends unasked crashed**: its blocks pass dry from then
//!   on ([`crate::Watch::die`]), its instance reads `Crashed` with why, and
//!   its plug-in's health takes the crash (blocked at the third).

use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use parameters::{Normalized, Parameter, ParameterId};
use clap_extensions::{ExtError, host::HostActions};
use plugin_audio::PluginSound;
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, ParameterChange, PluginError,
    PluginHost, PluginHostRef, PluginId, ReloadError, ReloadReport, Reloading, ScanReport, State, Tail,
};
use processor::Processor;
use serde::de::DeserializeOwned;

use crate::{
    SandboxedProcessor, Watch,
    launch::{Launch, Process},
    region::{Region, Shape},
    wire::{self, Answer, Call, CallError, Called, Line, Reply, Request},
};

/// How often the watcher looks at a child.
const LOOK: Duration = Duration::from_millis(20);
/// How long a released child has to end before it's killed.
const GRACE: Duration = Duration::from_secs(2);

/// How the sandbox is set up (by the assembly).
pub struct Setup {
    /// Starts each child.
    pub launch: Arc<dyn Launch>,
    /// Finds and describes plug-ins (its scan runs out of process).
    pub catalog: PluginHostRef,
    /// How long the audio thread waits for a block.
    pub wait: Wait,
    /// How long a call waits for the child's answer before it's taken as
    /// hung.
    pub answer_within: Duration,
    /// Where block regions are made (a memory-backed folder where there is
    /// one).
    pub regions: PathBuf,
    /// The engine's actions, for plug-ins in children that call them
    /// (`host-actions/1`); `None` answers every call unsupported.
    pub actions: Option<Arc<dyn HostActions>>,
}

/// How long a block waits for its child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Played live: at most `deadline` (less if half a block is shorter),
    /// then the block passes dry.
    Live { deadline: Duration },
    /// Rendered offline (an export, a test): until the child is done, or it
    /// hasn't answered in [`Setup::answer_within`] and is taken as hung.
    Offline,
}

/// Plug-ins in children. A clone is the same host.
#[derive(Clone)]
pub struct SandboxHost(Arc<Inner>);

struct Inner {
    setup: Setup,
    children: Mutex<BTreeMap<InstanceId, Arc<Child>>>,
    health: Arc<Mutex<BTreeMap<PluginId, Health>>>,
    next: AtomicU64,
    regions: AtomicU64,
}

/// One child, as the host holds it.
struct Child {
    plugin: Descriptor,
    to: Arc<Mutex<Box<dyn Write + Send>>>,
    answers: Mutex<Receiver<Answer>>,
    process: Arc<Mutex<Box<dyn Process>>>,
    watch: Arc<Watch>,
    /// The region its blocks are served from, and at what rate, once the
    /// engine took its sound: what a reloaded child serves in its place.
    serving: Mutex<Option<(PathBuf, f32)>>,
    /// Why it ended, once it crashed.
    ended: Arc<Mutex<Option<String>>>,
    released: Arc<AtomicBool>,
    /// A call found it gone (hung and killed, or its pipe closed): no
    /// answer that turns up later is taken for another call's.
    gone: AtomicBool,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Child {
    /// Ask, and wait for the answer as long as the setup allows.
    fn ask<T: DeserializeOwned>(&self, request: &Request, within: Duration) -> Result<T, PluginError> {
        if let Some(why) = lock(&self.ended).clone() {
            return Err(PluginError::Crashed { why });
        }
        if self.gone.load(Ordering::Acquire) {
            return Err(PluginError::Crashed {
                why: "it stopped answering".into(),
            });
        }
        let answers = lock(&self.answers);
        if wire::send(&mut **lock(&self.to), request).is_err() {
            return Err(self.lost("its pipe broke"));
        }
        match answers.recv_timeout(within) {
            Ok(answer) => answer.map(|value| serde_json::from_value(value).expect("the child answers what was asked")),
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.process).kill();
                // Killed here, for not answering: that is why it's gone, not
                // how the kill ended it (a loaded machine may already see
                // it ended, by the signal this sent).
                Err(self.gone_because(format!("it didn't answer within {} ms", within.as_millis())))
            }
            Err(RecvTimeoutError::Disconnected) => Err(self.lost("its process ended")),
        }
    }

    /// It's gone (the watcher records why and the crash): its blocks pass
    /// dry from now on.
    fn lost(&self, why: &str) -> PluginError {
        // A process that has ended on its own says how (a signal, an exit code).
        let why = lock(&self.process).ended().unwrap_or_else(|| why.into());
        self.gone_because(why)
    }

    /// It's gone, for `why`.
    fn gone_because(&self, why: String) -> PluginError {
        self.gone.store(true, Ordering::Release);
        self.watch.die();
        PluginError::Crashed { why }
    }
}

impl SandboxHost {
    pub fn new(setup: Setup) -> SandboxHost {
        SandboxHost(Arc::new(Inner {
            setup,
            children: Mutex::default(),
            health: Arc::default(),
            next: AtomicU64::new(1),
            regions: AtomicU64::new(0),
        }))
    }

    fn child(&self, instance: InstanceId) -> Result<Arc<Child>, PluginError> {
        lock(&self.0.children).get(&instance).cloned().ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn ask<T: DeserializeOwned>(&self, instance: InstanceId, request: &Request) -> Result<T, PluginError> {
        self.child(instance)?.ask(request, self.0.setup.answer_within)
    }

    /// The process `instance` runs in, when its child is one: for a
    /// person looking at the machine's processes.
    pub fn process_id(&self, instance: InstanceId) -> Result<Option<u32>, PluginError> {
        Ok(lock(&self.child(instance)?.process).id())
    }

    /// Blocks that passed dry because the child was late, for `instance`.
    pub fn late(&self, instance: InstanceId) -> Result<u64, PluginError> {
        Ok(self.child(instance)?.watch.late())
    }

    /// Blocks that passed dry because a child was late, every instance's
    /// (those still hosted) together.
    pub fn late_total(&self) -> u64 {
        lock(&self.0.children).values().map(|child| child.watch.late()).sum()
    }

    /// Start a child for `plugin` and load it there; its blocks are watched
    /// by `watch` (a reloaded instance keeps its sound's).
    fn start(&self, plugin: Descriptor, watch: Arc<Watch>) -> Result<Arc<Child>, PluginError> {
        // At most `starting::helpers_at_once` children starting at once,
        // each until its plug-in has loaded (or failed to).
        let _starting = starting::Slot::take();
        let id = plugin.id.to_string();
        let failed = |why: io::Error| PluginError::LoadFailed {
            id: id.clone(),
            why: why.to_string(),
        };
        let launched = self.0.setup.launch.launch(&plugin).map_err(failed)?;
        let (answered, answers) = mpsc::channel();
        let mut from = launched.from;
        let to = Arc::new(Mutex::new(launched.to));
        let (replying, actions) = (Arc::clone(&to), self.0.setup.actions.clone());
        spawn("sandbox answers", move || {
            // Ends with the pipe: the receiver then hears it's gone.
            while let Ok(Some(line)) = wire::receive_either::<Answer, Called>(&mut *from) {
                match line {
                    Line::Main(answer) => {
                        if answered.send(answer).is_err() {
                            return;
                        }
                    }
                    Line::Call(called) => {
                        let reply = Reply {
                            number: called.number,
                            answer: answer_call(actions.as_deref(), called.call),
                        };
                        // A child that has gone hears nothing: its end shows.
                        let _ = wire::send_call(&mut **lock(&replying), &reply);
                    }
                }
            }
        })
        .map_err(failed)?;
        let child = Arc::new(Child {
            plugin,
            to,
            answers: Mutex::new(answers),
            process: Arc::new(Mutex::new(launched.process)),
            watch,
            serving: Mutex::default(),
            ended: Arc::default(),
            released: Arc::default(),
            gone: AtomicBool::new(false),
        });
        self.watch_over(&child).map_err(failed)?;
        let loaded = child.ask::<()>(&Request::Load { plugin: child.plugin.clone() }, self.0.setup.answer_within);
        if let Err(why) = loaded {
            child.released.store(true, Ordering::Release);
            lock(&child.process).kill();
            return Err(why);
        }
        Ok(child)
    }

    /// A thread that notices the child ending: a crash unless it was
    /// released, which it ends (killed after a grace) once let go.
    fn watch_over(&self, child: &Child) -> io::Result<()> {
        let (process, watch, ended, released) = (
            Arc::clone(&child.process),
            Arc::clone(&child.watch),
            Arc::clone(&child.ended),
            Arc::clone(&child.released),
        );
        let (health, plugin) = (Arc::clone(&self.0.health), child.plugin.id.clone());
        spawn("sandbox watcher", move || {
            let mut released_at = None;
            loop {
                if let Some(why) = lock(&process).ended() {
                    if !released.load(Ordering::Acquire) {
                        watch.die();
                        let mut health = lock(&health);
                        let after = health.get(&plugin).cloned().unwrap_or_default().after_crash(&why);
                        health.insert(plugin, after);
                        *lock(&ended) = Some(why);
                    }
                    return;
                }
                if released.load(Ordering::Acquire) {
                    let since = *released_at.get_or_insert_with(Instant::now);
                    if since.elapsed() > GRACE {
                        lock(&process).kill();
                    }
                }
                std::thread::sleep(LOOK);
            }
        })
    }

    fn health_of(&self, id: &PluginId) -> Health {
        lock(&self.0.health)
            .get(id)
            .cloned()
            .filter(|health| *health != Health::Fine)
            .unwrap_or_else(|| self.0.setup.catalog.health(id.clone()))
    }
}

/// A plug-in's call of the engine's actions, answered by them.
fn answer_call(actions: Option<&dyn HostActions>, call: Call) -> Result<serde_json::Value, CallError> {
    let Some(actions) = actions else { return Err(CallError::Unsupported) };
    let text = |answer: Result<String, ExtError>| answer.map(serde_json::Value::String);
    let answered = match call {
        Call::List => text(actions.list()),
        Call::Describe { id } => text(actions.describe(&id)),
        Call::Run { id, args_json } => text(actions.run(&id, &args_json)),
        Call::LoadFile { reference, blake3 } => actions
            .load_file(&reference, blake3.as_deref())
            .map(|bytes| serde_json::to_value(bytes).expect("bytes serialize")),
    };
    answered.map_err(|why| match why {
        ExtError::Unsupported => CallError::Unsupported,
        ExtError::NotFound(what) => CallError::NotFound { what },
        ExtError::Failed(why) => CallError::Failed { why },
    })
}

/// Close the child's pipe: it releases its instance and ends (killed after
/// a grace), and its ending isn't a crash.
fn let_go(child: &Child) {
    child.released.store(true, Ordering::Release);
    *lock(&child.to) = Box::new(io::sink());
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.into()).spawn(work).map(drop)
}

impl PluginHost for SandboxHost {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        self.0.setup.catalog.scan(formats)
    }

    fn plugins(&self) -> Vec<Descriptor> {
        self.0.setup.catalog.plugins()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        self.0.setup.catalog.describe(id)
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        if let Health::Blocked { why } = self.health_of(&id) {
            return Err(PluginError::Blocked { id: id.to_string(), why });
        }
        let child = self.start(self.0.setup.catalog.describe(id)?, Arc::default())?;
        let instance = InstanceId(self.0.next.fetch_add(1, Ordering::Relaxed));
        lock(&self.0.children).insert(instance, child);
        Ok(instance)
    }

    /// Let the child go: its pipe closes, it releases its instance and
    /// ends (or is killed after a grace).
    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        let child = lock(&self.0.children).remove(&instance).ok_or(PluginError::NoSuchInstance { id: instance })?;
        child.watch.die();
        let_go(&child);
        Ok(())
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        let child = self.child(instance)?;
        let crashed = |why: String| Instance {
            id: instance,
            plugin: child.plugin.id.clone(),
            lifecycle: Lifecycle::Crashed { why },
            latency: Latency(0),
            tail: Tail::None,
            editor: None,
        };
        if let Some(why) = lock(&child.ended).clone() {
            return Ok(crashed(why));
        }
        match child.ask::<Instance>(&Request::Instance, self.0.setup.answer_within) {
            Ok(answered) => Ok(Instance { id: instance, ..answered }),
            Err(PluginError::Crashed { why }) => Ok(crashed(why)),
            Err(other) => Err(other),
        }
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.ask(action.instance(), &Request::Execute { action })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.ask(instance, &Request::Parameters)
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.ask(instance, &Request::Value { parameter })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.ask(instance, &Request::SetValue { parameter, value })
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        self.ask(instance, &Request::ValueText { parameter, value })
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        self.ask(instance, &Request::TextValue { parameter, text })
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.ask(instance, &Request::Changes)
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.ask(instance, &Request::SaveState)
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.ask(instance, &Request::LoadState { state })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.ask(instance, &Request::OpenEditor)
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.ask(instance, &Request::CloseEditor)
    }

    fn health(&self, id: PluginId) -> Health {
        self.health_of(&id)
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        lock(&self.0.health).remove(&id);
        self.0.setup.catalog.set_blocked(id, blocked);
    }
}

/// A sandboxed instance's sound: a region made for it, served by its
/// child, waited for by the engine up to the deadline.
impl PluginSound for SandboxHost {
    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        let child = self.child(instance)?;
        let max_frames = match self.instance(instance)?.lifecycle {
            Lifecycle::Active { max_frames, .. } | Lifecycle::Processing { max_frames, .. } => max_frames,
            Lifecycle::Crashed { why } => return Err(PluginError::Crashed { why }),
            Lifecycle::Inactive => return Err(PluginError::NotActive),
        };
        let main = |ports: &[plugin_host::AudioPort]| ports.iter().find(|port| port.main).or(ports.first()).map_or(0, |port| port.channels);
        let ports = &child.plugin.ports;
        let shape = Shape {
            channels: main(&ports.audio_in).max(main(&ports.audio_out)).max(2),
            max_frames,
        };
        let made = self.0.regions.fetch_add(1, Ordering::Relaxed);
        let path = self
            .0
            .setup
            .regions
            // The process, this host (two hosts may share a process), the
            // instance and the sound: never a name taken.
            .join(format!(
                "fts-sandbox-{}-{:x}-{}-{made}",
                std::process::id(),
                Arc::as_ptr(&self.0) as usize,
                instance.0
            ));
        let region = Region::create(&path, shape).map_err(|why| PluginError::LoadFailed {
            id: child.plugin.id.to_string(),
            why: format!("its block region: {why}"),
        })?;
        let latency: u32 = child.ask(&Request::Sound { region: path.clone(), rate }, self.0.setup.answer_within)?;
        *lock(&child.serving) = Some((path, rate));
        let block = Duration::from_secs_f64(f64::from(max_frames) / f64::from(rate.max(1.0)));
        let deadline = match self.0.setup.wait {
            Wait::Live { deadline } => deadline.min(block / 2),
            Wait::Offline => self.0.setup.answer_within,
        };
        // A restart may bring another latency while it plays: room for a
        // second of it (or more, if it starts longer), as the engine's slot.
        let latency = crate::Latencies {
            now: latency,
            most: latency.max(rate as u32),
        };
        Ok(Box::new(SandboxedProcessor::new(
            region,
            // A CLAP tells live notes from the track's: its live port too.
            if child.plugin.id.format == plugin_host::Format::Clap {
                plugin_audio::ports_with_live(ports)
            } else {
                plugin_audio::ports_for(ports)
            },
            latency,
            deadline,
            Arc::clone(&child.watch),
        )))
    }
}

/// A rebuilt bundle under its instances: each gets a new child, which
/// loads the new build from the same path (a new process has never loaded
/// the old one, so nothing is copied). It keeps its id, its state and its
/// lifecycle; a sound in the graph keeps playing, served by the new child
/// from the same region. One whose new child fails keeps the old.
impl Reloading for SandboxHost {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let of_bundle: Vec<(InstanceId, Arc<Child>)> = lock(&self.0.children)
            .iter()
            .filter(|(_, child)| child.plugin.path.as_deref() == Some(path.as_str()))
            .map(|(instance, child)| (*instance, Arc::clone(child)))
            .collect();
        if of_bundle.is_empty() {
            let has = |plugins: &[Descriptor]| plugins.iter().any(|plugin| plugin.path.as_deref() == Some(path.as_str()));
            // Reloading is a developer's step: a scan to know the path is fine.
            let known = has(&self.plugins()) || has(&self.scan(Format::ALL.to_vec()).found);
            return Err(if known { ReloadError::NoInstances { path } } else { ReloadError::NotABundle { path } });
        }
        let mut report = ReloadReport {
            path: path.clone(),
            copy: path,
            instances: of_bundle.len() as u32,
            reloaded: 0,
            failed: Vec::new(),
            state_bytes: 0,
        };
        for (instance, old) in of_bundle {
            match self.reload_one(&old) {
                Ok((new, bytes)) => {
                    lock(&self.0.children).insert(instance, new);
                    let_go(&old);
                    report.reloaded += 1;
                    report.state_bytes += bytes;
                }
                Err(why) => report.failed.push((instance, why.to_string())),
            }
        }
        Ok(report)
    }
}

impl SandboxHost {
    /// A new child carrying `old`'s state, lifecycle and sound.
    fn reload_one(&self, old: &Child) -> Result<(Arc<Child>, u64), PluginError> {
        let within = self.0.setup.answer_within;
        let saved: State = old.ask(&Request::SaveState, within)?;
        let lifecycle = old.ask::<Instance>(&Request::Instance, within)?.lifecycle;
        let new = self.start(old.plugin.clone(), Arc::clone(&old.watch))?;
        let carried = carry(&new, saved.clone(), &lifecycle, lock(&old.serving).clone(), within);
        if let Err(why) = carried {
            let_go(&new);
            return Err(why);
        }
        Ok((new, saved.0.len() as u64))
    }
}

/// Give `child` the state, the lifecycle and the region an old one had.
fn carry(child: &Arc<Child>, saved: State, lifecycle: &Lifecycle, serving: Option<(PathBuf, f32)>, within: Duration) -> Result<(), PluginError> {
    let instance = InstanceId(0);
    if !saved.0.is_empty() {
        child.ask::<()>(&Request::LoadState { state: saved }, within)?;
    }
    if let Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames } = *lifecycle {
        let activate = InstanceAction::Activate { instance, rate, max_frames };
        child.ask::<()>(&Request::Execute { action: activate }, within)?;
    }
    if lifecycle.is_processing() {
        let start = InstanceAction::StartProcessing { instance };
        child.ask::<()>(&Request::Execute { action: start }, within)?;
    }
    if let Some((region, rate)) = serving {
        child.ask::<u32>(&Request::Sound { region: region.clone(), rate }, within)?;
        *lock(&child.serving) = Some((region, rate));
    }
    Ok(())
}

/// Each child's instance's track timeline, and its plug-in's claim of its
/// playback, asked of the child (its format's host answers, or nothing).
impl plugin_host::TimelineFeed for SandboxHost {
    fn set_timeline(&self, instance: InstanceId, timeline: Option<plugin_host::TrackTimeline>) -> Result<(), PluginError> {
        self.ask(instance, &Request::SetTimeline { timeline })
    }

    fn playback_claimed(&self, instance: InstanceId) -> Result<bool, PluginError> {
        self.ask(instance, &Request::PlaybackClaimed)
    }
}

/// The children starting now, across every host in the process: at most
/// [`helpers_at_once`](starting::helpers_at_once) (`FTS_PLUGIN_HELPERS`).
mod starting {
    use std::sync::{Condvar, Mutex, PoisonError};

    /// How many plug-in processes may be starting at once: the
    /// [`plugin_host::HELPERS_SETTING`] setting (`FTS_PLUGIN_HELPERS`), else
    /// [`plugin_host::HELPERS_AT_ONCE`]. Read as each child starts.
    pub(super) fn helpers_at_once() -> usize {
        plugin_host::helpers_from(std::env::var(plugin_host::HELPERS_SETTING).ok().as_deref())
    }

    // layout:allow(static) the children starting across every host in the process: the limit is the operating system's, not one host's
    static STARTING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

    /// One child's place among those starting, given back when dropped.
    pub(super) struct Slot(());

    impl Slot {
        /// A place, waited for while the most are starting.
        pub(super) fn take() -> Slot {
            let (count, freed) = &STARTING;
            let most = helpers_at_once();
            let mut count = count.lock().unwrap_or_else(PoisonError::into_inner);
            while *count >= most {
                count = freed.wait(count).unwrap_or_else(PoisonError::into_inner);
            }
            *count += 1;
            Slot(())
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            let (count, freed) = &STARTING;
            *count.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
            freed.notify_one();
        }
    }
}
