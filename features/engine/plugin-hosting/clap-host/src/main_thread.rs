//! The host's main thread: one thread it owns, where every instance lives
//! and every CLAP main-thread call is made (create, init, activate,
//! deactivate, parameters' info and text, `flush` while inactive, state,
//! latency, the editor, timers, `on_main_thread`, destroy). Callers on any
//! other thread hand it a job and wait for the answer ([`MainThread::call`]).
//! Between jobs, and at least every [`TICK`], it answers what plug-ins
//! asked for (a callback, a flush, a new latency, a timer).
//!
//! A library is never unloaded once loaded (plug-ins leave thread-local
//! destructors and handlers behind; old Studio saw `dlclose` crash at
//! thread exit), so each bundle's entry is kept for the process.

use std::{
    collections::BTreeMap,
    ffi::CString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use clack_extensions::{
    gui::{GuiApiType, GuiConfiguration, GuiSize, PluginGui, Window},
    latency::PluginLatency,
    note_ports::{NoteDialect, NotePortInfoBuffer, PluginNotePorts},
    params::{ParamInfoBuffer, PluginParams},
    render::{PluginRender, RenderMode},
    state::PluginState,
    tail::PluginTail,
    timer::PluginTimer,
};
use clack_host::{events::event_types::ParamValueEvent, prelude::*, utils::Cookie};
use parameters::Parameter;
use plugin_host::{EditorToken, EditorWindows, Health, InstanceId, Lifecycle, MainLoop, ParentWindow, PluginError, PluginId, Ports, Waker};

use crate::{
    handlers::{Audio, Host, Main, Notices, Shared},
    link::{self, Link, ParameterIn, ParameterOut},
    reload_copy::Copied,
};

/// How often the main thread looks at what plug-ins asked for when no job
/// comes: about a screen's frame.
pub(crate) const TICK: Duration = Duration::from_millis(16);

pub(crate) type Job = Box<dyn FnOnce(&mut State) + Send>;

/// How many rebuilt instances can wait to be swapped in, and old ones to
/// come back, between two blocks.
const SWAPS: usize = 4;

/// Why a swap wasn't sent: the last one hasn't reached the audio thread.
const SWAP_WAITING: &str = "a swap is already waiting for the audio thread";

/// The host's main thread, to hand jobs to: a thread of its own, or the
/// process's main loop ([`Editors::main_loop`]).
pub(crate) struct MainThread {
    jobs: Sender<Job>,
    /// Wakes the main loop when the host's main thread is in it.
    wake: Option<Waker>,
}

impl MainThread {
    pub fn start(editors: Editors, actions: Option<Arc<dyn clap_extensions::host::HostActions>>, offline: bool) -> MainThread {
        let (jobs, came): (Sender<Job>, Receiver<Job>) = mpsc::channel();
        if let Some(main_loop) = editors.main_loop.clone() {
            // Made and stepped on the process's main thread.
            let wake = main_loop.adopt(Box::new(move || {
                let mut state = State::new(editors, actions, offline);
                Box::new(move || step(&came, &mut state))
            }));
            return MainThread { jobs, wake: Some(wake) };
        }
        std::thread::Builder::new()
            .name("clap-main".into())
            .spawn(move || run(&came, &mut State::new(editors, actions, offline)))
            .expect("a thread for the plug-in host");
        MainThread { jobs, wake: None }
    }

    /// Do `work` on the main thread and give back what it gave.
    pub fn call<R: Send + 'static>(&self, work: impl FnOnce(&mut State) -> R + Send + 'static) -> R {
        let (answer, answered) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |state| {
            let _ = answer.send(work(state));
        });
        self.jobs.send(job).expect("the host's main thread runs while the host does");
        if let Some(wake) = &self.wake {
            wake();
        }
        answered.recv().expect("every job answers")
    }

    pub fn sender(&self) -> Sender<Job> {
        self.jobs.clone()
    }
}

