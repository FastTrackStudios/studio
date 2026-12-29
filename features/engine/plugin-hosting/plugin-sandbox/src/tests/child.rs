//! The child's side against the fake host, in this process: requests over
//! real pipes, answered by its host; its sound served from a region and
//! heard through the engine's processor; the end when its pipe closes.

use std::{
    io::{BufReader, PipeReader, PipeWriter},
    sync::Arc,
    thread::JoinHandle,
    time::Duration,
};

use crate::{
    Latencies, SandboxedProcessor, Watch,
    child::{self, Opened},
    region::{Region, Shape},
    wire::{self, Answer, Asked, Request},
};
use audio::Audio;
use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{Descriptor, InstanceAction, InstanceId, Lifecycle, PluginError, PluginHost, State};
use plugin_host_fake::FakeHost;
use processor::{Format, Rig};
use serde::de::DeserializeOwned;
use time::{Block, SampleRate};

const FRAMES: u32 = 128;
/// The engine's id for the instance most tests make.
const ONE: InstanceId = InstanceId(7);

/// The engine's end of a child running on a thread.
struct Engine {
    to: Option<PipeWriter>,
    from: BufReader<PipeReader>,
    child: Option<JoinHandle<std::io::Result<()>>>,
}

impl Engine {
    fn start() -> Engine {
        let (child_reads, to) = std::io::pipe().unwrap();
        let (from, child_writes) = std::io::pipe().unwrap();
        let child = std::thread::spawn(move || {
            let host = Arc::new(FakeHost::new());
            let open = move |_: &Descriptor, _: Arc<dyn clap_extensions::host::HostActions>| {
                Ok::<_, PluginError>(Opened {
                    host: host.clone(),
                    sound: host.clone(),
                    feed: None,
                })
            };
            child::run(&open, Box::new(BufReader::new(child_reads)), Box::new(child_writes))
        });
        Engine {
            to: Some(to),
            from: BufReader::new(from),
            child: Some(child),
        }
    }

    fn ask<T: DeserializeOwned>(&mut self, request: &Request) -> Result<T, PluginError> {
        self.ask_of(ONE, request)
    }

    fn ask_of<T: DeserializeOwned>(&mut self, instance: InstanceId, request: &Request) -> Result<T, PluginError> {
        let asked = Asked {
            instance,
            request: request.clone(),
        };
        wire::send(self.to.as_mut().unwrap(), &asked).unwrap();
        let answer: Answer = wire::receive(&mut self.from).unwrap().expect("an answer");
        answer.map(|value| serde_json::from_value(value).unwrap())
    }

    /// Close the pipe: the child releases its instance and ends.
    fn close(&mut self) {
        self.to = None;
        self.child.take().unwrap().join().unwrap().unwrap();
    }
}

fn gain_descriptor() -> Descriptor {
    FakeHost::new().describe(plugin_host_fake::gain()).unwrap()
}

#[test]
fn the_engine_drives_the_child_s_instance_and_hears_its_sound() {
    let mut engine = Engine::start();
    assert_eq!(
        engine.ask::<()>(&Request::Parameters).unwrap_err(),
        PluginError::NoSuchInstance { id: ONE },
        "nothing before it's loaded"
    );
    engine.ask::<()>(&Request::Load { plugin: gain_descriptor() }).unwrap();
    let parameters: Vec<Parameter> = engine.ask(&Request::Parameters).unwrap();
    let gain = parameters[0].id.clone();
    engine
        .ask::<()>(&Request::SetValue {
            parameter: gain.clone(),
            value: Normalized::new(0.5),
        })
        .unwrap();
    let saved: State = engine.ask(&Request::SaveState).unwrap();
    engine.ask::<()>(&Request::LoadState { state: saved }).unwrap();
    let held: Normalized = engine.ask(&Request::Value { parameter: gain.clone() }).unwrap();
    assert_eq!(held, Normalized::new(0.5));
    let activate = InstanceAction::Activate {
        instance: InstanceId(99),
        rate: 48_000,
        max_frames: FRAMES,
    };
    engine.ask::<()>(&Request::Execute { action: activate }).unwrap();
    let instance: plugin_host::Instance = engine.ask(&Request::Instance).unwrap();
    assert!(
        matches!(instance.lifecycle, Lifecycle::Active { max_frames: FRAMES, .. }),
        "the engine's id is ignored"
    );

    let path = std::env::temp_dir().join(format!("plugin-sandbox-child-{}", std::process::id()));
    let region = Region::create(
        &path,
        Shape {
            channels: 2,
            max_frames: FRAMES,
        },
    )
    .unwrap();
    let latency: u32 = engine
        .ask(&Request::Sound {
            region: path.clone(),
            rate: 48_000.0,
        })
        .unwrap();
    let ports = plugin_audio::ports_for(&gain_descriptor().ports);
    let mut sound = SandboxedProcessor::new(
        region,
        ports,
        Latencies {
            now: latency,
            most: latency,
        },
        Duration::from_secs(2),
        Arc::new(Watch::default()),
    );
    let mut rig = Rig::new(
        &sound,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    rig.clear_inputs(FRAMES);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.0);
    rig.run(&mut sound, &Block::new(0, FRAMES, SampleRate::constant(48_000)));
    let heard = rig.output::<Audio>(0).unwrap().channel(0)[0];
    assert!(heard > 0.0 && heard < 1.0, "the gain at half its range: {heard}");
    let _editor: plugin_host::EditorToken = engine.ask(&Request::OpenEditor).unwrap();
    engine.ask::<()>(&Request::CloseEditor).unwrap();
    engine.ask::<()>(&Request::Silence).unwrap();
    engine.close();
}

