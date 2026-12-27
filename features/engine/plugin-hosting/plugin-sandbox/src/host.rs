//! [`SandboxHost`]: plug-ins hosted in child processes, as the engine
//! sees them: a `plugin_host::PluginHost` and a `plugin_audio::PluginSound`
//! like any format's host, so a sandboxed plug-in is a block in a Signal
//! chain exactly as one in the engine is.
//!
//! - **Finding plug-ins** is the catalog's ([`Setup::catalog`]): the scan
//!   already runs out of process. Only instances run in children.
//! - **Each plug-in is a child** ([`Launch`]), hosting every instance of
//!   it: the mix's and a render's copy of the mix alike, so a song with a
//!   hundred equalisers of one kind runs one process for them, not a
//!   hundred. At most [`Setup::most_processes`] children at once; an
//!   instance past that is refused (its slot plays a stand-in).
//! - Every call is one message and its answer ([`crate::wire`]); one that
//!   isn't answered within [`Setup::answer_within`] means the child hung:
//!   it's killed.
//! - **A child that ends unasked crashed**: the blocks of every instance in
//!   it pass dry from then on ([`crate::Watch::die`]), each reads `Crashed`
//!   with why, and its plug-in's health takes the crash (blocked at the
//!   third). The next instance of the plug-in starts a new child.

use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use clap_extensions::{ExtError, host::HostActions};
use parameters::{Normalized, Parameter, ParameterId};
use plugin_audio::PluginSound;
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, ParameterChange, PluginError,
    PluginHost, PluginHostRef, PluginId, ReloadError, ReloadReport, Reloading, ScanReport, State, Tail,
};
use processor::Processor;
use serde::de::DeserializeOwned;

use crate::{
    SandboxedProcessor, Watch,
    launch::{Launch, Launched, Process},
    region::{Region, Shape},
    wire::{self, Answer, Asked, Call, CallError, Called, Line, Reply, Request},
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
    /// How long the audio thread waits for a block (a sound made for an
    /// offline render, `PluginSound::offline_sound`, waits as
    /// [`Wait::Offline`] whatever this says).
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
    /// The most children running at once (one per plug-in in use). A
    /// plug-in that would need another is refused.
    pub most_processes: usize,
}

/// [`Setup::most_processes`] unless the assembly says otherwise: more than
/// a big mix's different plug-ins, few enough that a machine carries them.
pub const MOST_PROCESSES: usize = 48;

/// The setting that changes [`MOST_PROCESSES`] for one run.
pub const PROCESSES_SETTING: &str = "FTS_PLUGIN_PROCESSES";

/// The most children, as [`PROCESSES_SETTING`] says (a whole number above
/// none), else [`MOST_PROCESSES`].
#[must_use]
pub fn most_processes_from(setting: Option<&str>) -> usize {
    setting
        .and_then(|text| text.trim().parse().ok())
        .filter(|most| *most > 0)
        .unwrap_or(MOST_PROCESSES)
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
    /// Every instance hosted, by its id.
    instances: Mutex<BTreeMap<InstanceId, Arc<Hosted>>>,
    /// Each plug-in's child, hosting its instances.
    children: Mutex<BTreeMap<PluginId, Arc<Child>>>,
    /// One plug-in's child started, given instances or let go at a time.
    gates: Mutex<BTreeMap<PluginId, Arc<Mutex<()>>>>,
    /// Children launched that haven't ended yet.
    processes: Arc<AtomicUsize>,
    health: Arc<Mutex<BTreeMap<PluginId, Health>>>,
    next: AtomicU64,
    regions: AtomicU64,
}

/// One instance, as the host holds it.
struct Hosted {
    /// The child it's in (another after a reload).
    child: Mutex<Arc<Child>>,
    watch: Arc<Watch>,
    /// The region its blocks are served from, and at what rate, once the
    /// engine took its sound: what a reloaded child serves in its place.
    serving: Mutex<Option<(PathBuf, f32)>>,
    /// The main it was asked to run wide, and its ports after: what a
    /// reloaded child asks for again.
    main: Mutex<Option<(u16, plugin_host::Ports)>>,
    /// Whether it was told it's rendered offline, once it was: what a
    /// reloaded child tells it again.
    offline: Mutex<Option<bool>>,
}