/// One step of the host's main thread in a main loop: every job waiting
/// run, then what plug-ins asked for answered. `false` once the host and
/// every processor are gone.
fn step(jobs: &Receiver<Job>, state: &mut State) -> bool {
    loop {
        match jobs.try_recv() {
            Ok(job) => job(state),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
    state.answer_requests();
    true
}

fn run(jobs: &Receiver<Job>, state: &mut State) {
    loop {
        match jobs.recv_timeout(TICK) {
            Ok(job) => job(state),
            Err(RecvTimeoutError::Timeout) => {}
            // The host and every processor are gone.
            Err(RecvTimeoutError::Disconnected) => return,
        }
        state.answer_requests();
    }
}

/// One instance, on the main thread.
pub(crate) struct Hosted {
    pub plugin: PluginId,
    pub bundle: PathBuf,
    pub instance: PluginInstance<Host>,
    pub notices: Arc<Notices>,
    flush_since: Option<(u32, Instant)>,
    pub link: Arc<Link>,
    pub ports: Ports,
    pub lifecycle: Lifecycle,
    /// Its audio half while active and not given to a processor.
    pub audio: Option<PluginAudioProcessor<Host>>,
    /// A processor holds its audio half.
    pub out: bool,
    /// Released while a processor held it: destroyed when that comes back.
    pub released: bool,
    /// Values sent while active and before a processor exists.
    pub waiting: Vec<ParameterIn>,
    pub editor: Option<EditorToken>,
    /// The window its editor is in, when the host made one for it.
    pub window: Option<u64>,
    pub clap_notes: bool,
    pub max_frames: u32,
    /// Told it renders offline (CLAP's `render`).
    pub offline: bool,
    /// Old builds swapped out under a running processor, waiting for their
    /// audio halves to come back to be deactivated.
    pub retiring: Vec<PluginInstance<Host>>,
    /// Where the processor sends those audio halves back.
    pub swapped_back: Option<rtrb::Consumer<PluginAudioProcessor<Host>>>,
    /// Its side of FastTrackStudio's extensions.
    pub fts: Arc<crate::fts::Fts>,
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An audio half that came back: its own instance's, or a retiring one's,
/// deactivated (and that instance destroyed).
fn take_back(hosted: &mut Hosted, mut audio: PluginAudioProcessor<Host>) -> Option<PluginAudioProcessor<Host>> {
    if audio.matches(&hosted.instance) {
        return Some(audio);
    }
    let at = hosted.retiring.iter().position(|old| audio.matches(old))?;
    let mut old = hosted.retiring.remove(at);
    audio.ensure_processing_stopped();
    if let PluginAudioProcessor::Stopped(stopped) = audio {
        old.deactivate(stopped);
    }
    None
}

/// Tell `instance` how it renders (CLAP's `render`), before it's activated:
/// offline there's no deadline, so a plug-in may do a start's whole work in
/// its block (Signal rebuilds every start exactly). One without the
/// extension doesn't mind; one that refuses renders as it would live, which
/// is still sound.
fn tell_offline(instance: &mut PluginInstance<Host>, offline: bool) {
    let mut handle = instance.plugin_handle();
    if let Some(render) = handle.get_extension::<PluginRender>() {
        let _ = render.set(&mut handle, if offline { RenderMode::Offline } else { RenderMode::Realtime });
    }
}

/// Everything the main thread owns.
/// A plug-in instance just made, and what it shares with the host.
struct Created {
    instance: PluginInstance<Host>,
    notices: Arc<Notices>,
    fts: Arc<crate::fts::Fts>,
}

pub(crate) struct State {
    pub instances: BTreeMap<InstanceId, Hosted>,
    entries: BTreeMap<PathBuf, PluginEntry>,
    pub health: BTreeMap<PluginId, Health>,
    info: HostInfo,
    /// Whether editors may open, and the windows they're put in.
    pub editors: Editors,
    /// The engine's actions, offered to plug-ins (`host-actions/1`).
    actions: Option<Arc<dyn clap_extensions::host::HostActions>>,
    /// Every plug-in made is told it renders offline (CLAP's `render`).
    offline: bool,
    /// The copies rebuilt bundles were loaded from, removed with the host,
    /// its instances gone: their libraries stay loaded until then.
    copies: Vec<Copied>,
}

impl Drop for State {
    fn drop(&mut self) {
        for (_, mut hosted) in std::mem::take(&mut self.instances) {
            if hosted.editor.take().is_some() {
                close_editor(&mut hosted, self.editors.windows.as_deref());
            }
            deactivate_now(&mut hosted);
        }
        // Never unloaded: see the module's notes.
        std::mem::forget(std::mem::take(&mut self.entries));
    }
}

impl State {
    fn new(editors: Editors, actions: Option<Arc<dyn clap_extensions::host::HostActions>>, offline: bool) -> State {
        State {
            instances: BTreeMap::new(),
            entries: BTreeMap::new(),
            health: BTreeMap::new(),
            info: HostInfo::new(
                "Studio",
                "FastTrackStudio",
                "https://fasttrackstudio.com",
                env!("CARGO_PKG_VERSION"),
            )
            .expect("the host's own name has no NUL"),
            editors,
            actions,
            offline,
            copies: Vec::new(),
        }
    }

    /// Keep `copied` while its library is loaded: one that never loaded is
    /// removed now.
    pub fn keep_copy(&mut self, copied: Copied) {
        if self.entries.contains_key(copied.bundle()) {
            self.copies.push(copied);
        }
    }

    pub fn hosted(&mut self, instance: InstanceId) -> Result<&mut Hosted, PluginError> {
        self.instances
            .get_mut(&instance)
            .filter(|hosted| !hosted.released)
            .ok_or(PluginError::NoSuchInstance { id: instance })
    }

    fn entry(&mut self, bundle: &Path) -> Result<PluginEntry, String> {
        if let Some(entry) = self.entries.get(bundle) {
            return Ok(entry.clone());
        }
        // SAFETY: loading a plug-in runs its code in this process: what
        // in-process hosting is (the crate's notes say what that risks).
        let entry = unsafe { PluginEntry::load(bundle) }.map_err(|why| format!("it doesn't load: {why}"))?;
        self.entries.insert(bundle.to_path_buf(), entry.clone());
        Ok(entry)
    }

    /// Make an instance of `plugin` from `bundle`, inactive.
    pub fn make(&mut self, id: InstanceId, plugin: PluginId, bundle: &Path) -> Result<Arc<Link>, PluginError> {
        let Created {
            mut instance,
            notices,
            fts,
        } = self.create(&plugin, bundle, None, self.offline)?;
        let ports = crate::scan::helper::ports(&mut instance);
        let clap_notes = clap_notes(&mut instance);
        let link = Arc::new(Link::new(parameters(&mut instance)));
        self.instances.insert(
            id,
            Hosted {
                plugin,
                bundle: bundle.to_path_buf(),
                instance,
                notices,
                flush_since: None,
                link: Arc::clone(&link),
                ports,
                lifecycle: Lifecycle::Inactive,
                audio: None,
                out: false,
                released: false,
                waiting: Vec::new(),
                editor: None,
                window: None,
                clap_notes,
                max_frames: 0,
                offline: self.offline,
                retiring: Vec::new(),
                swapped_back: None,
                fts,
            },
        );
        Ok(link)
    }

    /// A new instance of `plugin` from `bundle` (CLAP's `create_plugin` and
    /// `init`), and what it will ask of the host.
    /// A new build of a running instance shares its `fts` (its timeline and
    /// claim carry over); a new instance gets its own.
    fn create(
        &mut self,
        plugin: &PluginId,
        bundle: &Path,
        fts: Option<Arc<crate::fts::Fts>>,
        offline: bool,
    ) -> Result<Created, PluginError> {
        let failed = |why: String| PluginError::LoadFailed {
            id: plugin.to_string(),
            why,
        };
        let entry = self.entry(bundle).map_err(failed)?;
        let c_id = CString::new(plugin.id.as_str()).map_err(|why| failed(why.to_string()))?;
        let notices = Arc::new(Notices::default());
        let (shared, main) = (Arc::clone(&notices), Arc::clone(&notices));
        let fts = fts.unwrap_or_else(|| Arc::new(crate::fts::Fts::new(self.actions.clone())));
        let theirs = Arc::clone(&fts);
        let thread = std::thread::current().id();
        let instance = PluginInstance::<Host>::new(
            move |_| Shared {
                notices: shared,
                main: thread,
                fts: theirs,
            },
            move |_| Main::new(main),
            &entry,
            &c_id,
            &self.info,
        )
        .map_err(|why| failed(format!("it didn't start: {why}")))?;
        fts.set_plugin(instance.raw_instance());
        let mut instance = instance;
        if offline {
            tell_offline(&mut instance, true);
        }
        Ok(Created { instance, notices, fts })
    }

    /// A rebuilt bundle's instance swapped in under `instance`'s running
    /// processor: made from `copy`, given the old one's state, activated as
    /// it was, and handed to the audio thread, which stops the old one and
    /// sends it back to be deactivated here ([`State::answer_requests`]).
    pub fn swap_in(&mut self, instance: InstanceId, copy: &Path, state: &[u8]) -> Result<(), String> {
        let windows = self.editors.windows.clone();
        let running = self.hosted(instance).map_err(|why| why.to_string())?;
        let (plugin, fts, offline) = (running.plugin.clone(), Arc::clone(&running.fts), running.offline);
        let Created {
            instance: mut new,
            notices,
            ..
        } = self.create(&plugin, copy, Some(fts), offline).map_err(|why| why.to_string())?;
        let hosted = self.hosted(instance).map_err(|why| why.to_string())?;
        let (Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames }) = hosted.lifecycle else {
            return Err("it isn't active".into());
        };
        if crate::scan::helper::ports(&mut new) != hosted.ports {
            return Err("the new build has other ports: its node must be made again".into());
        }
        if !state.is_empty() {
            let mut handle = new.plugin_handle();
            let saved = handle.get_extension::<PluginState>().ok_or("the new build keeps no state")?;
            saved
                .load(&mut handle, &mut std::io::Cursor::new(state))
                .map_err(|why| format!("the new build refused the state: {why}"))?;
        }
        let audio_notices = Arc::clone(&notices);
        let configuration = PluginAudioConfiguration {
            sample_rate: f64::from(rate),
            min_frames_count: 1,
            max_frames_count: max_frames,
        };
        let stopped = new
            .activate(move |_, _| Audio { notices: audio_notices }, configuration)
            .map_err(|why| format!("the new build didn't activate: {why}"))?;
        let tail = new.plugin_handle().get_extension::<PluginTail>();
        let swapped = crate::link::Swap {
            audio: PluginAudioProcessor::Stopped(stopped),
            tail,
            latency: latency_of(&mut new),
        };
        let sent = lock(&hosted.link.swap).as_mut().map(|swap| swap.push(swapped));
        match sent {
            Some(Ok(())) => {}
            Some(Err(rtrb::PushError::Full(swapped))) => {
                drop(swapped);
                return Err(SWAP_WAITING.into());
            }
            None => return Err("it has no processor to swap under".into()),
        }
        // Only after the swap has been accepted. A refused replacement
        // must leave the existing window attached and working.
        let reopen = hosted.editor.take().is_some();
        if reopen {
            close_editor(hosted, windows.as_deref());
        }
        let old = std::mem::replace(&mut hosted.instance, new);
        hosted.retiring.push(old);
        hosted.notices = notices;
        hosted.clap_notes = clap_notes(&mut hosted.instance);
        hosted.link.set_parameters(parameters(&mut hosted.instance));
        hosted.link.forget_sent();
        refresh_latency(hosted);
        if reopen && let Err(why) = self.open_editor(instance) {
            eprintln!("could not reopen the editor after replacing its plug-in ({why})");
        }
        Ok(())
    }

    /// Run `instance` with a main of `channels` channels: the configuration
    /// (`audio-ports-config`) whose main input has that many, its main
    /// output too where one has, selected, and its ports read again. One
    /// with no such configuration keeps its ports. Refused while active.
    pub fn set_main_channels(&mut self, instance: InstanceId, channels: u16) -> Result<Ports, PluginError> {
        use clack_extensions::audio_ports_config::{AudioPortsConfigBuffer, PluginAudioPortsConfig};
        let hosted = self.hosted(instance)?;
        if hosted.lifecycle != Lifecycle::Inactive {
            return Err(PluginError::AlreadyActive);
        }
        let mut handle = hosted.instance.plugin_handle();
        let Some(configs) = handle.get_extension::<PluginAudioPortsConfig>() else {
            return Ok(hosted.ports.clone());
        };
        let mut buffer = AudioPortsConfigBuffer::new();
        let wanted = u32::from(channels);
        let mut chosen = None;
        for index in 0..configs.count(&mut handle) {
            let Some(config) = configs.get(&mut handle, index, &mut buffer) else {
                continue;
            };
            if config.main_input.map(|main| main.channel_count) != Some(wanted) {
                continue;
            }
            let both = config.main_output.map(|main| main.channel_count) == Some(wanted);
            if both || chosen.is_none() {
                chosen = Some(config.id);
            }
            if both {
                break;
            }
        }
        let Some(id) = chosen else { return Ok(hosted.ports.clone()) };
        configs.select(&mut handle, id).map_err(|_| PluginError::LoadFailed {
            id: hosted.plugin.to_string(),
            why: format!("it refused its {channels}-channel layout"),
        })?;
        hosted.ports = crate::scan::helper::ports(&mut hosted.instance);
        Ok(hosted.ports.clone())
    }

    /// Whether `instance` renders offline from its next activation. Refused
    /// while active.
    pub fn set_offline(&mut self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        if hosted.lifecycle != Lifecycle::Inactive {
            return Err(PluginError::AlreadyActive);
        }
        if hosted.offline != offline {
            tell_offline(&mut hosted.instance, offline);
            hosted.offline = offline;
        }
        Ok(())
    }

    /// Activate at `rate` in blocks of at most `max_frames` (CLAP's
    /// `activate`, main thread), and ask its latency.
    pub fn activate(&mut self, instance: InstanceId, rate: u32, max_frames: u32) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        if hosted.out {
            return Err(PluginError::StillProcessing);
        }
        let notices = Arc::clone(&hosted.notices);
        let configuration = PluginAudioConfiguration {
            sample_rate: f64::from(rate),
            min_frames_count: 1,
            max_frames_count: max_frames,
        };
        let stopped = hosted
            .instance
            .activate(move |_, _| Audio { notices }, configuration)
            .map_err(|why| PluginError::LoadFailed {
                id: hosted.plugin.to_string(),
                why: format!("it didn't activate: {why}"),
            })?;
        hosted.audio = Some(PluginAudioProcessor::Stopped(stopped));
        hosted.max_frames = max_frames;
        hosted.link.active.store(true, Ordering::Release);
        refresh_latency(hosted);
        Ok(())
    }

    /// Deactivate: now, if no processor holds its audio half; else when
    /// that comes back.
    pub fn deactivate(&mut self, instance: InstanceId) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        hosted.link.run.store(false, Ordering::Release);
        hosted.link.active.store(false, Ordering::Release);
        if !hosted.out {
            deactivate_now(hosted);
        }
        Ok(())
    }

    /// The audio half came back from a dropped processor.
    pub fn returned(&mut self, instance: InstanceId, audio: PluginAudioProcessor<Host>) {
        let Some(hosted) = self.instances.get_mut(&instance) else { return };
        let Some(audio) = take_back(hosted, audio) else { return };
        hosted.out = false;
        hosted.swapped_back = None;
        *lock(&hosted.link.swap) = None;
        hosted.audio = Some(audio);
        *hosted.link.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if hosted.released {
            deactivate_now(hosted);
            self.instances.remove(&instance);
        } else if !hosted.link.active.load(Ordering::Acquire) {
            deactivate_now(hosted);
        }
    }

    /// Release: destroyed now, or once its processor comes back.
    pub fn release(&mut self, instance: InstanceId) -> Result<(), PluginError> {
        let windows = self.editors.windows.clone();
        let hosted = self.hosted(instance)?;
        hosted.link.run.store(false, Ordering::Release);
        hosted.link.active.store(false, Ordering::Release);
        if hosted.editor.take().is_some() {
            close_editor(hosted, windows.as_deref());
        }
        if hosted.out {
            hosted.released = true;
        } else {
            deactivate_now(hosted);
            self.instances.remove(&instance);
        }
        Ok(())
    }

    /// A value, now: through `flush` while inactive (CLAP: main thread);
    /// held for the first processor while active and none runs yet.
    pub fn set_inactive_or_hold(&mut self, instance: InstanceId, value: ParameterIn) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        if hosted.link.active.load(Ordering::Acquire) {
            if !hosted.link.send(value) {
                hosted.waiting.push(value);
            }
            hosted.link.remember(value.id, value.value);
            return Ok(());
        }
        flush(hosted, Some(value));
        Ok(())
    }

    pub fn value(&mut self, instance: InstanceId, id: u32) -> Result<Option<f64>, PluginError> {
        let hosted = self.hosted(instance)?;
        if hosted.link.active.load(Ordering::Acquire)
            && let Some(sent) = hosted.link.sent(id)
        {
            return Ok(Some(sent));
        }
        let mut handle = hosted.instance.plugin_handle();
        Ok(handle
            .get_extension::<PluginParams>()
            .and_then(|params| params.get_value(&mut handle, ClapId::new(id))))
    }

    pub fn value_text(&mut self, instance: InstanceId, id: u32, plain: f64) -> Result<Option<String>, PluginError> {
        let hosted = self.hosted(instance)?;
        let mut handle = hosted.instance.plugin_handle();
        let Some(params) = handle.get_extension::<PluginParams>() else {
            return Ok(None);
        };
        let mut buffer = [0u8; 256];
        Ok(params
            .value_to_text(&mut handle, ClapId::new(id), plain, &mut buffer)
            .ok()
            .map(|text| String::from_utf8_lossy(text).into_owned()))
    }

    pub fn text_value(&mut self, instance: InstanceId, id: u32, text: &str) -> Result<Option<f64>, PluginError> {
        let hosted = self.hosted(instance)?;
        let mut handle = hosted.instance.plugin_handle();
        let Some(params) = handle.get_extension::<PluginParams>() else {
            return Ok(None);
        };
        let Ok(text) = CString::new(text) else { return Ok(None) };
        Ok(params.text_to_value(&mut handle, ClapId::new(id), &text))
    }

    pub fn save_state(&mut self, instance: InstanceId) -> Result<Vec<u8>, PluginError> {
        let hosted = self.hosted(instance)?;
        answer_flush(hosted, true)?;
        let mut handle = hosted.instance.plugin_handle();
        let state = handle.get_extension::<PluginState>().ok_or(PluginError::BadState {
            why: "it keeps no state".into(),
        })?;
        let mut bytes = Vec::new();
        state
            .save(&mut handle, &mut bytes)
            .map_err(|why| PluginError::BadState { why: why.to_string() })?;
        // Saved: a plug-in that calls itself changed as it's saved isn't
        // saved again for it, for ever.
        Notices::take(&hosted.notices.dirty);
        Ok(bytes)
    }

    pub fn load_state(&mut self, instance: InstanceId, bytes: &[u8]) -> Result<(), PluginError> {
        let hosted = self.hosted(instance)?;
        let mut handle = hosted.instance.plugin_handle();
        let state = handle.get_extension::<PluginState>().ok_or(PluginError::BadState {
            why: "it keeps no state".into(),
        })?;
        state
            .load(&mut handle, &mut std::io::Cursor::new(bytes))
            .map_err(|why| PluginError::BadState { why: why.to_string() })?;
        // Loading is no change of its own.
        Notices::take(&hosted.notices.dirty);
        // What it holds is the state's now, and a state can change its latency.
        hosted.link.forget_sent();
        if hosted.link.active.load(Ordering::Acquire) {
            refresh_latency(hosted);
        }
        Ok(())
    }

    /// Its editor opened: in a window of the host's when there are windows
    /// and the plug-in can be put in one, else in a floating window of its
    /// own when it offers one (and floating windows are allowed).
    pub fn open_editor(&mut self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        let editors = self.editors.clone();
        let hosted = self.hosted(instance)?;
        if let Some(token) = hosted.editor {
            return Ok(token);
        }
        let title = hosted.plugin.id.clone();
        let mut handle = hosted.instance.plugin_handle();
        let gui = handle.get_extension::<PluginGui>().ok_or(PluginError::NoEditor)?;
        let api = GuiApiType::default_for_current_platform().ok_or(PluginError::NoEditor)?;
        let embedded = GuiConfiguration {
            api_type: api,
            is_floating: false,
        };
        let floating = GuiConfiguration {
            api_type: api,
            is_floating: true,
        };
        let window = match editors.windows {
            Some(windows) if gui.is_api_supported(&mut handle, embedded) => put_in_window(&mut handle, &gui, &*windows, title),
            _ => None,
        };
        match window {
            Some(window) => hosted.window = Some(window),
            // No window of the host's (none made here, no display): its own
            // floating one, if it has one and that's allowed.
            None if editors.floating && gui.is_api_supported(&mut handle, floating) => {
                gui.create(&mut handle, floating).map_err(|_| PluginError::NoEditor)?;
                if gui.show(&mut handle).is_err() {
                    gui.destroy(&mut handle);
                    return Err(PluginError::NoEditor);
                }
            }
            None => return Err(PluginError::NoEditor),
        }
        let token = EditorToken(instance.0);
        hosted.editor = Some(token);
        Ok(token)
    }

    pub fn close_editor(&mut self, instance: InstanceId) -> Result<(), PluginError> {
        let windows = self.editors.windows.clone();
        let hosted = self.hosted(instance)?;
        hosted.editor.take().ok_or(PluginError::EditorClosed)?;
        close_editor(hosted, windows.as_deref());
        Ok(())
    }

    /// What plug-ins asked for: run their callbacks, flush the inactive
    /// ones that asked, ask a new latency, fire timers, note a closed editor.
    pub fn answer_requests(&mut self) {
        let now = Instant::now();
        let windows = self.editors.windows.clone();
        // Windows a person closed: their editors let go of.
        let shut = windows.as_ref().map(|windows| windows.closed()).unwrap_or_default();
        let mut held_restarts = Vec::new();
        for (id, hosted) in self.instances.iter_mut().filter(|(_, hosted)| !hosted.released) {
            let back: Vec<_> = hosted
                .swapped_back
                .as_mut()
                .map(|back| std::iter::from_fn(|| back.pop().ok()).collect())
                .unwrap_or_default();
            for audio in back {
                // Its own instance's never comes this way.
                let _ = take_back(hosted, audio);
            }
            let notices = Arc::clone(&hosted.notices);
            if Notices::take(&notices.callback) {
                hosted.instance.call_on_main_thread_callback();
            }
            let _ = answer_flush(hosted, false);
            if Notices::take(&notices.latency) && hosted.link.active.load(Ordering::Acquire) {
                refresh_latency(hosted);
            }
            if Notices::take(&notices.restart) {
                if hosted.out {
                    held_restarts.push(*id);
                } else {
                    restart(hosted);
                }
            }
            if Notices::take(&notices.rescan) {
                hosted.link.set_parameters(parameters(&mut hosted.instance));
            }
            let shut_by_hand = hosted.window.is_some_and(|window| shut.contains(&window));
            if shut_by_hand {
                // Already gone: nothing to close again.
                hosted.window = None;
            }
            if (Notices::take(&notices.editor_closed) || shut_by_hand) && hosted.editor.take().is_some() {
                close_editor(hosted, windows.as_deref());
                // Whatever was done in it is kept.
                notices.dirty.store(true, Ordering::Release);
            }
            let asked = notices.editor_size.swap(0, Ordering::AcqRel);
            if let (Some(window), Some(windows), true) = (hosted.window, &windows, asked != 0) {
                windows.resize(window, asked >> 16, asked & 0xffff);
                let mut handle = hosted.instance.plugin_handle();
                if let Some(gui) = handle.get_extension::<PluginGui>() {
                    let _ = gui.set_size(
                        &mut handle,
                        GuiSize {
                            width: asked >> 16,
                            height: asked & 0xffff,
                        },
                    );
                }
            }
            let due = hosted.instance.access_handler_mut(|main| main.due(now));
            if !due.is_empty() {
                let mut handle = hosted.instance.plugin_handle();
                if let Some(timer) = handle.get_extension::<PluginTimer>() {
                    for id in due {
                        timer.on_timer(&mut handle, id);
                    }
                }
            }
        }
        for instance in held_restarts {
            self.restart_held(instance);
        }
    }

    /// A restart asked for by an instance a processor holds (a new latency,
    /// most often): a new instance of the same bundle, given this one's
    /// state and activated as it was, swapped in under the processor
    /// ([`Self::swap_in`]). The processor plays it from the block the graph
    /// compensates its latency (`Processor::compensate`); the old one runs
    /// until then. One that can't be made keeps the old one running, its
    /// latency asked again; with a swap already waiting, it's tried again
    /// at the next answer.
    fn restart_held(&mut self, instance: InstanceId) {
        let Ok(hosted) = self.hosted(instance) else { return };
        let bundle = hosted.bundle.clone();
        let state = match self.save_state(instance) {
            Ok(state) => state,
            Err(PluginError::StillProcessing) => {
                if let Ok(hosted) = self.hosted(instance) {
                    hosted.notices.restart.store(true, Ordering::Release);
                }
                return;
            }
            Err(why) => {
                eprintln!("kept the current plug-in because its state could not be saved ({why})");
                return;
            }
        };
        if let Err(why) = self.swap_in(instance, &bundle, &state) {
            let Ok(hosted) = self.hosted(instance) else { return };
            if why == SWAP_WAITING {
                hosted.notices.restart.store(true, Ordering::Release);
            } else {
                refresh_latency(hosted);
            }
        }
    }

    /// The audio half for a processor, with the queues it needs; `None`
    /// fields are what the caller makes. Refused unless active and free.
    pub fn give_audio(&mut self, instance: InstanceId) -> Result<Given, PluginError> {
        let hosted = self.hosted(instance)?;
        if let Lifecycle::Crashed { why } = &hosted.lifecycle {
            return Err(PluginError::Crashed { why: why.clone() });
        }
        if hosted.out {
            return Err(PluginError::AlreadyProcessing);
        }
        let audio = hosted.audio.take().ok_or(PluginError::NotActive)?;
        hosted.out = true;
        let tail = hosted.instance.plugin_handle().get_extension::<PluginTail>();
        let (swap, swap_in) = rtrb::RingBuffer::new(SWAPS);
        let (swap_out, swapped_back) = rtrb::RingBuffer::new(SWAPS);
        *lock(&hosted.link.swap) = Some(swap);
        hosted.swapped_back = Some(swapped_back);
        Ok(Given {
            swap_in,
            swap_out,
            audio,
            link: Arc::clone(&hosted.link),
            ports: hosted.ports.clone(),
            max_frames: hosted.max_frames,
            waiting: std::mem::take(&mut hosted.waiting),
            tail,
            clap_notes: hosted.clap_notes,
        })
    }

    /// Mark a block failure as a crash, once, counted against the plug-in.
    pub fn note_failure(&mut self, instance: InstanceId) {
        let Some(hosted) = self.instances.get_mut(&instance) else { return };
        if !hosted.link.failed.load(Ordering::Acquire) || matches!(hosted.lifecycle, Lifecycle::Crashed { .. }) {
            return;
        }
        let why = "a block failed (it returned CLAP_PROCESS_ERROR)".to_string();
        hosted.lifecycle = Lifecycle::Crashed { why: why.clone() };
        let health = self.health.get(&hosted.plugin).cloned().unwrap_or_default().after_crash(&why);
        self.health.insert(hosted.plugin.clone(), health);
    }
}

