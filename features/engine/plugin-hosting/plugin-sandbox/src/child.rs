//! The child process's side: every instance of one plug-in, any format,
//! answered over its pipes, each instance's blocks served from a region on
//! a thread of its own. It exits when its pipe closes (the engine let it
//! go, or died).

use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

use clap_extensions::{ExtError, host::HostActions};
use plugin_audio::PluginSound;
use plugin_host::{
    Descriptor, InstanceAction, InstanceId, PluginError, PluginHost as _, PluginHostRef, PluginId, TimelineFeed as _, TimelineFeedRef,
};
use serde::Serialize;

use crate::{
    region::Region,
    serve::{Served, serve},
    urgency::{Supervisor, Urgency},
    wire::{self, Answer, Asked, Call, CallError, Called, Line, Reply, Request},
};

/// A format's host in this process, opened for one plug-in: what the
/// child's assembly gives for a descriptor.
pub struct Opened {
    pub host: PluginHostRef,
    pub sound: Arc<dyn PluginSound>,
    /// Its track's timeline, for a format that has a way to give it (CLAP).
    pub feed: Option<TimelineFeedRef>,
}

/// The thread serving blocks, how to stop it, and the file of the region
/// they cross in.
struct Serving {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    region: PathBuf,
}

impl Serving {
    fn start(processor: Box<dyn processor::Processor>, region: Region, supervisor: Arc<Supervisor>) -> io::Result<Serving> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let path = region.path().to_path_buf();
        let thread = std::thread::Builder::new().name("sandboxed blocks".into()).spawn(move || {
            let mut served = Served::new(processor, &region).hurried(Urgency::of_this_thread(&supervisor));
            serve(&region, &mut served, &stopping);
        })?;
        Ok(Serving {
            stop,
            thread,
            region: path,
        })
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Release);
        // A thread that panicked has already stopped serving.
        let _ = self.thread.join();
    }
}

/// One instance, once loaded: its id in the child's host, and the thread
/// serving its blocks.
struct Loaded {
    instance: InstanceId,
    serving: Option<Serving>,
}

/// What the child hosts: its plug-in, opened by the first instance's load,
/// and its instances, by the engine's ids for them.
struct Hosted {
    /// Looks after the threads serving its instances' blocks.
    supervisor: Arc<Supervisor>,
    opened: Option<(PluginId, Opened)>,
    instances: BTreeMap<InstanceId, Loaded>,
}

/// What the child's assembly is given to open a plug-in: its descriptor,
/// and the engine's actions as the child reaches them (`host-actions/1`).
pub type Open<'a> = dyn Fn(&Descriptor, Arc<dyn HostActions>) -> Result<Opened, PluginError> + 'a;

/// Answer the engine on `from`/`to` until the pipe closes, opening the
/// plug-in through `open` once and making each instance the engine loads
/// in it. A plug-in's calls of the engine's actions go out on `to` too and
/// are answered on `from` (read on a thread of its own, so a call can wait
/// while a request is served). Releases every instance before returning,
/// and removes the regions still served: their engine is gone.
///
/// # Errors
///
/// A pipe broke (a closed pipe is the normal end, `Ok`).
pub fn run(open: &Open<'_>, from: Box<dyn BufRead + Send>, to: Box<dyn Write + Send>) -> io::Result<()> {
    let to = Arc::new(Mutex::new(to));
    let (requests, replies) = split(from)?;
    let parent: Arc<dyn HostActions> = Arc::new(ParentActions {
        to: Arc::clone(&to),
        replies: Mutex::new(replies),
        next: AtomicU64::new(1),
    });
    let mut hosted = Hosted {
        supervisor: Supervisor::start()?,
        opened: None,
        instances: BTreeMap::new(),
    };
    let ended = requests.into_iter().try_for_each(|Asked { instance, request }| {
        let answer = hosted.answer(open, &parent, instance, request);
        wire::send(&mut **lock(&to), &answer)
    });
    // First: a plug-in may take long to let go, and this process is ended
    // soon after its engine is.
    hosted.remove_regions();
    ended?;
    hosted.release_all();
    Ok(())
}