impl Hosted {
    fn child(&self) -> Arc<Child> {
        Arc::clone(&lock(&self.child))
    }
}

/// One child, as the host holds it.
struct Child {
    plugin: Descriptor,
    to: Arc<Mutex<Box<dyn Write + Send>>>,
    answers: Mutex<Receiver<Answer>>,
    process: Arc<Mutex<Box<dyn Process>>>,
    /// The watches of the instances in it: its end ends all their sounds.
    watches: Arc<Mutex<BTreeMap<InstanceId, Arc<Watch>>>>,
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
    /// Ask of its `instance`, and wait for the answer as long as the setup
    /// allows.
    fn ask<T: DeserializeOwned>(&self, instance: InstanceId, request: Request, within: Duration) -> Result<T, PluginError> {
        if let Some(why) = lock(&self.ended).clone() {
            return Err(PluginError::Crashed { why });
        }
        if self.gone.load(Ordering::Acquire) {
            return Err(PluginError::Crashed {
                why: "it stopped answering".into(),
            });
        }
        // Let go, its pipe goes nowhere: no answer would come.
        if self.released.load(Ordering::Acquire) {
            return Err(PluginError::NoSuchInstance { id: instance });
        }
        let answers = lock(&self.answers);
        if wire::send(&mut **lock(&self.to), &Asked { instance, request }).is_err() {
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
        die_all(&self.watches);
        PluginError::Crashed { why }
    }

    /// Whether it can take another instance: it hasn't ended, been let
    /// go or stopped answering.
    fn is_serving(&self) -> bool {
        lock(&self.ended).is_none() && !self.gone.load(Ordering::Acquire) && !self.released.load(Ordering::Acquire)
    }
}

/// Every instance's sound in a child passes dry from now on.
fn die_all(watches: &Mutex<BTreeMap<InstanceId, Arc<Watch>>>) {
    for watch in lock(watches).values() {
        watch.die();
    }
}

impl SandboxHost {
    pub fn new(setup: Setup) -> SandboxHost {
        SandboxHost(Arc::new(Inner {
            setup,
            instances: Mutex::default(),
            children: Mutex::default(),
            gates: Mutex::default(),
            processes: Arc::default(),
            health: Arc::default(),
            next: AtomicU64::new(1),
            regions: AtomicU64::new(0),
        }))
    }

    fn hosted(&self, instance: InstanceId) -> Result<Arc<Hosted>, PluginError> {
        lock(&self.0.instances)
            .get(&instance)
            .cloned()
            .ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn ask<T: DeserializeOwned>(&self, instance: InstanceId, request: Request) -> Result<T, PluginError> {
        self.hosted(instance)?.child().ask(instance, request, self.0.setup.answer_within)
    }

    /// The process `instance` runs in, when its child is one: for a
    /// person looking at the machine's processes.
    pub fn process_id(&self, instance: InstanceId) -> Result<Option<u32>, PluginError> {
        Ok(lock(&self.hosted(instance)?.child().process).id())
    }

    /// Blocks that passed dry because the child was late, for `instance`.
    pub fn late(&self, instance: InstanceId) -> Result<u64, PluginError> {
        Ok(self.hosted(instance)?.watch.late())
    }

    /// Blocks that passed dry because a child was late, every instance's
    /// (those still hosted) together.
    pub fn late_total(&self) -> u64 {
        lock(&self.0.instances).values().map(|hosted| hosted.watch.late()).sum()
    }

    /// The children running now (launched, not yet ended).
    pub fn processes(&self) -> usize {
        self.0.processes.load(Ordering::Acquire)
    }

    /// `plugin`'s gate: held while its child starts, takes an instance or
    /// is let go, so two instances never start two children.
    fn gate(&self, plugin: &PluginId) -> Arc<Mutex<()>> {
        Arc::clone(lock(&self.0.gates).entry(plugin.clone()).or_default())
    }

    /// `plugin`'s child, started if it has none serving; a new one comes
    /// with its place among those starting, for its first load. Hold the
    /// plug-in's gate.
    fn child_for(&self, plugin: &Descriptor) -> Result<(Arc<Child>, Option<starting::Slot>), PluginError> {
        let serving = lock(&self.0.children).get(&plugin.id).filter(|child| child.is_serving()).cloned();
        if let Some(child) = serving {
            return Ok((child, None));
        }
        // At most `starting::helpers_at_once` children starting at once,
        // each until its plug-in has loaded (or failed to).
        let starting = starting::Slot::take();
        let child = self.start(plugin.clone())?;
        lock(&self.0.children).insert(plugin.id.clone(), Arc::clone(&child));
        Ok((child, Some(starting)))
    }

    /// A place for one more child, under [`Setup::most_processes`]; given
    /// back by its watcher when it ends.
    fn room_for_another(&self, plugin: &PluginId) -> Result<(), PluginError> {
        let most = self.0.setup.most_processes;
        self.0
            .processes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |running| {
                (running < most).then_some(running + 1)
            })
            .map(drop)
            .map_err(|_| PluginError::LoadFailed {
                id: plugin.to_string(),
                why: format!("the sandbox already runs its most plug-in processes ({most})"),
            })
    }