/// What [`State::give_audio`] hands a processor.
pub(crate) struct Given {
    pub audio: PluginAudioProcessor<Host>,
    /// Rebuilt instances' audio halves in, and the old ones back.
    pub swap_in: rtrb::Consumer<crate::link::Swap>,
    pub swap_out: rtrb::Producer<PluginAudioProcessor<Host>>,
    pub link: Arc<Link>,
    pub ports: Ports,
    pub max_frames: u32,
    pub waiting: Vec<ParameterIn>,
    pub tail: Option<PluginTail>,
    pub clap_notes: bool,
}

/// CLAP's `deactivate`, its audio half back in hand (stopped first).
fn deactivate_now(hosted: &mut Hosted) {
    if let Some(mut audio) = hosted.audio.take() {
        audio.ensure_processing_stopped();
        match audio {
            PluginAudioProcessor::Stopped(stopped) => hosted.instance.deactivate(stopped),
            PluginAudioProcessor::Started(_) => {}
        }
    }
    hosted.link.forget_sent();
}

/// An instance's latency now (`latency.get`, main thread, while active).
fn latency_of(instance: &mut PluginInstance<Host>) -> u32 {
    let mut handle = instance.plugin_handle();
    handle
        .get_extension::<PluginLatency>()
        .map_or(0, |latency| latency.get(&mut handle))
}