impl Hosted {
    /// One request for the instance the engine calls `id`.
    fn answer(&mut self, open: &Open<'_>, parent: &Arc<dyn HostActions>, id: InstanceId, request: Request) -> Answer {
        match request {
            Request::Load { plugin } => self.load(open, &plugin, parent, id).and_then(|()| json(())),
            Request::Release => self.release(id).and_then(|()| json(())),
            request => {
                let Some((_, opened)) = &self.opened else {
                    return Err(PluginError::NoSuchInstance { id });
                };
                let loaded = self.instances.get_mut(&id).ok_or(PluginError::NoSuchInstance { id })?;
                answer(opened, loaded, &self.supervisor, request)
            }
        }
    }

    /// Make the instance `id` of `plugin`, opening the plug-in if it's the
    /// first. A child hosts one plug-in: another is refused.
    fn load(&mut self, open: &Open<'_>, plugin: &Descriptor, parent: &Arc<dyn HostActions>, id: InstanceId) -> Result<(), PluginError> {
        if self.instances.contains_key(&id) {
            return Err(PluginError::AlreadyActive);
        }
        if self.opened.is_none() {
            self.opened = Some((plugin.id.clone(), open(plugin, Arc::clone(parent))?));
        }
        let (opened_id, opened) = self.opened.as_ref().expect("opened just above");
        if *opened_id != plugin.id {
            return Err(PluginError::LoadFailed {
                id: plugin.id.to_string(),
                why: format!("its process hosts {opened_id}"),
            });
        }
        let instance = opened.host.instantiate(plugin.id.clone())?;
        self.instances.insert(id, Loaded { instance, serving: None });
        Ok(())
    }

    fn release(&mut self, id: InstanceId) -> Result<(), PluginError> {
        let loaded = self.instances.remove(&id).ok_or(PluginError::NoSuchInstance { id })?;
        let (_, opened) = self.opened.as_ref().expect("an instance was loaded, so its plug-in was opened");
        release(opened, loaded)
    }

    /// Remove the files of the regions still served, once the pipe has
    /// closed: an engine that goes on lets its instances go first, so this
    /// one has ended and can't.
    fn remove_regions(&self) {
        for serving in self.instances.values().filter_map(|loaded| loaded.serving.as_ref()) {
            // Its engine may have removed it as it ended.
            let _ = std::fs::remove_file(&serving.region);
        }
    }

    fn release_all(&mut self) {
        let Some((_, opened)) = &self.opened else { return };
        for (_, loaded) in std::mem::take(&mut self.instances) {
            // The process is about to end: a refusal changes nothing.
            let _ = release(opened, loaded);
        }
    }
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `from` read on a thread of its own: the engine's requests, and its
/// replies to the plug-in's calls, each on a channel. Both end with the pipe.
fn split(mut from: Box<dyn BufRead + Send>) -> io::Result<(mpsc::Receiver<Asked>, mpsc::Receiver<Reply>)> {
    let (request, requests) = mpsc::channel();
    let (reply, replies) = mpsc::channel();
    std::thread::Builder::new().name("sandbox pipe".into()).spawn(move || {
        while let Ok(Some(line)) = wire::receive_either::<Asked, Reply>(&mut *from) {
            let sent = match line {
                Line::Main(asked) => request.send(asked).is_ok(),
                Line::Call(answered) => reply.send(answered).is_ok(),
            };
            if !sent {
                return;
            }
        }
    })?;
    Ok((requests, replies))
}

/// The engine's actions, reached over the pipes.
struct ParentActions {
    to: Arc<Mutex<Box<dyn Write + Send>>>,
    /// Calls are one at a time (they come from the plug-in's main thread).
    replies: Mutex<mpsc::Receiver<Reply>>,
    next: AtomicU64,
}

impl ParentActions {
    fn call(&self, call: Call) -> Result<serde_json::Value, ExtError> {
        let replies = lock(&self.replies);
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        wire::send_call(&mut **lock(&self.to), &Called { number, call }).map_err(|why| ExtError::Failed(why.to_string()))?;
        loop {
            let reply = replies.recv().map_err(|_| ExtError::Failed("the engine has gone".into()))?;
            if reply.number == number {
                return reply.answer.map_err(|failed| match failed {
                    CallError::Unsupported => ExtError::Unsupported,
                    CallError::NotFound { what } => ExtError::NotFound(what),
                    CallError::Failed { why } => ExtError::Failed(why),
                });
            }
        }
    }

    fn text(&self, call: Call) -> Result<String, ExtError> {
        let value = self.call(call)?;
        value.as_str().map(str::to_owned).ok_or_else(|| ExtError::Failed("not text".into()))
    }
}

impl HostActions for ParentActions {
    fn list(&self) -> Result<String, ExtError> {
        self.text(Call::List)
    }

