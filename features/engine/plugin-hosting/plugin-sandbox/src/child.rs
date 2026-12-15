//! The child process's side: one plug-in instance, any format, answered
//! over its pipes, its blocks served from a region on a thread of its own.
//! It exits when its pipe closes (the engine released it, or died).

use std::{
    io::{self, BufRead, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use plugin_audio::PluginSound;
use plugin_host::{Descriptor, InstanceAction, InstanceId, PluginError, PluginHost as _, PluginHostRef};
use serde::Serialize;

use crate::{
    region::Region,
    serve::{Served, serve},
    wire::{self, Answer, Request},
};

/// A format's host in this process, opened for one plug-in: what the
/// child's assembly gives for a descriptor.
pub struct Opened {
    pub host: PluginHostRef,
    pub sound: Arc<dyn PluginSound>,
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

/// Answer the engine on `from`/`to` until the pipe closes, loading the
/// plug-in through `open`. Releases the instance before returning.
///
/// # Errors
///
/// A pipe broke (a closed pipe is the normal end, `Ok`).
pub fn run(open: &dyn Fn(&Descriptor) -> Result<Opened, PluginError>, from: &mut dyn BufRead, to: &mut dyn Write) -> io::Result<()> {
    let mut loaded: Option<Loaded> = None;
    while let Some(request) = wire::receive::<Request>(from)? {
        let answer = match (&mut loaded, request) {
            (None, Request::Load { plugin }) => load(open, &plugin).map(|made| {
                loaded = Some(made);
                serde_json::Value::Null
            }),
            (Some(_), Request::Load { .. }) => Err(PluginError::AlreadyActive),
            (None, _) => Err(PluginError::NoSuchInstance { id: InstanceId(0) }),
            (Some(loaded), request) => answer(loaded, request),
        };
        wire::send(to, &answer)?;
    }
    if let Some(loaded) = loaded {
        release(loaded);
    }
    Ok(())
}

fn load(open: &dyn Fn(&Descriptor) -> Result<Opened, PluginError>, plugin: &Descriptor) -> Result<Loaded, PluginError> {
    let opened = open(plugin)?;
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