/// Its latency now, for whoever reads the link.
fn refresh_latency(hosted: &mut Hosted) {
    let latency = latency_of(&mut hosted.instance);
    hosted.link.latency.store(latency, Ordering::Release);
}

/// A restart it asked for, when no processor holds it: deactivated and
/// activated again at the same settings. (One a processor holds is made
/// again and swapped in under it: [`State::answer_requests`].)
fn restart(hosted: &mut Hosted) {
    let (Lifecycle::Active { rate, max_frames } | Lifecycle::Processing { rate, max_frames }) = hosted.lifecycle else {
        return;
    };
    deactivate_now(hosted);
    let notices = Arc::clone(&hosted.notices);
    let configuration = PluginAudioConfiguration {
        sample_rate: f64::from(rate),
        min_frames_count: 1,
        max_frames_count: max_frames,
    };
    match hosted.instance.activate(move |_, _| Audio { notices }, configuration) {
        Ok(stopped) => {
            hosted.audio = Some(PluginAudioProcessor::Stopped(stopped));
            refresh_latency(hosted);
        }
        Err(why) => {
            hosted.link.active.store(false, Ordering::Release);
            hosted.lifecycle = Lifecycle::Crashed {
                why: format!("it didn't activate again after asking to restart: {why}"),
            };
        }
    }
}