    /// Start a child for `plugin`, with no instance yet. Hold a place among
    /// those starting.
    fn start(&self, plugin: Descriptor) -> Result<Arc<Child>, PluginError> {
        self.room_for_another(&plugin.id)?;
        let id = plugin.id.to_string();
        // Until its watcher runs, a child that fails gives its place back here.
        let failed = |why: io::Error, process: Option<&mut Box<dyn Process>>| {
            if let Some(process) = process {
                process.kill();
            }
            self.0.processes.fetch_sub(1, Ordering::AcqRel);
            PluginError::LoadFailed {
                id: id.clone(),
                why: why.to_string(),
            }
        };
        let Launched { to, mut from, mut process } = self.0.setup.launch.launch(&plugin).map_err(|why| failed(why, None))?;
        let (answered, answers) = mpsc::channel();
        let to = Arc::new(Mutex::new(to));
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
        .map_err(|why| failed(why, Some(&mut process)))?;
        let child = Arc::new(Child {
            plugin,
            to,
            answers: Mutex::new(answers),
            process: Arc::new(Mutex::new(process)),
            watches: Arc::default(),
            ended: Arc::default(),
            released: Arc::default(),
            gone: AtomicBool::new(false),
        });
        if let Err(why) = self.watch_over(&child) {
            return Err(failed(why, Some(&mut *lock(&child.process))));
        }
        Ok(child)
    }

    /// Make the instance `instance` of `plugin` in `child`, watched by
    /// `watch` (a reloaded instance keeps its sound's).
    fn load(&self, child: &Child, instance: InstanceId, watch: Arc<Watch>) -> Result<(), PluginError> {
        child.ask::<()>(
            instance,
            Request::Load {
                plugin: child.plugin.clone(),
            },
            self.0.setup.answer_within,
        )?;
        lock(&child.watches).insert(instance, watch);
        Ok(())
    }

    /// Let `instance` go from `child`; a child left with none is let go
    /// too. Hold the plug-in's gate.
    fn unload(&self, child: &Arc<Child>, instance: InstanceId) {
        lock(&child.watches).remove(&instance);
        // A child that has gone has let it go already.
        let _ = child.ask::<()>(instance, Request::Release, self.0.setup.answer_within);
        if !lock(&child.watches).is_empty() {
            return;
        }
        let mut children = lock(&self.0.children);
        if children.get(&child.plugin.id).is_some_and(|current| Arc::ptr_eq(current, child)) {
            children.remove(&child.plugin.id);
        }
        drop(children);
        let_go(child);
    }