#[test]
fn a_second_load_is_refused_and_an_unknown_parameter_comes_back_as_the_host_s_error() {
    let mut engine = Engine::start();
    engine.ask::<()>(&Request::Load { plugin: gain_descriptor() }).unwrap();
    assert_eq!(
        engine.ask::<()>(&Request::Load { plugin: gain_descriptor() }),
        Err(PluginError::AlreadyActive)
    );
    let missing = ParameterId::Number(999);
    assert_eq!(
        engine.ask::<Normalized>(&Request::Value {
            parameter: missing.clone()
        }),
        Err(PluginError::NoSuchParameter { id: missing })
    );
    engine.close();
}

#[test]
fn one_child_hosts_many_instances_of_its_plug_in_each_its_own() {
    let mut engine = Engine::start();
    let two = InstanceId(8);
    engine.ask_of::<()>(ONE, &Request::Load { plugin: gain_descriptor() }).unwrap();
    engine.ask_of::<()>(two, &Request::Load { plugin: gain_descriptor() }).unwrap();
    let gain = engine.ask_of::<Vec<Parameter>>(ONE, &Request::Parameters).unwrap()[0].id.clone();
    let set = |value| Request::SetValue {
        parameter: gain.clone(),
        value: Normalized::new(value),
    };
    engine.ask_of::<()>(ONE, &set(0.25)).unwrap();
    engine.ask_of::<()>(two, &set(0.75)).unwrap();
    let value = Request::Value { parameter: gain.clone() };
    assert_eq!(engine.ask_of::<Normalized>(ONE, &value).unwrap(), Normalized::new(0.25));
    assert_eq!(engine.ask_of::<Normalized>(two, &value).unwrap(), Normalized::new(0.75));
    engine.ask_of::<()>(ONE, &Request::Release).unwrap();
    assert_eq!(
        engine.ask_of::<Normalized>(ONE, &value),
        Err(PluginError::NoSuchInstance { id: ONE }),
        "released"
    );
    assert_eq!(
        engine.ask_of::<Normalized>(two, &value).unwrap(),
        Normalized::new(0.75),
        "the other is untouched"
    );
    engine.close();
}

/// An instance served from a region its engine never removes, as one that is
/// killed: the region's file.
fn served_by_a_dying_engine(engine: &mut Engine, instance: InstanceId) -> std::path::PathBuf {
    engine.ask_of::<()>(instance, &Request::Load { plugin: gain_descriptor() }).unwrap();
    let action = InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: FRAMES,
    };
    engine.ask_of::<()>(instance, &Request::Execute { action }).unwrap();
    let path = std::env::temp_dir().join(format!("plugin-sandbox-dying-{}-{}", std::process::id(), instance.0));
    let shape = Shape {
        channels: 2,
        max_frames: FRAMES,
    };
    std::mem::forget(Region::create(&path, shape).unwrap());
    let sound = Request::Sound {
        region: path.clone(),
        rate: 48_000.0,
    };
    engine.ask_of::<u32>(instance, &sound).unwrap();
    path
}

#[test]
fn a_child_removes_the_regions_of_an_engine_that_ended() {
    let mut engine = Engine::start();
    let (let_go, playing) = (InstanceId(21), InstanceId(22));
    let (its_engine_s, left) = (
        served_by_a_dying_engine(&mut engine, let_go),
        served_by_a_dying_engine(&mut engine, playing),
    );
    engine.ask_of::<()>(let_go, &Request::Release).unwrap();
    assert!(left.exists(), "still played");
    engine.close();
    assert!(!left.exists(), "nobody else is there to remove it");
    assert!(its_engine_s.exists(), "let go while the engine ran: another child may serve it");
    std::fs::remove_file(its_engine_s).unwrap();
}