/// Its editor destroyed, then the window it was in (if the host made one) closed.
fn close_editor(hosted: &mut Hosted, windows: Option<&dyn EditorWindows>) {
    let mut handle = hosted.instance.plugin_handle();
    if let Some(gui) = handle.get_extension::<PluginGui>() {
        let _ = gui.hide(&mut handle);
        gui.destroy(&mut handle);
    }
    if let (Some(window), Some(windows)) = (hosted.window.take(), windows) {
        windows.close(window);
    }
}

/// An editor made embedded and put in a new window of `windows`, at the
/// size it asks for, and shown: the window's number. `None` (nothing left
/// made) when any step fails.
fn put_in_window(handle: &mut PluginMainThreadHandle<'_>, gui: &PluginGui, windows: &dyn EditorWindows, title: String) -> Option<u64> {
    let api = GuiApiType::default_for_current_platform()?;
    gui.create(
        handle,
        GuiConfiguration {
            api_type: api,
            is_floating: false,
        },
    )
    .ok()?;
    let size = gui.get_size(handle).unwrap_or(GuiSize { width: 640, height: 480 });
    let Ok(window) = windows.open(title, size.width, size.height) else {
        gui.destroy(handle);
        return None;
    };
    // SAFETY: the window stays open until the editor is destroyed:
    // `close_editor` destroys it first, then closes the window.
    let put = unsafe { gui.set_parent(handle, clap_window(window.parent)) }.is_ok() && gui.show(handle).is_ok();
    if !put {
        gui.destroy(handle);
        windows.close(window.id);
        return None;
    }
    Some(window.id)
}