    fn describe(&self, id: &str) -> Result<String, ExtError> {
        self.text(Call::Describe { id: id.into() })
    }

    fn run(&self, id: &str, args_json: &str) -> Result<String, ExtError> {
        self.text(Call::Run {
            id: id.into(),
            args_json: args_json.into(),
        })
    }

    fn load_file(&self, reference: &str, blake3: Option<&str>) -> Result<Vec<u8>, ExtError> {
        let value = self.call(Call::LoadFile {
            reference: reference.into(),
            blake3: blake3.map(str::to_owned),
        })?;
        serde_json::from_value(value).map_err(|why| ExtError::Failed(why.to_string()))
    }
}

fn release(opened: &Opened, mut loaded: Loaded) -> Result<(), PluginError> {
    if let Some(serving) = loaded.serving.take() {
        serving.stop();
    }
    opened.host.release(loaded.instance)
}

fn json(value: impl Serialize) -> Answer {
    Ok(serde_json::to_value(value).expect("our own values serialize"))
}

/// One request of an instance, answered by its host.
fn answer(opened: &Opened, loaded: &mut Loaded, supervisor: &Arc<Supervisor>, request: Request) -> Answer {
    let (host, instance) = (&opened.host, loaded.instance);
    match request {
        Request::Load { .. } | Request::Release => unreachable!("Hosted::answer answers loads and releases itself"),
        Request::Instance => json(host.instance(instance)?),
        Request::Execute { action } => json(host.execute(for_instance(action, instance))?),
        Request::Parameters => json(host.parameters(instance)?),
        Request::Value { parameter } => json(host.value(instance, parameter)?),
        Request::SetValue { parameter, value } => json(host.set_value(instance, parameter, value)?),
        Request::ValueText { parameter, value } => json(host.value_text(instance, parameter, value)?),
        Request::TextValue { parameter, text } => json(host.text_value(instance, parameter, text)?),
        Request::Changes => json(host.changes(instance)?),
        Request::SaveState => json(host.save_state(instance)?),
        Request::LoadState { state } => json(host.load_state(instance, state)?),
        Request::SetMainChannels { channels } => json(host.set_main_channels(instance, channels)?),
        Request::SetOffline { offline } => json(host.set_offline(instance, offline)?),
        Request::OpenEditor => json(host.open_editor(instance)?),
        Request::CloseEditor => json(host.close_editor(instance)?),
        Request::Sound { region, rate } => sound(opened, loaded, supervisor, &region, rate),
        Request::Silence => {
            if let Some(serving) = loaded.serving.take() {
                serving.stop();
            }
            json(())
        }
        Request::SetTimeline { timeline } => match &opened.feed {
            Some(feed) => json(feed.set_timeline(instance, timeline)?),
            None => json(()),
        },
        Request::PlaybackClaimed => match &opened.feed {
            Some(feed) => json(feed.playback_claimed(instance)?),
            None => json(false),
        },
    }
}

/// Serve the instance's blocks from `region`: its latency.
fn sound(opened: &Opened, loaded: &mut Loaded, supervisor: &Arc<Supervisor>, region: &Path, rate: f32) -> Answer {
    if let Some(serving) = loaded.serving.take() {
        serving.stop();
    }
    let processor = opened.sound.sound(loaded.instance, rate)?;
    let latency = processor.latency();
    let region = Region::open(region).map_err(|why| PluginError::LoadFailed {
        id: "its block region".into(),
        why: why.to_string(),
    })?;
    loaded.serving = Some(
        Serving::start(processor, region, Arc::clone(supervisor)).map_err(|why| PluginError::LoadFailed {
            id: "its block thread".into(),
            why: why.to_string(),
        })?,
    );
    json(latency)
}

/// `action`, acting on `instance`.
fn for_instance(action: InstanceAction, instance: InstanceId) -> InstanceAction {
    match action {
        InstanceAction::Activate { rate, max_frames, .. } => InstanceAction::Activate {
            instance,
            rate,
            max_frames,
        },
        InstanceAction::Deactivate { .. } => InstanceAction::Deactivate { instance },
        InstanceAction::StartProcessing { .. } => InstanceAction::StartProcessing { instance },
        InstanceAction::StopProcessing { .. } => InstanceAction::StopProcessing { instance },
    }
}
