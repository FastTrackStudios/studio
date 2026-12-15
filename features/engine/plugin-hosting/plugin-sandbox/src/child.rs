//! The child process's side: one plug-in instance, any format, answered
//! over its pipes, its blocks served from a region on a thread of its own.
//! It exits when its pipe closes (the engine released it, or died).

use std::{
    io::{self, BufRead, Write},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

use plugin_audio::PluginSound;
use clap_extensions::{ExtError, host::HostActions};
use plugin_host::{Descriptor, InstanceAction, InstanceId, PluginError, PluginHost as _, PluginHostRef, TimelineFeed as _, TimelineFeedRef};
use serde::Serialize;

use crate::{
    region::Region,
    serve::{Served, serve},
    wire::{self, Answer, Call, CallError, Called, Line, Reply, Request},
};

/// A format's host in this process, opened for one plug-in: what the
/// child's assembly gives for a descriptor.
pub struct Opened {
    pub host: PluginHostRef,
    pub sound: Arc<dyn PluginSound>,
    /// Its track's timeline, for a format that has a way to give it (CLAP).
    pub feed: Option<TimelineFeedRef>,
}

/// The thread serving blocks, and how to stop it.
struct Serving {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Serving {
    fn start(processor: Box<dyn processor::Processor>, region: Region) -> io::Result<Serving> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let thread = std::thread::Builder::new().name("sandboxed blocks".into()).spawn(move || {
            let mut served = Served::new(processor, &region);
            serve(&region, &mut served, &stopping);
        })?;
        Ok(Serving { stop, thread })
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Release);
        // A thread that panicked has already stopped serving.
        let _ = self.thread.join();
    }
}

/// The instance, once loaded.
struct Loaded {
    opened: Opened,
    instance: InstanceId,
    serving: Option<Serving>,
}

/// What the child's assembly is given to open a plug-in: its descriptor,
/// and the engine's actions as the child reaches them (`host-actions/1`).
pub type Open<'a> = dyn Fn(&Descriptor, Arc<dyn HostActions>) -> Result<Opened, PluginError> + 'a;

/// Answer the engine on `from`/`to` until the pipe closes, loading the
/// plug-in through `open`. A plug-in's calls of the engine's actions go
/// out on `to` too and are answered on `from` (read on a thread of its
/// own, so a call can wait while a request is served). Releases the
/// instance before returning.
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
    let mut loaded: Option<Loaded> = None;
    for request in requests {
        let answer = match (&mut loaded, request) {
            (None, Request::Load { plugin }) => load(open, &plugin, Arc::clone(&parent)).map(|made| {
                loaded = Some(made);
                serde_json::Value::Null
            }),
            (Some(_), Request::Load { .. }) => Err(PluginError::AlreadyActive),
            (None, _) => Err(PluginError::NoSuchInstance { id: InstanceId(0) }),
            (Some(loaded), request) => answer(loaded, request),
        };
        wire::send(&mut **lock(&to), &answer)?;
    }
    if let Some(loaded) = loaded {
        release(loaded);
    }
    Ok(())
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `from` read on a thread of its own: the engine's requests, and its
/// replies to the plug-in's calls, each on a channel. Both end with the pipe.
fn split(mut from: Box<dyn BufRead + Send>) -> io::Result<(mpsc::Receiver<Request>, mpsc::Receiver<Reply>)> {
    let (request, requests) = mpsc::channel();
    let (reply, replies) = mpsc::channel();
    std::thread::Builder::new().name("sandbox pipe".into()).spawn(move || {
        while let Ok(Some(line)) = wire::receive_either::<Request, Reply>(&mut *from) {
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

fn load(open: &Open<'_>, plugin: &Descriptor, actions: Arc<dyn HostActions>) -> Result<Loaded, PluginError> {
    let opened = open(plugin, actions)?;
    let instance = opened.host.instantiate(plugin.id.clone())?;
    Ok(Loaded {
        opened,
        instance,
        serving: None,
    })
}

fn release(mut loaded: Loaded) {
    if let Some(serving) = loaded.serving.take() {
        serving.stop();
    }
    // The process is about to end: a refusal changes nothing.
    let _ = loaded.opened.host.release(loaded.instance);
}

fn json(value: impl Serialize) -> Answer {
    Ok(serde_json::to_value(value).expect("our own values serialize"))
}

/// One request, answered by the instance's host.
fn answer(loaded: &mut Loaded, request: Request) -> Answer {
    let (host, instance) = (&loaded.opened.host, loaded.instance);
    match request {
        Request::Load { .. } => Err(PluginError::AlreadyActive),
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
        Request::OpenEditor => json(host.open_editor(instance)?),
        Request::CloseEditor => json(host.close_editor(instance)?),
        Request::Sound { region, rate } => sound(loaded, &region, rate),
        Request::Silence => {
            if let Some(serving) = loaded.serving.take() {
                serving.stop();
            }
            json(())
        }
        Request::SetTimeline { timeline } => match &loaded.opened.feed {
            Some(feed) => json(feed.set_timeline(instance, timeline)?),
            None => json(()),
        },
        Request::PlaybackClaimed => match &loaded.opened.feed {
            Some(feed) => json(feed.playback_claimed(instance)?),
            None => json(false),
        },
    }
}

/// Serve the instance's blocks from `region`: its latency.
fn sound(loaded: &mut Loaded, region: &Path, rate: f32) -> Answer {
    if let Some(serving) = loaded.serving.take() {
        serving.stop();
    }
    let processor = loaded.opened.sound.sound(loaded.instance, rate)?;
    let latency = processor.latency();
    let region = Region::open(region).map_err(|why| PluginError::LoadFailed {
        id: "its block region".into(),
        why: why.to_string(),
    })?;
    loaded.serving = Some(Serving::start(processor, region).map_err(|why| PluginError::LoadFailed {
        id: "its block thread".into(),
        why: why.to_string(),
    })?);
    json(latency)
}

/// `action`, acting on `instance`.
fn for_instance(action: InstanceAction, instance: InstanceId) -> InstanceAction {
    match action {
        InstanceAction::Activate { rate, max_frames, .. } => InstanceAction::Activate { instance, rate, max_frames },
        InstanceAction::Deactivate { .. } => InstanceAction::Deactivate { instance },
        InstanceAction::StartProcessing { .. } => InstanceAction::StartProcessing { instance },
        InstanceAction::StopProcessing { .. } => InstanceAction::StopProcessing { instance },
    }
}