/// Whether editors may open, and where.
#[derive(Clone, Default)]
pub struct Editors {
    /// A plug-in's own floating window is allowed (one that can't be put in
    /// a window of the host's).
    pub floating: bool,
    /// The windows editors are put in; `None` makes none.
    pub windows: Option<Arc<dyn EditorWindows>>,
    /// Where the host's main thread runs when plug-ins' editors must be on
    /// the process's main thread (macOS); `None`: a thread of its own.
    pub main_loop: Option<Arc<dyn MainLoop>>,
}

/// A window of the host's as CLAP names it to a plug-in.
fn clap_window(parent: ParentWindow) -> Window<'static> {
    match parent {
        ParentWindow::X11 { window } => Window::from_x11_handle(window as std::ffi::c_ulong),
        ParentWindow::Cocoa { view } => Window::from_cocoa_nsview(view as *mut std::ffi::c_void),
        ParentWindow::Win32 { window } => Window::from_win32_hwnd(window as *mut std::ffi::c_void),
    }
}

/// Give a running device time to take the gesture in its ordinary block.
/// Save cannot defer to the next host tick if the transport has stopped.
fn answer_flush(hosted: &mut Hosted, saving: bool) -> Result<(), PluginError> {
    let requested = hosted.notices.flush.load(Ordering::Acquire);
    if !hosted.link.active.load(Ordering::Acquire) {
        if requested && Notices::take(&hosted.notices.flush) {
            flush(hosted, None);
        }
        return Ok(());
    }
    let pending = hosted.link.immediate.load(Ordering::Acquire) || hosted.waiting.iter().any(|value| value.at == 0);
    if !(requested || saving && pending) {
        hosted.flush_since = None;
        return Ok(());
    }
    let grace = match hosted.lifecycle {
        Lifecycle::Processing { rate, max_frames } if hosted.out && rate > 0 => {
            Duration::from_secs_f64(f64::from(max_frames) / f64::from(rate)).min(Duration::from_millis(100)) + TICK
        }
        _ => Duration::ZERO,
    };
    let serviced = hosted.notices.flushed.load(Ordering::Acquire);
    let (last, since) = hosted.flush_since.get_or_insert_with(|| (serviced, Instant::now()));
    if *last != serviced {
        *last = serviced;
        *since = Instant::now();
    }
    let remaining = grace.saturating_sub(since.elapsed());
    if !saving && !remaining.is_zero() {
        return Ok(());
    }
    let Some(params) = hosted.instance.plugin_handle().get_extension::<PluginParams>() else {
        return Ok(());
    };
    // An activated instance needs a symbolic CLAP audio thread, distinct
    // from the main thread. Only its owner can run flush_active or process.
    let link = &hosted.link;
    let notices = &hosted.notices;
    let audio = &mut hosted.audio;
    let waiting = &mut hosted.waiting;
    let changes = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("CLAP flush".into())
            .spawn_scoped(scope, move || {
                crate::handlers::mark_audio_thread();
                let mut input = EventBuffer::with_capacity(16);
                let mut output = EventBuffer::with_capacity(32);
                let mut put = |value: ParameterIn| {
                    input.push(&ParamValueEvent::new(
                        0,
                        ClapId::new(value.id),
                        Pckn::match_all(),
                        value.value,
                        Cookie::empty(),
                    ));
                };
                if let Some(processor) = audio {
                    waiting.retain(|value| {
                        if value.at == 0 {
                            put(*value);
                        }
                        value.at != 0
                    });
                    Notices::take(&notices.flush);
                    params.flush_active(&mut processor.plugin_handle(), &input.as_input(), &mut output.as_output());
                } else {
                    if !remaining.is_zero() {
                        std::thread::park_timeout(remaining);
                    }
                    if !notices.flush.load(Ordering::Acquire) && !link.immediate.load(Ordering::Acquire) {
                        return Some(Vec::new());
                    }
                    // A block already running gets to finish. Only the save
                    // worker waits. A busy processor is retried next tick.
                    let until = Instant::now() + TICK;
                    let mut active = loop {
                        if let Some(active) = link.parked.take() {
                            break active;
                        }
                        if !saving || Instant::now() >= until {
                            return None;
                        }
                        std::thread::yield_now();
                    };
                    // A rebuilt plug-in may be waiting for its first block.
                    if !active.audio.access_shared_handler(|shared| Arc::ptr_eq(&shared.notices, notices)) {
                        link.parked.store(Some(active));
                        return None;
                    }
                    if notices.flushed.load(Ordering::Acquire) != serviced {
                        link.parked.store(Some(active));
                        return if saving { None } else { Some(Vec::new()) };
                    }
                    let asked = Notices::take(&notices.flush);
                    if Notices::take(&link.immediate) {
                        active.later.reverse();
                        for _ in 0..link::QUEUE {
                            let Some(value) = active.values.pop() else { break };
                            if value.at == 0 {
                                put(value);
                            } else {
                                active.later.push(value);
                            }
                        }
                        active.later.reverse();
                    }
                    if asked || input.iter().next().is_some() {
                        params.flush_active(&mut active.audio.plugin_handle(), &input.as_input(), &mut output.as_output());
                    }
                    link.parked.store(Some(active));
                }
                Some(output.iter().filter_map(ParameterOut::of).collect::<Vec<_>>())
            })
            .ok()?
            .join()
            .ok()?
    })
    .ok_or(PluginError::StillProcessing)?;
    hosted.flush_since = None;
    for change in changes {
        if let ParameterOut::Value(id, value) = change {
            link.remember(id, value);
        }
        link.note(change);
    }
    Ok(())
}