    /// A thread that notices the child ending: a crash unless it was
    /// released, which it ends (killed after a grace) once let go. Its end
    /// gives its place among the processes back.
    fn watch_over(&self, child: &Child) -> io::Result<()> {
        let (process, watches, ended, released) = (
            Arc::clone(&child.process),
            Arc::clone(&child.watches),
            Arc::clone(&child.ended),
            Arc::clone(&child.released),
        );
        let (health, plugin, processes) = (Arc::clone(&self.0.health), child.plugin.id.clone(), Arc::clone(&self.0.processes));
        spawn("sandbox watcher", move || {
            let mut released_at = None;
            loop {
                if let Some(why) = lock(&process).ended() {
                    processes.fetch_sub(1, Ordering::AcqRel);
                    if !released.load(Ordering::Acquire) {
                        die_all(&watches);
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
    let Some(actions) = actions else {
        return Err(CallError::Unsupported);
    };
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

/// Close the child's pipe: it releases its instances and ends (killed
/// after a grace), and its ending isn't a crash.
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

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    /// A new instance in its plug-in's child, which is started for the
    /// plug-in's first.
    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        if let Health::Blocked { why } = self.health_of(&id) {
            return Err(PluginError::Blocked { id: id.to_string(), why });
        }
        let plugin = self.0.setup.catalog.describe(id)?;
        let gate = self.gate(&plugin.id);
        let _one_at_a_time = lock(&gate);
        let (child, _starting) = self.child_for(&plugin)?;
        let instance = InstanceId(self.0.next.fetch_add(1, Ordering::Relaxed));
        let watch = Arc::new(Watch::default());
        if let Err(why) = self.load(&child, instance, Arc::clone(&watch)) {
            if lock(&child.watches).is_empty() {
                self.unload(&child, instance);
            }
            return Err(why);
        }
        let hosted = Hosted {
            child: Mutex::new(child),
            watch,
            serving: Mutex::default(),
            main: Mutex::default(),
            offline: Mutex::default(),
        };
        lock(&self.0.instances).insert(instance, Arc::new(hosted));
        Ok(instance)
    }

    /// Let the instance go from its child; the child, once it has none,
    /// ends (or is killed after a grace).
    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        let hosted = lock(&self.0.instances)
            .remove(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        hosted.watch.die();
        let child = hosted.child();
        let gate = self.gate(&child.plugin.id);
        let _one_at_a_time = lock(&gate);
        self.unload(&child, instance);
        Ok(())
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        let child = self.hosted(instance)?.child();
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
        match child.ask::<Instance>(instance, Request::Instance, self.0.setup.answer_within) {
            Ok(answered) => Ok(Instance { id: instance, ..answered }),
            Err(PluginError::Crashed { why }) => Ok(crashed(why)),
            Err(other) => Err(other),
        }
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.ask(action.instance(), Request::Execute { action })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.ask(instance, Request::Parameters)
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.ask(instance, Request::Value { parameter })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.ask(instance, Request::SetValue { parameter, value })
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        self.ask(instance, Request::ValueText { parameter, value })
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        self.ask(instance, Request::TextValue { parameter, text })
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.ask(instance, Request::Changes)
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.ask(instance, Request::SaveState)
    }

    /// Its child's host selects the layout; the ports it answers are the
    /// instance's from then on (its region and its sound's ports).
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        let hosted = self.hosted(instance)?;
        let ports: plugin_host::Ports = hosted
            .child()
            .ask(instance, Request::SetMainChannels { channels }, self.0.setup.answer_within)?;
        *lock(&hosted.main) = Some((channels, ports.clone()));
        Ok(ports)
    }

    /// Its child hosts the live engine's instances of the plug-in too:
    /// each is told its own.
    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        hosted
            .child()
            .ask::<()>(instance, Request::SetOffline { offline }, self.0.setup.answer_within)?;
        *lock(&hosted.offline) = Some(offline);
        Ok(())
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.ask(instance, Request::LoadState { state })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.ask(instance, Request::OpenEditor)
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.ask(instance, Request::CloseEditor)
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
    fn offline_failure(&self, instance: InstanceId) -> Option<Arc<std::sync::atomic::AtomicU64>> {
        Some(self.hosted(instance).ok()?.watch.first_dry.clone())
    }

    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        self.sound_waiting(instance, rate, self.0.setup.wait)
    }

    /// Every block waited for, on a host made to play live too: a render's
    /// copy of the song plays as fast as it can, so a live deadline passed
    /// some of its blocks dry (#1612).
    fn offline_sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        self.sound_waiting(instance, rate, Wait::Offline)
    }
}

impl SandboxHost {
    /// `instance`'s sound, each of its blocks waited for as `wait` says.
    fn sound_waiting(&self, instance: InstanceId, rate: f32, wait: Wait) -> Result<Box<dyn Processor>, PluginError> {
        let hosted = self.hosted(instance)?;
        let child = hosted.child();
        let max_frames = match self.instance(instance)?.lifecycle {
            Lifecycle::Active { max_frames, .. } | Lifecycle::Processing { max_frames, .. } => max_frames,
            Lifecycle::Crashed { why } => return Err(PluginError::Crashed { why }),
            Lifecycle::Inactive => return Err(PluginError::NotActive),
        };
        let main = |ports: &[plugin_host::AudioPort]| {
            ports
                .iter()
                .find(|port| port.main)
                .or(ports.first())
                .map_or(0, |port| port.channels)
        };
        let selected = lock(&hosted.main).clone().map(|(_, ports)| ports);
        let ports = selected.as_ref().unwrap_or(&child.plugin.ports);
        let vst3 = child.plugin.id.format == plugin_host::Format::Vst3;
        let outputs = if vst3 {
            (2 * plugin_audio::output_pairs(ports).len()) as u16
        } else {
            main(&ports.audio_out)
        };
        let shape = Shape {
            channels: main(&ports.audio_in).max(outputs).max(2),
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
        let latency: u32 = child.ask(
            instance,
            Request::Sound {
                region: path.clone(),
                rate,
            },
            self.0.setup.answer_within,
        )?;
        *lock(&hosted.serving) = Some((path, rate));
        let block = Duration::from_secs_f64(f64::from(max_frames) / f64::from(rate.max(1.0)));
        let deadline = match wait {
            Wait::Live { deadline } => deadline.min(block / 2),
            Wait::Offline => self.0.setup.answer_within,
        };
        // A restart may bring another latency while it plays: room for a
        // second of it (or more, if it starts longer), as the engine's slot.
        let latency = crate::Latencies {
            now: latency,
            most: latency.max(rate as u32),
        };
        let mut processor = SandboxedProcessor::new(
            region,
            // A CLAP tells live notes from the track's: its live port too.
            if vst3 {
                plugin_audio::vst3_ports(ports)
            } else {
                plugin_audio::with_main_pairs(
                    if child.plugin.id.format == plugin_host::Format::Clap {
                        plugin_audio::ports_with_live(ports)
                    } else {
                        plugin_audio::ports_for(ports)
                    },
                    ports,
                )
            },
            latency,
            deadline,
            Arc::clone(&hosted.watch),
        );
        processor.offline = matches!(wait, Wait::Offline);
        Ok(Box::new(processor))
    }
}

/// A rebuilt bundle under its instances: they move to a new child of
/// their plug-in, which loads the new build from the same path (a new
/// process has never loaded the old one, so nothing is copied). Each keeps
/// its id, its state and its lifecycle; a sound in the graph keeps
/// playing, served by the new child from the same region. One that fails
/// to move stays in the old child.
impl Reloading for SandboxHost {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        let mut by_plugin: BTreeMap<PluginId, Vec<(InstanceId, Arc<Hosted>)>> = BTreeMap::new();
        for (instance, hosted) in lock(&self.0.instances).iter() {
            let plugin = &hosted.child().plugin;
            if plugin.path.as_deref() == Some(path.as_str()) {
                by_plugin
                    .entry(plugin.id.clone())
                    .or_default()
                    .push((*instance, Arc::clone(hosted)));
            }
        }
        if by_plugin.is_empty() {
            let has = |plugins: &[Descriptor]| plugins.iter().any(|plugin| plugin.path.as_deref() == Some(path.as_str()));
            // Reloading is a developer's step: a scan to know the path is fine.
            let known = has(&self.plugins()) || has(&self.scan(Format::ALL.to_vec()).found);
            return Err(if known {
                ReloadError::NoInstances { path }
            } else {
                ReloadError::NotABundle { path }
            });
        }
        let mut report = ReloadReport {
            path: path.clone(),
            copy: path,
            instances: by_plugin.values().map(Vec::len).sum::<usize>() as u32,
            reloaded: 0,
            failed: Vec::new(),
            state_bytes: 0,
        };
        for instances in by_plugin.values() {
            self.reload_plugin(instances, &mut report);
        }
        Ok(report)
    }
}

impl SandboxHost {
    /// Move one plug-in's `instances` to a new child of it.
    fn reload_plugin(&self, instances: &[(InstanceId, Arc<Hosted>)], report: &mut ReloadReport) {
        let Some((_, first)) = instances.first() else { return };
        let plugin = first.child().plugin.clone();
        let gate = self.gate(&plugin.id);
        let _one_at_a_time = lock(&gate);
        let _starting = starting::Slot::take();
        let new = match self.start(plugin) {
            Ok(new) => new,
            Err(why) => {
                report
                    .failed
                    .extend(instances.iter().map(|(instance, _)| (*instance, why.to_string())));
                return;
            }
        };
        for (instance, hosted) in instances {
            let old = hosted.child();
            match self.reload_one(&old, &new, *instance, hosted) {
                Ok(bytes) => {
                    *lock(&hosted.child) = Arc::clone(&new);
                    self.unload(&old, *instance);
                    report.reloaded += 1;
                    report.state_bytes += bytes;
                }
                Err(why) => report.failed.push((*instance, why.to_string())),
            }
        }
        if lock(&new.watches).is_empty() {
            let_go(&new);
        } else {
            lock(&self.0.children).insert(new.plugin.id.clone(), new);
        }
    }

    /// `instance` made in `new` with the state, lifecycle and sound it has
    /// in `old`: the size of its state.
    fn reload_one(&self, old: &Child, new: &Arc<Child>, instance: InstanceId, hosted: &Hosted) -> Result<u64, PluginError> {
        let within = self.0.setup.answer_within;
        let saved: State = old.ask(instance, Request::SaveState, within)?;
        let lifecycle = old.ask::<Instance>(instance, Request::Instance, within)?.lifecycle;
        self.load(new, instance, Arc::clone(&hosted.watch))?;
        let bytes = saved.0.len() as u64;
        let kept = Kept {
            state: saved,
            main: lock(&hosted.main).as_ref().map(|(channels, _)| *channels),
            offline: *lock(&hosted.offline),
            lifecycle,
            serving: lock(&hosted.serving).clone(),
        };
        if let Err(why) = carry(new, instance, kept, within) {
            lock(&new.watches).remove(&instance);
            // It's left in the old child: a refusal here changes nothing.
            let _ = new.ask::<()>(instance, Request::Release, within);
            return Err(why);
        }
        Ok(bytes)
    }
}

/// What an instance had in its old child: its state, its main layout, how
/// it was told it renders, its lifecycle and the region it's served from.
struct Kept {
    state: State,
    main: Option<u16>,
    offline: Option<bool>,
    lifecycle: Lifecycle,
    serving: Option<(PathBuf, f32)>,
}

/// Give `instance` in `child` what it had in its old one.
fn carry(child: &Child, instance: InstanceId, kept: Kept, within: Duration) -> Result<(), PluginError> {
    let Kept {
        state,
        main,
        offline,
        lifecycle,
        serving,
    } = kept;
    if !state.0.is_empty() {
        child.ask::<()>(instance, Request::LoadState { state }, within)?;
    }
    if let Some(channels) = main {
        child.ask::<plugin_host::Ports>(instance, Request::SetMainChannels { channels }, within)?;
    }
    if let Some(offline) = offline {
        child.ask::<()>(instance, Request::SetOffline { offline }, within)?;
    }
    if let Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames } = lifecycle {
        let activate = InstanceAction::Activate {
            instance,
            rate,
            max_frames,
        };
        child.ask::<()>(instance, Request::Execute { action: activate }, within)?;
    }
    if lifecycle.is_processing() {
        let start = InstanceAction::StartProcessing { instance };
        child.ask::<()>(instance, Request::Execute { action: start }, within)?;
    }
    if let Some((region, rate)) = serving {
        child.ask::<u32>(instance, Request::Sound { region, rate }, within)?;
    }
    Ok(())
}

/// Each child's instance's track timeline, and its plug-in's claim of its
/// playback, asked of the child (its format's host answers, or nothing).
impl plugin_host::TimelineFeed for SandboxHost {
    fn set_timeline(&self, instance: InstanceId, timeline: Option<plugin_host::TrackTimeline>) -> Result<(), PluginError> {
        self.ask(instance, Request::SetTimeline { timeline })
    }

    fn playback_claimed(&self, instance: InstanceId) -> Result<bool, PluginError> {
        self.ask(instance, Request::PlaybackClaimed)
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