/// CLAP's `params.flush` on the main thread (inactive): `value` in, and
/// whatever it sends out noted as its own changes.
fn flush(hosted: &mut Hosted, value: Option<ParameterIn>) {
    let Some(params) = hosted.instance.plugin_handle().get_extension::<PluginParams>() else {
        return;
    };
    let Some(mut inactive) = hosted.instance.inactive_plugin_handle() else {
        return;
    };
    let mut input = EventBuffer::with_capacity(1);
    if let Some(value) = value {
        input.push(&ParamValueEvent::new(
            0,
            ClapId::new(value.id),
            Pckn::match_all(),
            value.value,
            Cookie::empty(),
        ));
    }
    let mut output = EventBuffer::with_capacity(16);
    params.flush(&mut inactive, &input.as_input(), &mut output.as_output());
    for change in output.iter().filter_map(ParameterOut::of) {
        hosted.link.note(change);
    }
}

/// Its parameters, in its own order, as CLAP ids and descriptions.
fn parameters(instance: &mut PluginInstance<Host>) -> Vec<(u32, Parameter)> {
    let mut handle = instance.plugin_handle();
    let Some(params) = handle.get_extension::<PluginParams>() else {
        return Vec::new();
    };
    let mut buffer = ParamInfoBuffer::new();
    (0..params.count(&mut handle))
        .filter_map(|index| {
            params
                .get_info(&mut handle, index, &mut buffer)
                .map(|info| (info.id.get(), link::describe(&info)))
        })
        .collect()
}

/// Whether its first note port takes CLAP's own note events.
fn clap_notes(instance: &mut PluginInstance<Host>) -> bool {
    let mut handle = instance.plugin_handle();
    let Some(notes) = handle.get_extension::<PluginNotePorts>() else {
        return true;
    };
    let mut buffer = NotePortInfoBuffer::new();
    notes
        .get(&mut handle, 0, true, &mut buffer)
        .is_none_or(|info| info.supported_dialects.supports(NoteDialect::Clap))
}
